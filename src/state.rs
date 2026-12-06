//! Daemon state: the started-at clock plus the shared store.
//!
//! Every store access is one lock followed by one method call; the lock is
//! never held across an await.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;

use crate::generate;
use crate::news::SourceSpec;
use crate::scheduler::Grade;
use crate::store::{
    Card, GenerationJob, GenerationStatus, GradeResult, Item, LessonQueue, LoadStats, NextLesson,
    Reminder, Reveal, SourceCache, Store, StoreError,
};

/// Everything the generator needs from startup: the job channel, the loaded
/// config, and the file the settings page writes.
pub struct GeneratorSetup {
    pub tx: Option<UnboundedSender<()>>,
    pub config: Option<generate::Config>,
    pub path: PathBuf,
}

impl GeneratorSetup {
    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            tx: None,
            config: None,
            path: generate::config_path(),
        }
    }
}

pub struct AppState {
    started_at_ms: i64,
    store: Mutex<Store>,
    corpus_dir: PathBuf,
    core_version: &'static str,
    client: reqwest::Client,
    refresh_tx: Option<UnboundedSender<()>>,
    generate_tx: Option<UnboundedSender<()>>,
    generator: Mutex<Option<generate::Config>>,
    generator_path: PathBuf,
    generate_error: Mutex<Option<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub due: u64,
    pub unread: u64,
    pub pending: u64,
    pub stale_sec: u64,
    pub reviews_7d: u64,
    pub streak_days: u32,
    pub core_version: &'static str,
    pub uptime_sec: i64,
    pub generator_ready: bool,
    pub generator_error: Option<String>,
    pub generating: bool,
    pub generation_queued: u64,
    pub generated_today: u32,
}

