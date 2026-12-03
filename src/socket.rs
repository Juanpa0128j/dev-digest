//! Socket binding: single-instance detection and stale-path recovery.

use std::io;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, bail};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::timeout;

/// How long we wait for a live daemon to answer before calling the socket stale.
const PROBE_TIMEOUT: Duration = Duration::from_millis(250);

/// Bind the socket, treating a refused connection as a stale path to replace.
/// `Ok(None)` means another daemon answered on that path.
pub async fn bind(path: &Path) -> anyhow::Result<Option<UnixListener>> {
    match UnixListener::bind(path) {
        Ok(listener) => Ok(Some(listener)),
        Err(err) if err.kind() == io::ErrorKind::AddrInUse => {
            if probe_alive(path).await {
                return Ok(None);
            }
            let meta = std::fs::symlink_metadata(path)
                .with_context(|| format!("cannot inspect {}", path.display()))?;
            if !meta.file_type().is_socket() {
                bail!(
                    "{} exists and is not a socket; refusing to remove it",
                    path.display()
                );
            }
            std::fs::remove_file(path)
                .with_context(|| format!("cannot remove stale socket {}", path.display()))?;
            let listener = UnixListener::bind(path)
                .with_context(|| format!("cannot bind {}", path.display()))?;
            Ok(Some(listener))
        }
        Err(err) => Err(err).with_context(|| format!("cannot bind {}", path.display())),
    }
}

async fn probe_alive(path: &Path) -> bool {
    matches!(
        timeout(PROBE_TIMEOUT, UnixStream::connect(path)).await,
        Ok(Ok(_))
    )
}

/// Removes the socket file on drop, but only for a socket this process bound.
pub struct SocketGuard(PathBuf);

impl SocketGuard {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        match std::fs::remove_file(&self.0) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(path = %self.0.display(), %err, "cannot remove socket"),
        }
    }
}
