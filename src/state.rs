//! Daemon state: the started-at clock plus the shared store.
//!
//! Every store access is one lock followed by one method call; the lock is
//! never held across an await.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use crate::scheduler::Grade;
use crate::store::{GradeResult, LoadStats, NextLesson, Reveal, Store, StoreError};

pub struct AppState {
    started_at_ms: i64,
    store: Mutex<Store>,
    corpus_dir: PathBuf,
    core_version: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub due: u64,
    pub unread: u64,
    pub stale_sec: u64,
    pub core_version: &'static str,
    pub uptime_sec: i64,
}

impl AppState {
    pub fn new(core_version: &'static str, store: Store, corpus_dir: PathBuf) -> Self {
        Self {
            started_at_ms: now_ms(),
            store: Mutex::new(store),
            corpus_dir,
            core_version,
        }
    }

    pub fn started_at_ms(&self) -> i64 {
        self.started_at_ms
    }

    pub fn snapshot(&self, new_per_day: u32, now_ms: i64) -> Result<Snapshot, StoreError> {
        let due = self
            .store
            .lock()
            .expect("store lock poisoned")
            .due_count(new_per_day, now_ms)?;
        Ok(Snapshot {
            due,
            unread: 0,
            stale_sec: 0,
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

    pub fn reload_corpus(&self) -> Result<LoadStats, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .load_corpus(&self.corpus_dir)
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
        )
    }

    #[test]
    fn fresh_snapshot_is_empty() {
        let state = state();
        let snap = state.snapshot(3, now_ms()).expect("snapshot");
        assert_eq!(snap.due, 0);
        assert_eq!(snap.unread, 0);
        assert_eq!(snap.stale_sec, 0);
        assert_eq!(snap.core_version, "0.1.0");
        assert!(snap.uptime_sec >= 0);
    }

    #[test]
    fn started_at_is_recent() {
        let state = state();
        let drift = now_ms() - state.started_at_ms();
        assert!((0..5_000).contains(&drift), "unexpected drift: {drift}ms");
    }
}
