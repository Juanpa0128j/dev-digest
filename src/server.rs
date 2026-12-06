//! Unix-socket server, stdio entry point, and per-connection plumbing.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Context;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, BufWriter,
};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{MissedTickBehavior, interval};

use crate::dispatch::handle_line;
use crate::news;
use crate::protocol::{self, Response};
use crate::socket::{self, SocketGuard};
use crate::state::{AppState, now_ms};

pub async fn run_uds(
    socket_path: &Path,
    idle_exit: Duration,
    state: Arc<AppState>,
    refresh_rx: UnboundedReceiver<()>,
) -> anyhow::Result<()> {
    let Some(listener) = socket::bind(socket_path).await? else {
        eprintln!(
            "devdigest-core: already running at {}",
            socket_path.display()
        );
        return Ok(());
    };
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("cannot set permissions on {}", socket_path.display()))?;
    let _guard = SocketGuard::new(socket_path.to_path_buf());
    tracing::info!(path = %socket_path.display(), "listening");
    let news_handle =
        news::spawn(Arc::clone(&state), refresh_rx, Duration::from_secs(15 * 60)).await;
    let result = serve_uds(listener, idle_exit, state).await;
    news_handle.abort();
    result
}

pub async fn run_stdio(state: Arc<AppState>) -> anyhow::Result<()> {
    tracing::info!("serving on stdio");
    serve_lines(tokio::io::stdin(), tokio::io::stdout(), state)
        .await
        .context("stdio session failed")
}

async fn serve_uds(
    listener: UnixListener,
    idle_exit: Duration,
    state: Arc<AppState>,
) -> anyhow::Result<()> {
    let idle_exit = (!idle_exit.is_zero()).then_some(idle_exit);
    let clients = Arc::new(AtomicUsize::new(0));
    let last_idle_ms = Arc::new(AtomicI64::new(now_ms()));
    let mut sigint = signal(SignalKind::interrupt()).context("cannot handle SIGINT")?;
    let mut sigterm = signal(SignalKind::terminate()).context("cannot handle SIGTERM")?;
    let mut ticker = interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = sigint.recv() => {
                tracing::info!("received SIGINT, shutting down");
                break;
            }
            _ = sigterm.recv() => {
                tracing::info!("received SIGTERM, shutting down");
                break;
            }
            _ = ticker.tick() => {
                let Some(limit) = idle_exit else { continue };
                // A batch can outlive the panel. Do not exit while it is
                // queued or running; the worker reports when the queue drains.
                if state.generation_active() {
                    last_idle_ms.store(now_ms(), Ordering::SeqCst);
                    continue;
                }
                let live = clients.load(Ordering::SeqCst);
                let idle_for = now_ms().saturating_sub(last_idle_ms.load(Ordering::SeqCst));
                if live == 0 && idle_for >= limit.as_millis() as i64 {
                    tracing::info!(idle_exit_sec = limit.as_secs(), "idle timeout, shutting down");
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => spawn_connection(stream, &state, &clients, &last_idle_ms),
                    Err(err) => {
                        tracing::warn!(%err, "accept failed");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
    Ok(())
}

fn spawn_connection(
    stream: UnixStream,
    state: &Arc<AppState>,
    clients: &Arc<AtomicUsize>,
    last_idle_ms: &Arc<AtomicI64>,
) {
    clients.fetch_add(1, Ordering::SeqCst);
    let guard = ClientGuard {
        clients: Arc::clone(clients),
        last_idle_ms: Arc::clone(last_idle_ms),
    };
    let state = Arc::clone(state);
    tokio::spawn(async move {
        let _guard = guard;
        if let Err(err) = serve_connection(stream, state).await {
            tracing::debug!(%err, "connection closed with error");
        }
    });
}

struct ClientGuard {
    clients: Arc<AtomicUsize>,
    last_idle_ms: Arc<AtomicI64>,
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        let remaining = self
            .clients
            .fetch_sub(1, Ordering::SeqCst)
            .saturating_sub(1);
        if remaining == 0 {
            self.last_idle_ms.store(now_ms(), Ordering::SeqCst);
        }
    }
}

async fn serve_connection(stream: UnixStream, state: Arc<AppState>) -> io::Result<()> {
    let (reader, writer) = stream.into_split();
    serve_lines(reader, writer, state).await
}

/// Cap on one request line. A client that sends more is answered once and the
/// excess is discarded, so a broken writer cannot grow the daemon without bound.
const MAX_LINE_BYTES: usize = 1024 * 1024;

/// One JSON object per line in, one response line out. Shared by UDS and stdio.
pub async fn serve_lines<R, W>(reader: R, writer: W, state: Arc<AppState>) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut reader = BufReader::new(reader);
    let mut writer = BufWriter::new(writer);
    loop {
        let Some((buf, too_long)) = read_line_capped(&mut reader).await? else {
            return Ok(());
        };
        let response = if too_long {
            Response::err(
                None,
                protocol::LINE_TOO_LONG,
                format!("request line exceeds {MAX_LINE_BYTES} bytes"),
            )
        } else {
            let line = String::from_utf8_lossy(&buf);
            handle_line(&state, line.trim_end_matches(['\n', '\r']))
        };
        let mut out = serde_json::to_vec(&response).map_err(io::Error::other)?;
        out.push(b'\n');
        writer.write_all(&out).await?;
        writer.flush().await?;
    }
}

/// Read one line, discarding anything past `MAX_LINE_BYTES` instead of growing
/// without bound. `None` means EOF with nothing buffered.
async fn read_line_capped<R>(reader: &mut R) -> io::Result<Option<(Vec<u8>, bool)>>
where
    R: AsyncBufRead + Unpin,
{
    let mut out = Vec::new();
    let mut too_long = false;
    loop {
        let (consumed, ends_line) = {
            let available = reader.fill_buf().await?;
            if available.is_empty() {
                return Ok((!out.is_empty() || too_long).then_some((out, too_long)));
            }
            let pos = available.iter().position(|b| *b == b'\n');
            let consumed = pos.map_or(available.len(), |i| i + 1);
            if !too_long {
                if out.len() + consumed > MAX_LINE_BYTES {
                    too_long = true;
                    out.clear();
                } else {
                    out.extend_from_slice(&available[..consumed]);
                }
            }
            (consumed, pos.is_some())
        };
        reader.consume(consumed);
        if ends_line {
            return Ok(Some((out, too_long)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_lines_in_order() {
        let mut reader = BufReader::new(&b"one\ntwo\n"[..]);
        assert_eq!(
            read_line_capped(&mut reader).await.unwrap().unwrap().0,
            b"one\n"
        );
        assert_eq!(
            read_line_capped(&mut reader).await.unwrap().unwrap().0,
            b"two\n"
        );
        assert!(read_line_capped(&mut reader).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn oversized_line_is_flagged_and_the_stream_resyncs() {
        let data = format!("{}\nnext\n", "x".repeat(MAX_LINE_BYTES + 1));
        let mut reader = BufReader::new(data.as_bytes());
        let (_, too_long) = read_line_capped(&mut reader).await.unwrap().unwrap();
        assert!(too_long);
        let (line, too_long) = read_line_capped(&mut reader).await.unwrap().unwrap();
        assert!(!too_long);
        assert_eq!(line, b"next\n");
    }
}
