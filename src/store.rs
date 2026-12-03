//! SQLite persistence for cards, schedules and reviews.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use chrono::{Local, TimeZone};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::corpus::{self, Lesson, Snippet};
use crate::news::SourceSpec;
use crate::scheduler::{self, Grade, Schedule};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

const SCHEMA_V1: &str = "
CREATE TABLE cards(
    id TEXT PRIMARY KEY,
    track TEXT NOT NULL,
    concept TEXT NOT NULL,
    source_url TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    lesson_json TEXT NOT NULL,
    active INTEGER NOT NULL DEFAULT 1,
    updated_at_ms INTEGER NOT NULL
);
CREATE TABLE schedule(
    card_id TEXT PRIMARY KEY REFERENCES cards(id) ON DELETE CASCADE,
    ease REAL NOT NULL DEFAULT 2.5,
    interval_days INTEGER NOT NULL DEFAULT 0,
    reps INTEGER NOT NULL DEFAULT 0,
    lapses INTEGER NOT NULL DEFAULT 0,
    due_at_ms INTEGER NOT NULL DEFAULT 0,
    first_reviewed_at_ms INTEGER,
    last_reviewed_at_ms INTEGER
);
CREATE TABLE reviews(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id TEXT NOT NULL,
    grade INTEGER NOT NULL,
    elapsed_ms INTEGER NOT NULL,
    reviewed_at_ms INTEGER NOT NULL,
    ease_after REAL NOT NULL,
    interval_after INTEGER NOT NULL
);
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

const SCHEMA_V2: &str = "
CREATE TABLE sources(
    id TEXT PRIMARY KEY,
    etag TEXT,
    last_modified TEXT,
    last_fetch_ms INTEGER NOT NULL DEFAULT 0,
    last_ok_ms INTEGER,
    last_error TEXT
);
CREATE TABLE items(
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    published_at_ms INTEGER NOT NULL,
    fetched_at_ms INTEGER NOT NULL,
    weight REAL NOT NULL,
    seen_at_ms INTEGER
);
CREATE INDEX items_published ON items(published_at_ms DESC);
CREATE INDEX items_unseen ON items(seen_at_ms) WHERE seen_at_ms IS NULL;
";

const MIGRATIONS: [(i64, &str); 2] = [(1, SCHEMA_V1), (2, SCHEMA_V2)];

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("unknown card: {0}")]
    UnknownCard(String),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LoadStats {
    pub loaded: usize,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub skipped: usize,
}

