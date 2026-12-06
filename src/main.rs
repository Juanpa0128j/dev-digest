//! devdigest-core — daemon behind the Omarchy dev-digest shell plugin.

mod corpus;
mod deck;
mod dispatch;
mod feeds;
mod generate;
mod news;
mod protocol;
mod scheduler;
mod server;
mod socket;
mod state;
mod store;

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use tokio::sync::mpsc;
use tracing_subscriber::EnvFilter;

use crate::state::{AppState, GeneratorSetup};
use crate::store::Store;

const USAGE: &str = "\
devdigest-core 0.1.0
Usage: devdigest-core [OPTIONS]

Options:
  --socket <path>       Unix socket to serve on
                        [default: $XDG_RUNTIME_DIR/devdigest.sock,
                         or /tmp/devdigest-<uid>.sock]
  --idle-exit <secs>    Exit after this long with no clients; 0 disables [default: 90]
  --db <path>           SQLite state database
                        [default: $XDG_STATE_HOME/omarchy/devdigest/state.db,
                         or ~/.local/state/omarchy/devdigest/state.db]
  --corpus <dir>        Lesson corpus directory
                        [default: ~/.config/omarchy/plugins/io.github.juanpa0128j.dev-digest/corpus]
  --import <file>       Import a .json, .csv, .tsv or .md deck, then exit.
                        Repeat the flag to import several decks at once.
  --stdio               Serve NDJSON on stdin/stdout instead of a socket
  -h, --help            Print this help
  -V, --version         Print version

Environment:
  RUST_LOG              tracing filter (default: info)
";

#[derive(Debug)]
struct Cli {
    socket: PathBuf,
    idle_exit: u64,
    db: PathBuf,
    corpus: PathBuf,
    import: Vec<PathBuf>,
    stdio: bool,
}

enum Parsed {
    Run(Cli),
    Help,
    Version,
}

#[derive(Debug, thiserror::Error)]
enum ArgError {
    #[error("option {0} requires a value")]
    MissingValue(&'static str),
    #[error("invalid --idle-exit value '{value}': {source}")]
    BadIdleExit {
        value: String,
        source: std::num::ParseIntError,
    },
    #[error("unknown option: {0}")]
    UnknownOption(String),
    #[error("unexpected argument: {0}")]
    UnexpectedArgument(String),
    #[error("cannot determine the default path: HOME is not set")]
    NoHome,
    #[error("cannot determine uid for the default socket path: {0}")]
    Uid(std::io::Error),
}

fn main() -> ExitCode {
    let parsed = match parse_args(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("devdigest-core: {message}");
            eprintln!();
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };

    match parsed {
        Parsed::Help => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Parsed::Version => {
            println!("devdigest-core {}", protocol::VERSION);
            ExitCode::SUCCESS
        }
        Parsed::Run(cli) => match run(cli) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("devdigest-core: {err:#}");
                ExitCode::FAILURE
            }
        },
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    init_logging();

    if let Some(parent) = cli.db.parent().filter(|path| !path.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let mut store = Store::open(&cli.db)
        .with_context(|| format!("cannot open database {}", cli.db.display()))?;

    // Import is a one-shot command: it never binds the socket or loads a corpus.
    if !cli.import.is_empty() {
        let mut total = crate::store::ImportStats::default();
        for path in &cli.import {
            let deck = deck::parse(path).map_err(|message| anyhow::anyhow!("{message}"))?;
            let stats = store
                .import_recall(&deck.name, &deck.cards, crate::state::now_ms())
                .with_context(|| format!("cannot import {}", path.display()))?;
            println!(
                "{}: imported {} cards ({} skipped)",
                path.display(),
                stats.imported,
                stats.skipped
            );
            total.imported += stats.imported;
            total.skipped += stats.skipped;
        }
        if cli.import.len() > 1 {
            println!(
                "total: imported {} cards ({} skipped)",
                total.imported, total.skipped
            );
        }
        return Ok(());
    }

    let generator_path = generate::config_path();
    let generator = match generate::load_from(&generator_path) {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(%error, "generator configuration ignored");
            None
        }
    };

    if cli.corpus.is_dir() {
        let stats = store
            .load_corpus(&cli.corpus)
            .with_context(|| format!("cannot load corpus from {}", cli.corpus.display()))?;
        tracing::info!(
            loaded = stats.loaded,
            added = stats.added,
            updated = stats.updated,
            removed = stats.removed,
            skipped = stats.skipped,
            path = %cli.corpus.display(),
            "corpus loaded"
        );
    } else {
        tracing::warn!(
            path = %cli.corpus.display(),
            "corpus directory is missing; starting with no lessons"
        );
    }