impl AppState {
    pub fn new(
        core_version: &'static str,
        store: Store,
        corpus_dir: PathBuf,
        client: reqwest::Client,
        refresh_tx: Option<UnboundedSender<()>>,
        generator: GeneratorSetup,
    ) -> Self {
        let generate_error = store.latest_generation_error().ok().flatten();
        Self {
            started_at_ms: now_ms(),
            store: Mutex::new(store),
            corpus_dir,
            core_version,
            client,
            refresh_tx,
            generate_tx: generator.tx,
            generator: Mutex::new(generator.config),
            generator_path: generator.path,
            generate_error: Mutex::new(generate_error),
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
        let pending = store.pending_count()?;
        let generation = store.generation_status(now_ms)?;
        Ok(Snapshot {
            due,
            unread,
            pending,
            stale_sec: 0,
            reviews_7d: stats.reviews_7d,
            streak_days: stats.streak_days,
            core_version: self.core_version,
            uptime_sec: now_ms.saturating_sub(self.started_at_ms) / 1000,
            generator_ready: self
                .generator
                .lock()
                .map(|config| config.is_some())
                .unwrap_or(false),
            generator_error: self
                .generate_error
                .lock()
                .ok()
                .and_then(|error| error.clone()),
            generating: generation.running > 0,
            generation_queued: generation.queued,
            generated_today: generation.generated_today,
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

    pub fn lesson_queue(
        &self,
        new_per_day: u32,
        now_ms: i64,
        limit: u32,
    ) -> Result<LessonQueue, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .lesson_queue(new_per_day, now_ms, limit)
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

    pub fn generator_ready(&self) -> bool {
        self.generator
            .lock()
            .map(|config| config.is_some())
            .unwrap_or(false)
    }

    pub fn generator_settings(&self) -> generate::SettingsView {
        let current = self.generator.lock().ok().and_then(|config| config.clone());
        generate::view(current.as_ref())
    }

    /// Validate a settings form, write it as a private file, and apply it
    /// without restarting the daemon.
    pub fn save_generator_settings(
        &self,
        input: generate::SettingsInput,
    ) -> Result<generate::SettingsView, String> {
        let current = self
            .generator
            .lock()
            .map_err(|_| "generator lock poisoned".to_string())?
            .clone();
        let mut next = generate::apply(current.as_ref(), input)?;
        if next.session.is_empty() {
            next.session = generate::session_for(&self.generator_path);
        }
        generate::save_to(&self.generator_path, &next)?;
        *self
            .generator
            .lock()
            .map_err(|_| "generator lock poisoned".to_string())? = Some(next.clone());
        if let Ok(mut error) = self.generate_error.lock() {
            *error = None;
        }
        Ok(generate::view(Some(&next)))
    }

    /// Persist a batch, then wake the worker. Never waits on the network.
    pub fn request_generate(
        &self,
        topics: Option<Vec<String>>,
        count: Option<u32>,
    ) -> Result<Option<i64>, StoreError> {
        let Some(tx) = &self.generate_tx else {
            return Ok(None);
        };
        let Some(config) = self.generator.lock().ok().and_then(|config| config.clone()) else {
            return Ok(None);
        };
        let topics = topics
            .filter(|list| !list.is_empty())
            .unwrap_or_else(|| config.topics.clone());
        let count = count.unwrap_or(config.per_batch).clamp(1, config.per_batch);
        let job_id = {
            let mut store = self.store.lock().expect("store lock poisoned");
            store.enqueue_generation(&topics, count, now_ms())?
        };
        if let Ok(mut error) = self.generate_error.lock() {
            *error = None;
        }
        let _ = tx.send(());
        Ok(Some(job_id))
    }

    pub fn claim_generation(&self, now_ms: i64) -> Result<Option<GenerationJob>, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .claim_generation(now_ms)
    }

    pub fn finish_generation(
        &self,
        job_id: i64,
        inserted: usize,
        error: Option<&str>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .finish_generation(job_id, inserted, error, now_ms)?;
        if let Ok(mut current) = self.generate_error.lock() {
            *current = error.map(str::to_string);
        }
        Ok(())
    }

    /// Cancel queued batches only; a running request is allowed to finish.
    pub fn cancel_generation(&self, job_id: Option<i64>) -> Result<usize, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .cancel_queued_generations(job_id, now_ms())
    }

    pub fn generation_active(&self) -> bool {
        match self.store.lock().map(|store| store.generation_counts()) {
            Ok(Ok((queued, running))) => queued + running > 0,
            // If the database cannot be read, keep the daemon alive rather
            // than risk killing a batch.
            _ => true,
        }
    }

    /// One job: a few cards per topic, stored pending. Topics that fail are
    /// reported and do not discard the cards the other topics produced.
    pub async fn run_generation(&self, job: GenerationJob) -> Result<generate::Outcome, String> {
        let config = self
            .generator
            .lock()
            .map_err(|_| "generator lock poisoned".to_string())?
            .clone()
            .ok_or_else(|| "generator is not configured".to_string())?;

        let count = job.count.clamp(1, config.per_batch);
        let topics = job.topics;
        if topics.is_empty() {
            return Err("no topics were queued".to_string());
        }
        let total = topics.len().max(1) as u32;
        // Everything already on disk, so the model can be told what not to
        // repeat and repeats can be dropped after parsing. The newest 2000
        // cards cover any realistic library.
        let known = {
            let store = self.store.lock().expect("store lock poisoned");
            store.known_cards(2_000).map_err(|err| err.to_string())?
        };
        let mut lessons = Vec::new();
        let mut errors = Vec::new();
        for (index, topic) in topics.iter().enumerate() {
            let want = count / total + u32::from((index as u32) < count % total);
            if want == 0 {
                continue;
            }
            match generate::request(&self.client, &config, topic, want, &known).await {
                Ok(mut cards) => {
                    cards.truncate(want as usize);
                    lessons.extend(cards);
                }
                Err(error) => errors.push(format!("{topic}: {error}")),
            }
        }

        let (inserted, pending) = {
            let mut store = self.store.lock().expect("store lock poisoned");
            let inserted = store
                .insert_generated(&lessons, now_ms())
                .map_err(|err| err.to_string())?;
            store
                .record_generated(inserted, now_ms())
                .map_err(|err| err.to_string())?;
            let pending = store.pending_count().map_err(|err| err.to_string())?;
            (inserted, pending)
        };

        let error = (!errors.is_empty()).then(|| errors.join("; "));
        if let Some(error) = &error {
            tracing::warn!(%error, "some generation topics failed");
        }
        Ok(generate::Outcome {
            stats: generate::Stats {
                requested: count,
                inserted,
                pending,
            },
            error,
        })
    }

    pub fn inbox(
        &self,
        limit: u32,
        now_ms: i64,
    ) -> Result<(Vec<Card>, u64, GenerationStatus, Option<String>), StoreError> {
        let store = self.store.lock().expect("store lock poisoned");
        let cards = store.inbox_cards(limit)?;
        let pending = store.pending_count()?;
        let generation = store.generation_status(now_ms)?;
        let error = self
            .generate_error
            .lock()
            .ok()
            .and_then(|error| error.clone());
        Ok((cards, pending, generation, error))
    }

    pub fn approve(&self, card_id: &str) -> Result<bool, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .approve(card_id)
    }

    pub fn dismiss(&self, card_id: &str) -> Result<bool, StoreError> {
        self.store
            .lock()
            .expect("store lock poisoned")
            .discard(card_id)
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
            GeneratorSetup::disabled(),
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
            GeneratorSetup::disabled(),
        );
        assert!(state.request_refresh());
        assert!(rx.try_recv().is_ok());
    }
}
