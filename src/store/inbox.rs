//! The generation inbox: cards the model wrote, waiting for a human yes.
//!
//! A pending card is stored with `origin = 'generated'` and `pending = 1`. It is
//! readable (`inbox.list`, `inbox.reveal`) but no scheduler query sees it until
//! `inbox.approve` clears the flag and gives it a fresh schedule.

use chrono::Local;
use rusqlite::{OptionalExtension, params};

use super::*;
use crate::corpus::Lesson;

impl Store {
    /// Store generated lessons as pending. Returns how many were new; a card
    /// with the same id is left alone, including one previously discarded.
    pub fn insert_generated(&mut self, lessons: &[Lesson], now_ms: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut inserted = 0;
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO cards
                    (id, track, concept, source_url, content_hash, lesson_json, active, updated_at_ms, origin, pending)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, 'generated', 1)",
            )?;
            for lesson in lessons {
                let json = serde_json::to_string(lesson)?;
                inserted += stmt.execute(params![
                    lesson.id,
                    lesson.track,
                    lesson.concept,
                    lesson.source,
                    short_hash(&json),
                    json,
                    now_ms,
                ])?;
            }
        }
        tx.commit()?;
        Ok(inserted)
    }

    pub fn pending_count(&self) -> Result<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM cards WHERE active = 1 AND pending = 1",
            [],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    pub fn inbox_cards(&self, limit: u32) -> Result<Vec<Card>> {
        let mut stmt = self.conn.prepare(
            "SELECT lesson_json FROM cards
             WHERE active = 1 AND pending = 1
             ORDER BY updated_at_ms DESC, id ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| row.get::<_, String>(0))?;
        let mut cards = Vec::new();
        for row in rows {
            let lesson: Lesson = serde_json::from_str(&row?)?;
            cards.push(Card::from_lesson(&lesson));
        }
        Ok(cards)
    }

    /// Move a pending card into the new-card queue.
    pub fn approve(&mut self, card_id: &str) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE cards SET pending = 0 WHERE id = ?1 AND pending = 1 AND active = 1",
            [card_id],
        )?;
        if changed == 1 {
            tx.execute(
                "INSERT OR IGNORE INTO schedule (card_id, due_at_ms) VALUES (?1, 0)",
                [card_id],
            )?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    /// Deactivate any card that did not come from the authored corpus. A
    /// pending card never returns: its id stays in the table.
    pub fn discard(&mut self, card_id: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE cards SET active = 0 WHERE id = ?1 AND origin <> 'authored'",
            [card_id],
        )?;
        Ok(changed == 1)
    }

    /// Generated cards already accepted into the inbox today, for the daily cap.
    pub fn generated_today(&self, now_ms: i64) -> Result<u32> {
        let Some(day) = local_day(now_ms) else {
            return Ok(0);
        };
        let stored: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'gen_day'", [], |row| {
                row.get(0)
            })
            .optional()?;
        if stored.as_deref() != Some(day.as_str()) {
            return Ok(0);
        }
        let count: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'gen_count'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(count.and_then(|value| value.parse().ok()).unwrap_or(0))
    }

    pub fn record_generated(&mut self, count: usize, now_ms: i64) -> Result<()> {
        let Some(day) = local_day(now_ms) else {
            return Ok(());
        };
        let total = self.generated_today(now_ms)? + count as u32;
        for (key, value) in [("gen_day", day), ("gen_count", total.to_string())] {
            self.conn.execute(
                "INSERT INTO meta(key, value) VALUES(?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        Ok(())
    }
}

fn local_day(now_ms: i64) -> Option<String> {
    Local
        .timestamp_millis_opt(now_ms)
        .earliest()
        .map(|local| local.date_naive().to_string())
}
