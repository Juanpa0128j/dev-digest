//! Daemon state: the started-at clock plus the shared store.
//!
//! Every store access is one lock followed by one method call; the lock is
//! never held across an await.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;

use crate::news::SourceSpec;
use crate::scheduler::Grade;
use crate::store::{
    GradeResult, Item, LoadStats, NextLesson, Reminder, Reveal, SourceCache, Store, StoreError,
};

pub struct AppState {
    started_at_ms: i64,
    store: Mutex<Store>,
    corpus_dir: PathBuf,
    core_version: &'static str,
    client: reqwest::Client,
    refresh_tx: Option<UnboundedSender<()>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub due: u64,
    pub unread: u64,
    pub stale_sec: u64,
    pub reviews_7d: u64,
    pub streak_days: u32,
    pub core_version: &'static str,
    pub uptime_sec: i64,
}

impl AppState {
    pub fn new(
        core_version: &'static str,
        store: Store,
        corpus_dir: PathBuf,
        client: reqwest::Client,
        refresh_tx: Option<UnboundedSender<()>>,
    ) -> Self {
        Self {
            started_at_ms: now_ms(),
            store: Mutex::new(store),
            corpus_dir,
            core_version,
            client,
            refresh_tx,
        }
    }

    pub fn started_at_ms(&self) -> i64 {
        self.started_at_ms
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    /// Never waits on the network: a missing refresher or a full channel is
    /// simply `false`.
    pub fn request_refresh(&self) -> bool {
        self.refresh_tx
            .as_ref()
            .is_some_and(|tx| tx.send(()).is_ok())
    }

    pub fn snapshot(&self, new_per_day: u32, now_ms: i64) -> Result<Snapshot, StoreError> {
        let store = self.store.lock().expect("store lock poisoned");
        let due = store.due_count(new_per_day, now_ms)?;
        let unread = store.unread_count(now_ms)?;
        let stats = store.review_stats(now_ms)?;
        Ok(Snapshot {
            due,
            unread,
            stale_sec: 0,
            reviews_7d: stats.reviews_7d,
            streak_days: stats.streak_days,
            core_version: self.core_version,
            uptime_sec: now_ms.saturating_sub(self.started_at_ms) / 1000,
        })
    }

    pub fn next_lesson(
        &self,
        new_per_day: u32,
        now_ms: i64,
    ) -> Result<Option<NextLesson>, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .next_lesson(new_per_day, now_ms)
    }

    pub fn grade(
        &self,
        card_id: &str,
        grade: Grade,
        elapsed_ms: i64,
        now_ms: i64,
    ) -> Result<GradeResult, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .grade(card_id, grade, elapsed_ms, now_ms)
    }

    pub fn reveal(&self, card_id: &str) -> Result<Reveal, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .reveal(card_id)
    }

    /// A headline was opened: make sure a recall card exists for it.
    pub fn touch_item(&self, item_id: &str, now_ms: i64) -> Result<bool, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .create_feed_pill(item_id, now_ms)
    }

    pub fn claim_reminder(
        &self,
        new_per_day: u32,
        now_ms: i64,
    ) -> Result<Option<Reminder>, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .claim_reminder(new_per_day, now_ms)
    }

    pub fn reload_corpus(&self) -> Result<LoadStats, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .load_corpus(&self.corpus_dir)
    }

    pub fn all_sources(&self, specs: &[SourceSpec]) -> Result<Vec<SourceCache>, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .all_sources(specs)
    }

    pub fn due_sources(
        &self,
        specs: &[SourceSpec],
        now_ms: i64,
    ) -> Result<Vec<SourceCache>, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .due_sources(specs, now_ms)
    }

    pub fn ingest(
        &self,
        source_id: &str,
        items: &[Item],
        etag: Option<&str>,
        last_modified: Option<&str>,
        fetched_at_ms: i64,
    ) -> Result<(), StoreError> {
        self.store.lock().expect("store lock poisoned").ingest(
            source_id,
            items,
            etag,
            last_modified,
            fetched_at_ms,
        )
    }

    pub fn record_source_error(
        &self,
        source_id: &str,
        message: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .record_source_error(source_id, message, now_ms)
    }

    pub fn prune(&self, now_ms: i64) -> Result<usize, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .prune(now_ms)
    }

    /// Count unread before marking, so the response describes what was there.
    pub fn feed_list(
        &self,
        limit: u32,
        mark_seen: bool,
        now_ms: i64,
    ) -> Result<(Vec<Item>, u64), StoreError> {
        let mut store = self.store.lock().expect("store lock poisoned");
        let unread = store.unread_count(now_ms)?;
        if mark_seen {
            store.mark_seen(now_ms)?;
        }
        let items = store.list_items(limit, now_ms)?;
        Ok((items, unread))
    }
}

pub fn now_ms() -> i64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the UNIX epoch");
    elapsed.as_millis() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppState {
        AppState::new(
            "0.1.0",
            Store::open_in_memory().expect("in-memory store"),
            PathBuf::from("/nonexistent"),
            reqwest::Client::new(),
            None,
        )
    }

    #[test]
    fn fresh_snapshot_is_empty() {
        let state = state();
        let snap = state.snapshot(3, now_ms()).expect("snapshot");
        assert_eq!(snap.due, 0);
        assert_eq!(snap.unread, 0);
        assert_eq!(snap.stale_sec, 0);
        assert_eq!(snap.reviews_7d, 0);
        assert_eq!(snap.streak_days, 0);
        assert_eq!(snap.core_version, "0.1.0");
        assert!(snap.uptime_sec >= 0);
    }

    #[test]
    fn started_at_is_recent() {
        let state = state();
        let drift = now_ms() - state.started_at_ms();
        assert!((0..5_000).contains(&drift), "unexpected drift: {drift}ms");
    }

    #[test]
    fn snapshot_and_feed_list_report_unread_before_marking() {
        let state = state();
        let now = now_ms();
        let item = Item {
            id: "abc".to_string(),
            source: "hn".to_string(),
            title: "A story".to_string(),
            url: "https://example.com/a".to_string(),
            summary: String::new(),
            published_at_ms: now,
            age_sec: 0,
            weight: 1.0,
        };
        state.ingest("hn", &[item], None, None, now).unwrap();

        let snapshot = state.snapshot(3, now).unwrap();
        assert_eq!(snapshot.unread, 1);

        let (items, unread) = state.feed_list(30, true, now).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(unread, 1);
        assert_eq!(state.snapshot(3, now).unwrap().unread, 0);
    }

    #[test]
    fn refresh_is_rejected_without_a_channel() {
        assert!(!state().request_refresh());
    }

    #[test]
    fn refresh_is_accepted_with_a_channel() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let state = AppState::new(
            "0.1.0",
            Store::open_in_memory().expect("in-memory store"),
            PathBuf::from("/nonexistent"),
            reqwest::Client::new(),
            Some(tx),
        );
        assert!(state.request_refresh());
        assert!(rx.try_recv().is_ok());
    }
}