    let client = reqwest::Client::builder()
        .user_agent("devdigest/0.1 (+https://github.com/Juanpa0128j/dev-digest)")
        .timeout(Duration::from_secs(15))
        // A redirect must never replay the bearer token over plaintext.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let downgrade = attempt
                .previous()
                .last()
                .is_some_and(|prev| prev.scheme() == "https" && attempt.url().scheme() != "https");
            if downgrade || attempt.previous().len() >= 10 {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .context("cannot build the HTTP client")?;
    let (refresh_tx, refresh_rx): (
        Option<mpsc::UnboundedSender<()>>,
        Option<mpsc::UnboundedReceiver<()>>,
    ) = if cli.stdio {
        // --stdio is the offline path: no background network and no refresher.
        (None, None)
    } else {
        let (tx, rx) = mpsc::unbounded_channel();
        (Some(tx), Some(rx))
    };

    let (generate_tx, generate_rx): (
        Option<mpsc::UnboundedSender<()>>,
        Option<mpsc::UnboundedReceiver<()>>,
    ) = if cli.stdio {
        (None, None)
    } else {
        let (tx, rx) = mpsc::unbounded_channel();
        (Some(tx), Some(rx))
    };

    if let Err(error) = store.requeue_running_generations() {
        tracing::warn!(%error, "cannot requeue generation jobs");
    }

    let state = Arc::new(AppState::new(
        protocol::VERSION,
        store,
        cli.corpus,
        client,
        refresh_tx,
        GeneratorSetup {
            tx: generate_tx,
            config: generator,
            path: generator_path,
        },
    ));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("cannot start the tokio runtime")?;
    runtime.block_on(async {
        if let Some(rx) = generate_rx {
            generate::spawn(Arc::clone(&state), rx);
        }
        if cli.stdio {
            server::run_stdio(state).await
        } else {
            let refresh_rx = refresh_rx.expect("UDS mode always has a refresher");
            server::run_uds(
                &cli.socket,
                Duration::from_secs(cli.idle_exit),
                state,
                refresh_rx,
            )
            .await
        }
    })
}

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Parsed, ArgError> {
    let mut socket = None;
    let mut idle_exit = None;
    let mut db = None;
    let mut corpus = None;
    let mut import = Vec::new();
    let mut stdio = false;
    let mut args = args;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                let value = args.next().ok_or(ArgError::MissingValue("--socket"))?;
                socket = Some(PathBuf::from(value));
            }
            "--idle-exit" => {
                let value = args.next().ok_or(ArgError::MissingValue("--idle-exit"))?;
                let secs = value
                    .parse::<u64>()
                    .map_err(|source| ArgError::BadIdleExit {
                        value: value.clone(),
                        source,
                    })?;
                idle_exit = Some(secs);
            }
            "--db" => {
                let value = args.next().ok_or(ArgError::MissingValue("--db"))?;
                db = Some(PathBuf::from(value));
            }
            "--corpus" => {
                let value = args.next().ok_or(ArgError::MissingValue("--corpus"))?;
                corpus = Some(PathBuf::from(value));
            }
            "--import" => {
                let value = args.next().ok_or(ArgError::MissingValue("--import"))?;
                import.push(PathBuf::from(value));
            }
            "--stdio" => stdio = true,
            "-h" | "--help" => return Ok(Parsed::Help),
            "-V" | "--version" => return Ok(Parsed::Version),
            other if other.starts_with('-') => {
                return Err(ArgError::UnknownOption(other.to_string()));
            }
            other => return Err(ArgError::UnexpectedArgument(other.to_string())),
        }
    }

    Ok(Parsed::Run(Cli {
        socket: match socket {
            Some(path) => path,
            None => default_socket_path()?,
        },
        idle_exit: idle_exit.unwrap_or(90),
        db: match db {
            Some(path) => path,
            None => default_db_path()?,
        },
        corpus: match corpus {
            Some(path) => path,
            None => default_corpus_path()?,
        },
        import,
        stdio,
    }))
}

fn home_dir() -> Result<PathBuf, ArgError> {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .ok_or(ArgError::NoHome)
}

fn default_db_path() -> Result<PathBuf, ArgError> {
    let base = match std::env::var_os("XDG_STATE_HOME").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => home_dir()?.join(".local/state"),
    };
    Ok(base.join("omarchy/devdigest/state.db"))
}

fn default_corpus_path() -> Result<PathBuf, ArgError> {
    Ok(home_dir()?.join(".config/omarchy/plugins/io.github.juanpa0128j.dev-digest/corpus"))
}

fn default_socket_path() -> Result<PathBuf, ArgError> {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(dir).join("devdigest.sock"));
    }
    let uid = std::fs::metadata("/proc/self")
        .map(|meta| meta.uid())
        .map_err(ArgError::Uid)?;
    Ok(PathBuf::from(format!("/tmp/devdigest-{uid}.sock")))
}
