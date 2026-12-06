//! Durable generation batches.
//!
//! `generate.run` writes a row before it wakes the worker. The worker claims
//! the oldest queued row, marks it running, and finishes it. A daemon restart
//! puts running rows back in the queue; card ids are deterministic, so a retry
//! cannot store the same card twice.

use rusqlite::{OptionalExtension, params};

use super::*;
use crate::corpus::Lesson;

impl Store {
    /// Prompts of every card on disk, newest first, including pending and
    /// discarded generated cards. Generation uses this to avoid repeats.
    pub fn known_cards(&self, limit: u32) -> Result<Vec<KnownCard>> {
        let mut stmt = self.conn.prepare(
            "SELECT track, concept, origin, lesson_json FROM cards
             ORDER BY updated_at_ms DESC, id ASC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let mut known = Vec::new();
        for row in rows {
            let (track, concept, origin, json) = row?;
            let lesson: Lesson = serde_json::from_str(&json)?;
            known.push(KnownCard {
                track,
                concept,
                prompt: lesson.question.prompt,
                origin,
            });
        }
        Ok(known)
    }

    pub fn enqueue_generation(
        &mut self,
        topics: &[String],
        count: u32,
        now_ms: i64,
    ) -> Result<i64> {
        let topics = serde_json::to_string(topics)?;
        self.conn.execute(
            "INSERT INTO generation_jobs(topics, count, status, created_at_ms)
             VALUES (?1, ?2, 'queued', ?3)",
            params![topics, i64::from(count), now_ms],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn claim_generation(&mut self, now_ms: i64) -> Result<Option<GenerationJob>> {
        let tx = self.conn.transaction()?;
        let row: Option<(i64, String, i64)> = tx
            .query_row(
                "SELECT id, topics, count FROM generation_jobs
                 WHERE status = 'queued' ORDER BY id ASC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((id, topics, count)) = row else {
            tx.commit()?;
            return Ok(None);
        };
        let topics: Vec<String> = match serde_json::from_str(&topics) {
            Ok(topics) => topics,
            Err(err) => {
                tx.execute(
                    "UPDATE generation_jobs
                     SET status = 'failed', finished_at_ms = ?1, error = ?2
                     WHERE id = ?3",
                    params![now_ms, format!("invalid job topics: {err}"), id],
                )?;
                tx.commit()?;
                return Ok(None);
            }
        };
        let changed = tx.execute(
            "UPDATE generation_jobs SET status = 'running', started_at_ms = ?1
             WHERE id = ?2 AND status = 'queued'",
            params![now_ms, id],
        )?;
        tx.commit()?;
        if changed == 0 {
            return Ok(None);
        }
        Ok(Some(GenerationJob {
            id,
            topics,
            count: count.clamp(1, 30) as u32,
        }))
    }

    pub fn finish_generation(
        &mut self,
        id: i64,
        inserted: usize,
        error: Option<&str>,
        now_ms: i64,
    ) -> Result<()> {
        let status = if error.is_some() && inserted == 0 {
            "failed"
        } else {
            "done"
        };
        self.conn.execute(
            "UPDATE generation_jobs
             SET status = ?1, finished_at_ms = ?2, inserted = ?3, error = ?4
             WHERE id = ?5",
            params![status, now_ms, inserted as i64, error, id],
        )?;
        Ok(())
    }

    /// A daemon killed mid-request leaves a `running` row. Put it back.
    pub fn requeue_running_generations(&mut self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE generation_jobs SET status = 'queued', started_at_ms = NULL
             WHERE status = 'running'",
            [],
        )?)
    }

    /// Cancel queued work only. A running batch is already on the wire and is
    /// allowed to finish; its cards are still useful.
    pub fn cancel_queued_generations(&mut self, job_id: Option<i64>, now_ms: i64) -> Result<usize> {
        let changed = match job_id {
            Some(id) => self.conn.execute(
                "UPDATE generation_jobs SET status = 'cancelled', finished_at_ms = ?1
                 WHERE id = ?2 AND status = 'queued'",
                params![now_ms, id],
            )?,
            None => self.conn.execute(
                "UPDATE generation_jobs SET status = 'cancelled', finished_at_ms = ?1
                 WHERE status = 'queued'",
                [now_ms],
            )?,
        };
        Ok(changed)
    }

    pub fn generation_counts(&self) -> Result<(u64, u64)> {
        let mut stmt = self.conn.prepare(
            "SELECT status, COUNT(*) FROM generation_jobs
             WHERE status IN ('queued', 'running') GROUP BY status",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut queued = 0;
        let mut running = 0;
        for row in rows {
            let (status, count) = row?;
            match status.as_str() {
                "queued" => queued = count as u64,
                "running" => running = count as u64,
                _ => {}
            }
        }
        Ok((queued, running))
    }

    pub fn generation_status(&self, now_ms: i64) -> Result<GenerationStatus> {
        let (queued, running) = self.generation_counts()?;
        Ok(GenerationStatus {
            queued,
            running,
            generated_today: self.generated_today(now_ms)?,
        })
    }

    pub fn latest_generation_error(&self) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT error FROM generation_jobs ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?)
    }
}
