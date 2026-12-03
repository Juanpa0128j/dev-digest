//! Feed fetching, scheduling and pruning.
//!
//! One background task wakes every 15 minutes, asks the store which sources are
//! due, and fetches at most four at a time. A manual refresh resets the timer.

use std::sync::Arc;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{ETAG, HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};
use tokio::sync::Semaphore;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::{JoinHandle, JoinSet};

use crate::feeds;
use crate::state::{AppState, now_ms};
use crate::store::{Item, SourceCache};

/// One fixed, keyless HTTPS source. `kind` selects the parser.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceSpec {
    pub id: &'static str,
    pub kind: &'static str,
    pub url: &'static str,
    pub every_secs: i64,
    pub weight: f64,
}

pub const SOURCES: [SourceSpec; 11] = [
    SourceSpec {
        id: "hn",
        kind: "hn",
        url: "https://hn.algolia.com/api/v1/search?tags=front_page&hitsPerPage=30",
        every_secs: 900,
        weight: 1.10,
    },
    SourceSpec {
        id: "lobsters",
        kind: "rss",
        url: "https://lobste.rs/rss",
        every_secs: 900,
        weight: 1.05,
    },
    SourceSpec {
        id: "cisa",
        kind: "cisa",
        url: "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json",
        every_secs: 6 * 3600,
        weight: 1.25,
    },
    SourceSpec {
        id: "krebs",
        kind: "rss",
        url: "https://krebsonsecurity.com/feed/",
        every_secs: 900,
        weight: 1.20,
    },
    SourceSpec {
        id: "therecord",
        kind: "rss",
        url: "https://therecord.media/feed",
        every_secs: 900,
        weight: 1.20,
    },
    SourceSpec {
        id: "bleeping",
        kind: "rss",
        url: "https://www.bleepingcomputer.com/feed/",
        every_secs: 900,
        weight: 1.15,
    },
    SourceSpec {
        id: "lwn",
        kind: "rss",
        url: "https://lwn.net/headlines/rss",
        every_secs: 3600,
        weight: 1.05,
    },
    SourceSpec {
        id: "rust",
        kind: "atom",
        url: "https://blog.rust-lang.org/feed.xml",
        every_secs: 3600,
        weight: 1.00,
    },
    SourceSpec {
        id: "simon",
        kind: "atom",
        url: "https://simonwillison.net/atom/everything/",
        every_secs: 3600,
        weight: 1.00,
    },
    SourceSpec {
        id: "hf",
        kind: "rss",
        url: "https://huggingface.co/blog/feed.xml",
        every_secs: 3600,
        weight: 1.00,
    },
    SourceSpec {
        id: "arxiv",
        kind: "atom",
        url: "https://export.arxiv.org/api/query?search_query=cat:cs.AI&sortBy=submittedDate&sortOrder=descending&max_results=25",
        every_secs: 3600,
        weight: 1.00,
    },
];

const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;
const FETCH_CONCURRENCY: usize = 4;

/// Run once at startup, then on the timer or on a manual request. A manual
/// request wakes the loop early and restarts the tick.
pub async fn spawn(
    state: Arc<AppState>,
    mut refresh_rx: UnboundedReceiver<()>,
    tick: Duration,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut force = false;
        loop {
            refresh_once(&state, force).await;
            force = false;
            tokio::select! {
                _ = tokio::time::sleep(tick) => {}
                received = refresh_rx.recv() => {
                    if received.is_none() {
                        break;
                    }
                    // A manual refresh bypasses the per-source timers.
                    force = true;
                }
            }
        }
    })
}

pub async fn refresh_once(state: &Arc<AppState>, force: bool) {
    let listed = if force {
        state.all_sources(&SOURCES)
    } else {
        state.due_sources(&SOURCES, now_ms())
    };
    let due = match listed {
        Ok(due) => due,
        Err(err) => {
            tracing::warn!(%err, "cannot list due feed sources");
            return;
        }
    };
    if due.is_empty() {
        return;
    }

    let permits = Arc::new(Semaphore::new(FETCH_CONCURRENCY));
    let mut tasks = JoinSet::new();
    for cache in due {
        let Some(spec) = SOURCES.iter().find(|spec| spec.id == cache.id) else {
            continue;
        };
        let state = Arc::clone(state);
        let permits = Arc::clone(&permits);
        tasks.spawn(async move {
            let _permit = permits
                .acquire_owned()
                .await
                .expect("the fetch semaphore is never closed");
            fetch_source(&state, spec, cache).await;
        });
    }
    while let Some(joined) = tasks.join_next().await {
        if let Err(err) = joined {
            tracing::warn!(%err, "feed fetch task failed");
        }
    }

    if let Err(err) = state.prune(now_ms()) {
        tracing::warn!(%err, "cannot prune feed items");
    }
}

