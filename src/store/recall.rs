//! Recall cards: the ones that arrive after the corpus is built.
//!
//! A feed pill is created when you open a headline; it comes due tomorrow and
//! never competes with authored cards for the daily new-card allowance. An
//! imported deck is new material, so it enters at `new_per_day` like a lesson.

use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::*;
use crate::corpus::{Lesson, Question, Snippet};

const MAX_PROMPT_CHARS: usize = 400;
const MAX_ANSWER_CHARS: usize = 2_000;

impl Store {
    /// Turn one news item into a recall card. Returns false when the item is
    /// unknown, has no summary to recall, or already has a card.
    pub fn create_feed_pill(&mut self, item_id: &str, now_ms: i64) -> Result<bool> {
        let row: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT url, title, summary FROM items WHERE id = ?1",
                [item_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((url, title, summary)) = row else {
            return Ok(false);
        };
        if summary.trim().is_empty() {
            return Ok(false);
        }

        self.conn.execute(
            "UPDATE items SET seen_at_ms = ?1 WHERE id = ?2 AND seen_at_ms IS NULL",
            params![now_ms, item_id],
        )?;

        let draft = RecallDraft {
            prompt: "What did this cover?".to_string(),
            answer: summary,
            source: url,
            track: "feed".to_string(),
            concept: title,
        };
        let lesson = draft.into_lesson(format!("feed:{item_id}"));
        // reps = 1: the article was read once, so this is a review due tomorrow
        // rather than a new card waiting for the daily allowance.
        self.insert_recall("feed", &lesson, now_ms + DAY_MS, 1, now_ms)
    }

    /// Insert a deck as new material. A prompt seen before is skipped, so the
    /// same file can be imported twice without duplicating cards.
    pub fn import_recall(
        &mut self,
        deck: &str,
        drafts: &[RecallDraft],
        now_ms: i64,
    ) -> Result<ImportStats> {
        let mut stats = ImportStats::default();
        for draft in drafts {
            let mut draft = draft.clone();
            if draft.track.trim().is_empty() {
                draft.track = deck.to_string();
            }
            if draft.prompt.trim().is_empty() || draft.answer.trim().is_empty() {
                stats.skipped += 1;
                continue;
            }
            let id = format!("import:{}", short_hash(&draft.prompt));
            if self.insert_recall("import", &draft.into_lesson(id), now_ms, 0, now_ms)? {
                stats.imported += 1;
            } else {
                stats.skipped += 1;
            }
        }
        Ok(stats)
    }

    fn insert_recall(
        &mut self,
        origin: &str,
        lesson: &Lesson,
        due_at_ms: i64,
        reps: i64,
        now_ms: i64,
    ) -> Result<bool> {
        let json = serde_json::to_string(lesson)?;
        let tx = self.conn.transaction()?;
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO cards
                (id, track, concept, source_url, content_hash, lesson_json, active, updated_at_ms, origin)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8)",
            params![
                lesson.id,
                lesson.track,
                lesson.concept,
                lesson.source,
                short_hash(&json),
                json,
                now_ms,
                origin,
            ],
        )?;
        if inserted == 1 {
            tx.execute(
                "INSERT INTO schedule (card_id, reps, interval_days, due_at_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![lesson.id, reps, if reps > 0 { 1 } else { 0 }, due_at_ms],
            )?;
        }
        tx.commit()?;
        Ok(inserted == 1)
    }
}

impl RecallDraft {
    fn into_lesson(self, id: String) -> Lesson {
        Lesson {
            id,
            track: truncate(self.track, MAX_PROMPT_CHARS),
            concept: truncate(self.concept, MAX_PROMPT_CHARS),
            source: self.source,
            body: String::new(),
            snippet: Snippet {
                lang: String::new(),
                code: String::new(),
            },
            question: Question {
                kind: "recall".to_string(),
                prompt: truncate(self.prompt, MAX_PROMPT_CHARS),
                options: Vec::new(),
                answer: 0,
                explain: truncate(self.answer, MAX_ANSWER_CHARS),
            },
        }
    }
}

fn truncate(value: String, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value;
    }
    value.chars().take(max_chars).collect()
}

fn short_hash(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    format!("{:x}", hasher.finalize())[..16].to_string()
}