/// Public card shape. Answer and explain are deliberately absent.
#[derive(Debug, Clone, Serialize)]
pub struct Card {
    pub id: String,
    pub track: String,
    pub concept: String,
    pub body: String,
    pub snippet: Snippet,
    pub question: PublicQuestion,
    pub source_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublicQuestion {
    #[serde(rename = "type")]
    pub kind: String,
    pub prompt: String,
    pub options: Vec<String>,
}

impl Card {
    fn from_lesson(lesson: &Lesson) -> Self {
        Self {
            id: lesson.id.clone(),
            track: lesson.track.clone(),
            concept: lesson.concept.clone(),
            body: lesson.body.clone(),
            snippet: lesson.snippet.clone(),
            question: PublicQuestion {
                kind: lesson.question.kind.clone(),
                prompt: lesson.question.prompt.clone(),
                options: lesson.question.options.clone(),
            },
            source_url: lesson.source.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NextLesson {
    pub card: Card,
    pub due: u64,
    pub new_remaining: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct GradeResult {
    pub answer: i64,
    pub explain: String,
    pub due: u64,
    pub next_due_ms: i64,
    pub interval_days: i64,
    pub ease: f64,
}

/// The answer, for a reader that grades in a second step. Recording a review
/// stays in `grade`; revealing never mutates anything.
#[derive(Debug, Clone, Serialize)]
pub struct Reveal {
    pub answer: i64,
    pub explain: String,
}

/// One news row as the panel sees it. `age_sec` is computed per request.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub id: String,
    pub source: String,
    pub title: String,
    pub url: String,
    pub summary: String,
    pub published_at_ms: i64,
    pub age_sec: i64,
    pub weight: f64,
}

/// Per-source conditional-GET cache and scheduling state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceCache {
    pub id: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_fetch_ms: i64,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        Self::from_conn(conn, true)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::from_conn(conn, false)
    }

    fn from_conn(conn: Connection, disk: bool) -> Result<Self> {
        if disk {
            conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0))?;
        }
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(Duration::from_millis(3000))?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        for (target, sql) in MIGRATIONS {
            if version >= target {
                continue;
            }
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", target)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Upsert every parseable lesson, deactivating cards that disappeared.
    /// Schedules and reviews are never deleted or reset.
    pub fn load_corpus(&mut self, dir: &Path) -> Result<LoadStats> {
        if !dir.is_dir() {
            return Ok(LoadStats::default());
        }

        let (files, errors) = corpus::load_files(dir);
        let now = crate::state::now_ms();
        let tx = self.conn.transaction()?;

        let mut previous = HashSet::new();
        let mut existing = std::collections::HashMap::new();
        {
            let mut stmt = tx.prepare("SELECT id, content_hash, active FROM cards")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;
            for row in rows {
                let (id, hash, active) = row?;
                if active == 1 {
                    previous.insert(id.clone());
                }
                existing.insert(id, (hash, active));
            }
        }

        tx.execute("UPDATE cards SET active = 0", [])?;

        let mut present = HashSet::new();
        let mut added = 0;
        let mut updated = 0;
        {
            let mut upsert_stmt = tx.prepare(
                "INSERT INTO cards (id, track, concept, source_url, content_hash, lesson_json, active, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)
                 ON CONFLICT(id) DO UPDATE SET
                     track = excluded.track,
                     concept = excluded.concept,
                     source_url = excluded.source_url,
                     content_hash = excluded.content_hash,
                     lesson_json = excluded.lesson_json,
                     active = 1,
                     updated_at_ms = excluded.updated_at_ms",
            )?;
            let mut schedule_stmt =
                tx.prepare("INSERT OR IGNORE INTO schedule (card_id, due_at_ms) VALUES (?1, 0)")?;

            for file in &files {
                let bytes = std::fs::read(&file.path)?;
                let hash = hash_bytes(&bytes);
                let lesson_json = serde_json::to_string(&file.lesson)?;

                match existing.get(&file.lesson.id) {
                    None => added += 1,
                    Some((old_hash, active)) => {
                        if old_hash != &hash || *active == 0 {
                            updated += 1;
                        }
                    }
                }

                upsert_stmt.execute(params![
                    file.lesson.id,
                    file.lesson.track,
                    file.lesson.concept,
                    file.lesson.source,
                    hash,
                    lesson_json,
                    now,
                ])?;
                schedule_stmt.execute([&file.lesson.id])?;
                present.insert(file.lesson.id.clone());
            }
        }

        let removed = previous.iter().filter(|id| !present.contains(*id)).count();
        tx.commit()?;

        Ok(LoadStats {
            loaded: files.len(),
            added,
            updated,
            removed,
            skipped: errors.len(),
        })
    }

    pub fn due_count(&self, new_per_day: u32, now_ms: i64) -> Result<u64> {
        Ok(self.due_review_count(now_ms)? + u64::from(self.new_allowance(new_per_day, now_ms)?))
    }

    /// Oldest due review first, then a new card if the daily allowance remains.
    pub fn next_lesson(&self, new_per_day: u32, now_ms: i64) -> Result<Option<NextLesson>> {
        let allowance = self.new_allowance(new_per_day, now_ms)?;
        let due = self.due_count(new_per_day, now_ms)?;

        let review_id: Option<String> = self
            .conn
            .query_row(
                "SELECT c.id FROM cards c
                 JOIN schedule s ON s.card_id = c.id
                 WHERE c.active = 1 AND (s.reps > 0 OR s.lapses > 0) AND s.due_at_ms <= ?1
                 ORDER BY s.due_at_ms ASC, c.id ASC
                 LIMIT 1",
                [now_ms],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = review_id {
            return Ok(Some(NextLesson {
                card: self.card_by_id(&id)?,
                due,
                new_remaining: allowance,
            }));
        }

        if allowance == 0 {
            return Ok(None);
        }
        let new_id: Option<String> = self
            .conn
            .query_row(
                "SELECT c.id FROM cards c
                 JOIN schedule s ON s.card_id = c.id
                 WHERE c.active = 1 AND s.first_reviewed_at_ms IS NULL
                 ORDER BY CASE WHEN c.track = ?1 THEN 0 ELSE 1 END, c.id ASC
                 LIMIT 1",
                // Alternate the track as cards are introduced, so a three-card
                // day is rust, swe, rust rather than a week of one subject.
                [preferred_track(self.new_today(now_ms)?)],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = new_id else {
            return Ok(None);
        };
        Ok(Some(NextLesson {
            card: self.card_by_id(&id)?,
            due,
            new_remaining: allowance - 1,
        }))
    }

    #[allow(dead_code)]
    pub fn next_card(&self, new_per_day: u32, now_ms: i64) -> Result<Option<Card>> {
        Ok(self.next_lesson(new_per_day, now_ms)?.map(|next| next.card))
    }

    pub fn grade(
        &mut self,
        card_id: &str,
        grade: Grade,
        elapsed_ms: i64,
        now_ms: i64,
    ) -> Result<GradeResult> {
        let lesson = self.lesson_by_id(card_id)?;

        let schedule = self.load_schedule(card_id)?.unwrap_or_default();
        let next = scheduler::review(schedule, grade, now_ms);

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO schedule (card_id, ease, interval_days, reps, lapses, due_at_ms, first_reviewed_at_ms, last_reviewed_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(card_id) DO UPDATE SET
                 ease = excluded.ease,
                 interval_days = excluded.interval_days,
                 reps = excluded.reps,
                 lapses = excluded.lapses,
                 due_at_ms = excluded.due_at_ms,
                 first_reviewed_at_ms = excluded.first_reviewed_at_ms,
                 last_reviewed_at_ms = excluded.last_reviewed_at_ms",
            params![
                card_id,
                next.ease,
                next.interval_days,
                next.reps,
                next.lapses,
                next.due_at_ms,
                next.first_reviewed_at_ms,
                next.last_reviewed_at_ms,
            ],
        )?;
        tx.execute(
            "INSERT INTO reviews (card_id, grade, elapsed_ms, reviewed_at_ms, ease_after, interval_after)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                card_id,
                grade.as_i64(),
                elapsed_ms,
                now_ms,
                next.ease,
                next.interval_days,
            ],
        )?;
        tx.commit()?;

        Ok(GradeResult {
            answer: lesson.question.answer,
            explain: lesson.question.explain,
            due: self.due_review_count(now_ms)?,
            next_due_ms: next.due_at_ms,
            interval_days: next.interval_days,
            ease: next.ease,
        })
    }

    pub fn reveal(&self, card_id: &str) -> Result<Reveal> {
        let lesson = self.lesson_by_id(card_id)?;
        Ok(Reveal {
            answer: lesson.question.answer,
            explain: lesson.question.explain,
        })
    }

    fn card_by_id(&self, id: &str) -> Result<Card> {
        Ok(Card::from_lesson(&self.lesson_by_id(id)?))
    }

    fn lesson_by_id(&self, id: &str) -> Result<Lesson> {
        let lesson_json: Option<String> = self
            .conn
            .query_row(
                "SELECT lesson_json FROM cards WHERE id = ?1 AND active = 1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let lesson_json = lesson_json.ok_or_else(|| StoreError::UnknownCard(id.to_string()))?;
        Ok(serde_json::from_str(&lesson_json)?)
    }

    fn load_schedule(&self, card_id: &str) -> Result<Option<Schedule>> {
        self.conn
            .query_row(
                "SELECT ease, interval_days, reps, lapses, due_at_ms, first_reviewed_at_ms, last_reviewed_at_ms
                 FROM schedule WHERE card_id = ?1",
                [card_id],
                |row| {
                    Ok(Schedule {
                        ease: row.get(0)?,
                        interval_days: row.get(1)?,
                        reps: row.get(2)?,
                        lapses: row.get(3)?,
                        due_at_ms: row.get(4)?,
                        first_reviewed_at_ms: row.get(5)?,
                        last_reviewed_at_ms: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
    }

    /// Reviews only: a card lapsed on its first review has `reps = 0` but still
    /// needs to come back, so `lapses > 0` also counts.
    fn due_review_count(&self, now_ms: i64) -> Result<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cards c
             JOIN schedule s ON s.card_id = c.id
             WHERE c.active = 1 AND (s.reps > 0 OR s.lapses > 0) AND s.due_at_ms <= ?1",
            [now_ms],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    /// New cards allowed right now: daily cap minus cards first reviewed today.
    fn new_allowance(&self, new_per_day: u32, now_ms: i64) -> Result<u32> {
        let today = self.new_today(now_ms)?;
        let remaining = u64::from(new_per_day).saturating_sub(today);
        Ok(self.new_total()?.min(remaining) as u32)
    }

    fn new_total(&self) -> Result<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cards c
             JOIN schedule s ON s.card_id = c.id
             WHERE c.active = 1 AND s.first_reviewed_at_ms IS NULL",
            [],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    fn new_today(&self, now_ms: i64) -> Result<u64> {
        let start = day_start_ms(now_ms);
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cards c
             JOIN schedule s ON s.card_id = c.id
             WHERE c.active = 1 AND s.first_reviewed_at_ms IS NOT NULL
               AND s.first_reviewed_at_ms >= ?1",
            [start],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    /// All sources with their cache, whether due or not.
    pub fn all_sources(&self, specs: &[SourceSpec]) -> Result<Vec<SourceCache>> {
        let mut caches = Vec::with_capacity(specs.len());
        for spec in specs {
            let cache = self
                .conn
                .query_row(
                    "SELECT etag, last_modified, last_fetch_ms FROM sources WHERE id = ?1",
                    [spec.id],
                    |row| {
                        Ok(SourceCache {
                            id: spec.id.to_string(),
                            etag: row.get(0)?,
                            last_modified: row.get(1)?,
                            last_fetch_ms: row.get(2)?,
                        })
                    },
                )
                .optional()?
                .unwrap_or_else(|| SourceCache {
                    id: spec.id.to_string(),
                    ..SourceCache::default()
                });
            caches.push(cache);
        }
        Ok(caches)
    }

    /// Sources whose own poll interval has elapsed. Unknown sources are due.
    pub fn due_sources(&self, specs: &[SourceSpec], now_ms: i64) -> Result<Vec<SourceCache>> {
        Ok(self
            .all_sources(specs)?
            .into_iter()
            .filter(|cache| {
                let spec = specs
                    .iter()
                    .find(|spec| spec.id == cache.id)
                    .expect("a cache came from these specs");
                now_ms.saturating_sub(cache.last_fetch_ms) >= spec.every_secs.saturating_mul(1000)
            })
            .collect())
    }

    /// Record a successful fetch and its items in one transaction. A story that
    /// is already stored keeps its `seen_at_ms`.
    pub fn ingest(
        &mut self,
        source_id: &str,
        items: &[Item],
        etag: Option<&str>,
        last_modified: Option<&str>,
        fetched_at_ms: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO sources (id, etag, last_modified, last_fetch_ms, last_ok_ms, last_error)
             VALUES (?1, ?2, ?3, ?4, ?4, NULL)
             ON CONFLICT(id) DO UPDATE SET
                 etag = excluded.etag,
                 last_modified = excluded.last_modified,
                 last_fetch_ms = excluded.last_fetch_ms,
                 last_ok_ms = excluded.last_ok_ms,
                 last_error = NULL",
            params![source_id, etag, last_modified, fetched_at_ms],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO items (id, source, url, title, summary, published_at_ms, fetched_at_ms, weight)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                     title = excluded.title,
                     summary = excluded.summary,
                     published_at_ms = excluded.published_at_ms,
                     weight = excluded.weight",
            )?;
            for item in items {
                stmt.execute(params![
                    item.id,
                    item.source,
                    item.url,
                    item.title,
                    item.summary,
                    item.published_at_ms,
                    fetched_at_ms,
                    item.weight,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Keep the previous items and cache; only the failure and poll time change.
    pub fn record_source_error(
        &mut self,
        source_id: &str,
        message: &str,
        now_ms: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sources (id, last_fetch_ms, last_error) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
                 last_fetch_ms = excluded.last_fetch_ms,
                 last_error = excluded.last_error",
            params![source_id, now_ms, message],
        )?;
        Ok(())
    }

    pub fn list_items(&self, limit: u32, now_ms: i64) -> Result<Vec<Item>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source, url, title, summary, published_at_ms, weight
             FROM items
             ORDER BY published_at_ms DESC, weight DESC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            let published_at_ms: i64 = row.get(5)?;
            Ok(Item {
                id: row.get(0)?,
                source: row.get(1)?,
                url: row.get(2)?,
                title: row.get(3)?,
                summary: row.get(4)?,
                published_at_ms,
                age_sec: now_ms.saturating_sub(published_at_ms).max(0) / 1000,
                weight: row.get(6)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    /// Unseen items published in the last seven days.
    pub fn unread_count(&self, now_ms: i64) -> Result<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM items
             WHERE seen_at_ms IS NULL AND published_at_ms >= ?1",
            [now_ms - 7 * DAY_MS],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    pub fn mark_seen(&mut self, now_ms: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE items SET seen_at_ms = ?1 WHERE seen_at_ms IS NULL",
            [now_ms],
        )?;
        Ok(())
    }

    /// Drop old rows, then cap per source and overall. Returns rows removed.
    pub fn prune(&mut self, now_ms: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut removed = 0;
        removed += tx.execute(
            "DELETE FROM items WHERE published_at_ms < ?1",
            [now_ms - 30 * DAY_MS],
        )?;
        removed += tx.execute(
            "DELETE FROM items WHERE id NOT IN (
                 SELECT id FROM (
                     SELECT id, ROW_NUMBER() OVER (
                         PARTITION BY source
                         ORDER BY published_at_ms DESC, weight DESC, id ASC
                     ) AS rn
                     FROM items
                 ) WHERE rn <= 100
             )",
            [],
        )?;
        removed += tx.execute(
            "DELETE FROM items WHERE id NOT IN (
                 SELECT id FROM items
                 ORDER BY published_at_ms DESC, weight DESC, id ASC
                 LIMIT 1000
             )",
            [],
        )?;
        tx.commit()?;
        Ok(removed)
    }
}

fn hash_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// New cards alternate between tracks as they are introduced.
fn preferred_track(new_today: u64) -> &'static str {
    if new_today.is_multiple_of(2) {
        "rust"
    } else {
        "swe"
    }
}

/// Local midnight for `now_ms`. Ambiguous midnights take the earliest instant;
/// a midnight skipped by a DST jump takes the first valid hour of that day.
pub fn day_start_ms(now_ms: i64) -> i64 {
    let Some(local) = Local.timestamp_millis_opt(now_ms).earliest() else {
        return now_ms - now_ms.rem_euclid(DAY_MS);
    };
    let date = local.date_naive();
    for hour in 0..24 {
        let naive = date
            .and_hms_opt(hour, 0, 0)
            .expect("hour 0..24 is always a valid time");
        if let Some(start) = Local.from_local_datetime(&naive).earliest() {
            return start.timestamp_millis();
        }
    }
    date.and_hms_opt(0, 0, 0)
        .expect("midnight is valid")
        .and_utc()
        .timestamp_millis()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const LESSON: &str = include_str!("../tests/fixtures/corpus/rust/alpha-lesson.md");
    const SWE_LESSON: &str = include_str!("../tests/fixtures/swe-lesson.md");
    const NOW: i64 = 1_700_000_000_000;

    fn corpus_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let track = dir.path().join("rust");
        std::fs::create_dir_all(&track).unwrap();
        std::fs::write(track.join("alpha-lesson.md"), LESSON).unwrap();
        dir
    }

    fn two_track_corpus() -> tempfile::TempDir {
        let dir = corpus_dir();
        let track = dir.path().join("swe");
        std::fs::create_dir_all(&track).unwrap();
        std::fs::write(track.join("gamma-lesson.md"), SWE_LESSON).unwrap();
        dir
    }

    #[test]
    fn new_cards_alternate_between_tracks() {
        let dir = two_track_corpus();
        let mut store = Store::open_in_memory().unwrap();
        store.load_corpus(dir.path()).unwrap();

        let first = store.next_card(3, NOW).unwrap().expect("first new card");
        assert_eq!(first.track, "rust");
        store.grade(&first.id, Grade::Good, 0, NOW).unwrap();

        let second = store.next_card(3, NOW).unwrap().expect("second new card");
        assert_eq!(second.track, "swe");
    }

    #[test]
    fn loads_lessons_and_creates_schedules() {
        let dir = corpus_dir();
        let mut store = Store::open_in_memory().unwrap();
        let stats = store.load_corpus(dir.path()).unwrap();
        assert_eq!(
            stats,
            LoadStats {
                loaded: 1,
                added: 1,
                updated: 0,
                removed: 0,
                skipped: 0,
            }
        );
        assert_eq!(store.due_count(3, NOW).unwrap(), 1);
    }

    #[test]
    fn reloading_unchanged_files_does_not_reset_schedules() {
        let dir = corpus_dir();
        let mut store = Store::open_in_memory().unwrap();
        store.load_corpus(dir.path()).unwrap();
        store
            .grade("rust.alpha-lesson", Grade::Good, 1_000, NOW)
            .unwrap();
        let before = store.load_schedule("rust.alpha-lesson").unwrap().unwrap();
        assert_eq!(before.reps, 1);
        assert_eq!(before.interval_days, 1);

        let stats = store.load_corpus(dir.path()).unwrap();
        assert_eq!(stats.loaded, 1);
        assert_eq!(stats.added, 0);
        assert_eq!(stats.updated, 0);

        let after = store.load_schedule("rust.alpha-lesson").unwrap().unwrap();
        assert_eq!(after, before);
    }

    #[test]
    fn removed_card_stops_appearing_but_keeps_history() {
        let dir = corpus_dir();
        let mut store = Store::open_in_memory().unwrap();
        store.load_corpus(dir.path()).unwrap();
        store
            .grade("rust.alpha-lesson", Grade::Good, 1_000, NOW)
            .unwrap();

        std::fs::remove_file(dir.path().join("rust/alpha-lesson.md")).unwrap();
        let stats = store.load_corpus(dir.path()).unwrap();
        assert_eq!(stats.loaded, 0);
        assert_eq!(stats.removed, 1);
        assert!(store.next_card(3, NOW).unwrap().is_none());
        assert_eq!(store.due_count(3, NOW).unwrap(), 0);

        let schedules: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM schedule", [], |row| row.get(0))
            .unwrap();
        let reviews: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM reviews", [], |row| row.get(0))
            .unwrap();
        assert_eq!(schedules, 1);
        assert_eq!(reviews, 1);
    }

    #[test]
    fn a_card_graded_again_returns_after_the_delay() {
        let dir = corpus_dir();
        let mut store = Store::open_in_memory().unwrap();
        store.load_corpus(dir.path()).unwrap();

        let result = store
            .grade("rust.alpha-lesson", Grade::Again, 1_000, NOW)
            .unwrap();
        assert_eq!(result.interval_days, 0);
        assert_eq!(result.next_due_ms, NOW + 10 * 60 * 1000);

        let later = NOW + 11 * 60 * 1000;
        let card = store.next_card(3, later).unwrap().expect("lapsed card");
        assert_eq!(card.id, "rust.alpha-lesson");
    }

    #[test]
    fn unknown_card_is_an_error() {
        let mut store = Store::open_in_memory().unwrap();
        let err = store
            .grade("rust.missing", Grade::Good, 0, NOW)
            .unwrap_err();
        assert!(matches!(err, StoreError::UnknownCard(_)));
    }

    #[test]
    fn day_start_is_local_midnight() {
        let start = day_start_ms(NOW);
        assert!(start <= NOW);
        assert!(NOW - start < 2 * DAY_MS);
        assert_eq!(day_start_ms(start), start);
    }

    #[test]
    fn a_missing_corpus_dir_is_not_an_error() {
        let mut store = Store::open_in_memory().unwrap();
        let stats = store
            .load_corpus(PathBuf::from("/no/such/corpus").as_path())
            .unwrap();
        assert_eq!(stats, LoadStats::default());
    }

    fn item(source: &str, n: u64, published_at_ms: i64) -> Item {
        Item {
            id: format!("{source}-{n:04}"),
            source: source.to_string(),
            title: format!("title {n}"),
            url: format!("https://example.com/{source}/{n}"),
            summary: format!("summary {n}"),
            published_at_ms,
            age_sec: 0,
            weight: 1.0,
        }
    }

    fn spec(id: &'static str, every_secs: i64) -> SourceSpec {
        SourceSpec {
            id,
            kind: "rss",
            url: "https://example.com/feed",
            every_secs,
            weight: 1.0,
        }
    }

    #[test]
    fn schema_migrates_to_version_two() {
        let store = Store::open_in_memory().unwrap();
        let version: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
        let sources: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM sources", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sources, 0);
    }

    #[test]
    fn migrates_a_version_one_database_without_losing_cards() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO cards
             (id, track, concept, source_url, content_hash, lesson_json, active, updated_at_ms)
             VALUES ('rust.old', 'rust', 'Old', 'https://example.com', 'hash', '{}', 1, 1)",
            [],
        )
        .unwrap();

        let store = Store::from_conn(conn, false).unwrap();
        let version: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
        let cards: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM cards", [], |row| row.get(0))
            .unwrap();
        assert_eq!(cards, 1);
        let items: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(items, 0);
    }

    #[test]
    fn ingest_dedupes_by_id_and_updates_the_row() {
        let mut store = Store::open_in_memory().unwrap();
        let first = item("hn", 1, NOW);
        store
            .ingest(
                "hn",
                std::slice::from_ref(&first),
                Some("\"v1\""),
                None,
                NOW,
            )
            .unwrap();

        let mut updated = first.clone();
        updated.title = "renamed".to_string();
        updated.summary = "new summary".to_string();
        store
            .ingest("hn", &[updated], Some("\"v2\""), None, NOW + 1_000)
            .unwrap();

        let rows = store.list_items(10, NOW + 1_000).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, first.id);
        assert_eq!(rows[0].title, "renamed");
        assert_eq!(rows[0].summary, "new summary");

        let due = store.due_sources(&[spec("hn", 900)], NOW + 1_000).unwrap();
        assert!(due.is_empty());
    }

    #[test]
    fn seen_survives_a_reingest() {
        let mut store = Store::open_in_memory().unwrap();
        let entry = item("hn", 1, NOW);
        store
            .ingest("hn", std::slice::from_ref(&entry), None, None, NOW)
            .unwrap();
        store.mark_seen(NOW + 1_000).unwrap();

        let mut updated = entry.clone();
        updated.title = "changed".to_string();
        store
            .ingest("hn", &[updated], None, None, NOW + 2_000)
            .unwrap();

        let seen: Option<i64> = store
            .conn
            .query_row(
                "SELECT seen_at_ms FROM items WHERE id = ?1",
                [&entry.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(seen, Some(NOW + 1_000));
    }

    #[test]
    fn unread_counts_only_the_last_seven_days_until_marked() {
        let mut store = Store::open_in_memory().unwrap();
        let recent = vec![item("hn", 1, NOW - DAY_MS), item("hn", 2, NOW - 2 * DAY_MS)];
        let old = item("hn", 3, NOW - 8 * DAY_MS);
        store.ingest("hn", &recent, None, None, NOW).unwrap();
        store.ingest("cisa", &[old], None, None, NOW).unwrap();

        assert_eq!(store.unread_count(NOW).unwrap(), 2);
        store.mark_seen(NOW).unwrap();
        assert_eq!(store.unread_count(NOW).unwrap(), 0);
    }

    #[test]
    fn list_items_orders_by_published_then_weight() {
        let mut store = Store::open_in_memory().unwrap();
        let mut heavy = item("hn", 1, NOW);
        heavy.weight = 1.25;
        let light = item("hn", 2, NOW);
        let newest = item("hn", 3, NOW + 1_000);
        store
            .ingest(
                "hn",
                &[heavy.clone(), light.clone(), newest.clone()],
                None,
                None,
                NOW,
            )
            .unwrap();

        let rows = store.list_items(10, NOW).unwrap();
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            vec![newest.id.as_str(), heavy.id.as_str(), light.id.as_str()]
        );
        assert_eq!(rows[0].age_sec, 0);
        assert_eq!(rows[1].age_sec, 0);
    }

    #[test]
    fn prune_drops_old_items_and_keeps_the_newest_hundred_per_source() {
        let mut store = Store::open_in_memory().unwrap();
        let mut items = Vec::new();
        for n in 0..120 {
            items.push(item("hn", n, NOW - 60_000 + n as i64));
        }
        items.push(item("hn", 999, NOW - 40 * DAY_MS));
        items.push(item("cisa", 1, NOW - 1_000));
        store.ingest("hn", &items, None, None, NOW).unwrap();
        store
            .ingest("cisa", &[item("cisa", 1, NOW - 1_000)], None, None, NOW)
            .unwrap();

        store.prune(NOW).unwrap();

        let hn: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM items WHERE source = 'hn'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(hn, 100);
        let oldest_kept: i64 = store
            .conn
            .query_row(
                "SELECT MIN(published_at_ms) FROM items WHERE source = 'hn'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(oldest_kept, NOW - 60_000 + 20);
        let cisa: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM items WHERE source = 'cisa'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(cisa, 1);
    }

    #[test]
    fn due_sources_honours_each_poll_interval() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(
            store
                .due_sources(&[spec("fast", 900), spec("slow", 3600)], NOW)
                .unwrap()
                .len(),
            2
        );

        store
            .ingest("fast", &[item("fast", 1, NOW)], None, None, NOW)
            .unwrap();
        store
            .ingest("slow", &[item("slow", 1, NOW)], None, None, NOW)
            .unwrap();

        let due = store
            .due_sources(&[spec("fast", 900), spec("slow", 3600)], NOW + 901_000)
            .unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, "fast");
        let due = store
            .due_sources(&[spec("fast", 900), spec("slow", 3600)], NOW + 3_601_000)
            .unwrap();
        assert_eq!(due.len(), 2);
    }

    #[test]
    fn all_sources_includes_sources_that_are_not_due() {
        let mut store = Store::open_in_memory().unwrap();
        store.ingest("fast", &[], None, None, NOW).unwrap();
        let specs = [spec("fast", 900)];
        assert!(store.due_sources(&specs, NOW + 1_000).unwrap().is_empty());
        assert_eq!(store.all_sources(&specs).unwrap().len(), 1);
    }

    #[test]
    fn source_error_keeps_the_cache_and_items() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .ingest(
                "hn",
                &[item("hn", 1, NOW)],
                Some("\"etag\""),
                Some("yesterday"),
                NOW,
            )
            .unwrap();
        store
            .record_source_error("hn", "timed out", NOW + 900_000)
            .unwrap();

        let cache = &store
            .due_sources(&[spec("hn", 900)], NOW + 900_000)
            .unwrap();
        assert!(cache.is_empty());
        let (etag, error): (Option<String>, Option<String>) = store
            .conn
            .query_row(
                "SELECT etag, last_error FROM sources WHERE id = 'hn'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(etag.as_deref(), Some("\"etag\""));
        assert_eq!(error.as_deref(), Some("timed out"));
        assert_eq!(store.list_items(10, NOW).unwrap().len(), 1);
    }
}