async fn fetch_source(state: &Arc<AppState>, spec: &'static SourceSpec, cache: SourceCache) {
    let fetched_at_ms = now_ms();
    let mut request = state.client().get(spec.url);
    if let Some(etag) = cache.etag.as_deref() {
        request = request.header(IF_NONE_MATCH, etag);
    }
    if let Some(last_modified) = cache.last_modified.as_deref() {
        request = request.header(IF_MODIFIED_SINCE, last_modified);
    }

    let response = match request.send().await {
        Ok(response) => response,
        Err(err) => {
            // `reqwest` errors carry the full URL; keep query strings out of logs.
            record_failure(state, spec, &err.without_url().to_string(), fetched_at_ms);
            return;
        }
    };

    if response.status() == StatusCode::NOT_MODIFIED {
        if let Err(err) = state.ingest(
            spec.id,
            &[],
            cache.etag.as_deref(),
            cache.last_modified.as_deref(),
            fetched_at_ms,
        ) {
            tracing::warn!(source = spec.id, %err, "cannot record a 304");
        } else {
            tracing::info!(
                source = spec.id,
                status = "304",
                items = 0,
                "feed refreshed"
            );
        }
        return;
    }

    let status = response.status();
    if !status.is_success() {
        record_failure(state, spec, &format!("HTTP {status}"), fetched_at_ms);
        return;
    }

    let etag = header_string(&response, ETAG);
    let last_modified = header_string(&response, LAST_MODIFIED);
    let body = match read_body_capped(response).await {
        Ok(body) => body,
        Err(message) => {
            record_failure(state, spec, &message, fetched_at_ms);
            return;
        }
    };
    let parsed = match feeds::parse(spec.kind, &body) {
        Ok(parsed) => parsed,
        Err(message) => {
            record_failure(state, spec, &message, fetched_at_ms);
            return;
        }
    };
    let items: Vec<Item> = parsed
        .into_iter()
        .filter_map(|raw| feeds::normalize(spec.id, spec.weight, raw, fetched_at_ms))
        .collect();

    match state.ingest(
        spec.id,
        &items,
        etag.as_deref(),
        last_modified.as_deref(),
        fetched_at_ms,
    ) {
        Ok(()) => {
            tracing::info!(
                source = spec.id,
                status = "ok",
                items = items.len(),
                "feed refreshed"
            );
        }
        Err(err) => {
            record_failure(state, spec, &err.to_string(), fetched_at_ms);
        }
    }
}

fn record_failure(state: &AppState, spec: &SourceSpec, message: &str, now_ms: i64) {
    tracing::warn!(source = spec.id, error = message, "feed refresh failed");
    if let Err(err) = state.record_source_error(spec.id, message, now_ms) {
        tracing::warn!(source = spec.id, %err, "cannot record the source error");
    }
}

/// Read the body a chunk at a time so a hostile response cannot exhaust memory.
async fn read_body_capped(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("cannot read response body: {}", err.without_url()))?
    {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(format!(
                "response body exceeds the {MAX_BODY_BYTES} byte cap"
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn header_string(response: &reqwest::Response, name: HeaderName) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_table_matches_the_feed_contract() {
        assert_eq!(SOURCES.len(), 11);
        let ids: Vec<&str> = SOURCES.iter().map(|spec| spec.id).collect();
        assert_eq!(
            ids,
            vec![
                "hn",
                "lobsters",
                "cisa",
                "krebs",
                "therecord",
                "bleeping",
                "lwn",
                "rust",
                "simon",
                "hf",
                "arxiv",
            ]
        );
        let cisa = SOURCES.iter().find(|spec| spec.id == "cisa").unwrap();
        assert_eq!(cisa.every_secs, 21_600);
        assert!((cisa.weight - 1.25).abs() < f64::EPSILON);
        assert!(SOURCES.iter().all(|spec| spec.url.starts_with("https://")));
    }

    #[test]
    fn every_source_url_is_https() {
        for spec in SOURCES {
            assert!(spec.url.starts_with("https://"), "{}", spec.id);
        }
    }
}
