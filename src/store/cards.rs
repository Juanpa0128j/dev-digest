//! Lesson cards, schedules and reviews.

use chrono::{Local, TimeZone};
use rusqlite::{OptionalExtension, params};

use super::*;
use crate::corpus::Lesson;
use crate::scheduler::{self, Grade, Schedule};

impl Store {
    pub fn due_count(&self, new_per_day: u32, now_ms: i64) -> Result<u64> {
        Ok(self.due_review_count(now_ms)? + u64::from(self.new_allowance(new_per_day, now_ms)?))
    }

    /// Oldest due review first, then a new card if the daily allowance remains.
    pub fn next_lesson(&self, new_per_day: u32, now_ms: i64) -> Result<Option<NextLesson>> {
        let allowance = self.new_allowance(new_per_day, now_ms)?;
        let due = self.due_count(new_per_day, now_ms)?;

        if let Some(id) = self.due_review_ids(now_ms, 1)?.into_iter().next() {
            return Ok(Some(NextLesson {
                card: self.card_by_id(&id)?,
                due,
                new_remaining: allowance,
            }));
        }
        if allowance == 0 {
            return Ok(None);
        }
        let Some(id) = self.new_card_ids(now_ms, allowance, 1)?.into_iter().next() else {
            return Ok(None);
        };
        Ok(Some(NextLesson {
            card: self.card_by_id(&id)?,
            due,
            new_remaining: allowance - 1,
        }))
    }

    /// The reader's browse queue: due reviews, then new cards up to the daily
    /// allowance. The order matches `next_lesson`.
    pub fn lesson_queue(&self, new_per_day: u32, now_ms: i64, limit: u32) -> Result<LessonQueue> {
        let allowance = self.new_allowance(new_per_day, now_ms)?;
        let due = self.due_count(new_per_day, now_ms)?;
        let limit = limit.clamp(1, 200);
        let mut ids = self.due_review_ids(now_ms, limit)?;
        let left = limit.saturating_sub(ids.len() as u32);
        if left > 0 && allowance > 0 {
            ids.extend(self.new_card_ids(now_ms, allowance, left.min(allowance))?);
        }
        let mut cards = Vec::with_capacity(ids.len());
        for id in ids {
            cards.push(self.card_by_id(&id)?);
        }
        Ok(LessonQueue {
            cards,
            due,
            new_remaining: allowance,
        })
    }

    fn due_review_ids(&self, now_ms: i64, limit: u32) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id FROM cards c
             JOIN schedule s ON s.card_id = c.id
             WHERE c.active = 1 AND c.pending = 0 AND (s.reps > 0 OR s.lapses > 0) AND s.due_at_ms <= ?1
             ORDER BY s.due_at_ms ASC, c.id ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![now_ms, limit as i64], |row| row.get(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    }

    fn new_card_ids(&self, now_ms: i64, allowance: u32, limit: u32) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            // Pick from the track with the fewest cards introduced today,
            // so any number of tracks round-robins instead of the old
            // hard-coded rust/swe pair.
            "SELECT c.id FROM cards c
             JOIN schedule s ON s.card_id = c.id
             WHERE c.active = 1 AND c.pending = 0 AND c.origin <> 'feed'
               AND s.first_reviewed_at_ms IS NULL
             ORDER BY (
                 SELECT COUNT(*) FROM cards c2
                 JOIN schedule s2 ON s2.card_id = c2.id
                 WHERE c2.track = c.track AND c2.active = 1
                   AND s2.first_reviewed_at_ms >= ?1
             ) ASC, c.id ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![day_start_ms(now_ms), limit.min(allowance) as i64],
            |row| row.get(0),
        )?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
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

    pub(super) fn load_schedule(&self, card_id: &str) -> Result<Option<Schedule>> {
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
             WHERE c.active = 1 AND c.pending = 0 AND (s.reps > 0 OR s.lapses > 0) AND s.due_at_ms <= ?1",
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
             WHERE c.active = 1 AND c.pending = 0 AND c.origin <> 'feed'
               AND s.first_reviewed_at_ms IS NULL",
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
             WHERE c.active = 1 AND c.pending = 0 AND c.origin <> 'feed'
               AND s.first_reviewed_at_ms IS NOT NULL
               AND s.first_reviewed_at_ms >= ?1",
            [start],
            |row| row.get(0),
        )?;
        Ok(count as u64)
    }

    /// Reviews in the last seven days, and consecutive local days with a review.
    pub fn review_stats(&self, now_ms: i64) -> Result<ReviewStats> {
        let reviews_7d: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM reviews WHERE reviewed_at_ms >= ?1",
            [now_ms - 7 * DAY_MS],
            |row| row.get(0),
        )?;

        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT reviewed_at_ms FROM reviews
             WHERE reviewed_at_ms >= ?1 ORDER BY reviewed_at_ms DESC",
        )?;
        let rows = stmt.query_map([now_ms - 90 * DAY_MS], |row| row.get::<_, i64>(0))?;
        let mut days = std::collections::HashSet::new();
        for row in rows {
            let ms = row?;
            if let Some(local) = Local.timestamp_millis_opt(ms).earliest() {
                days.insert(local.date_naive());
            }
        }

        let streak_days = Local
            .timestamp_millis_opt(now_ms)
            .earliest()
            .map(|local| local.date_naive())
            .map(|today| -> u32 {
                // A streak survives until the end of today, but not a missed day.
                let mut cursor = if days.contains(&today) {
                    today
                } else {
                    match today.pred_opt() {
                        Some(yesterday) => yesterday,
                        None => return 0,
                    }
                };
                let mut streak = 0;
                while days.contains(&cursor) {
                    streak += 1;
                    match cursor.pred_opt() {
                        Some(previous) => cursor = previous,
                        None => break,
                    }
                }
                streak
            })
            .unwrap_or(0);

        Ok(ReviewStats {
            reviews_7d: reviews_7d as u64,
            streak_days,
        })
    }
}
