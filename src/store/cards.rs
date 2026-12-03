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

    /// Claim today's reminder at most once. `None` means nothing is due, or
    /// this local day was already claimed.
    pub fn claim_reminder(&self, new_per_day: u32, now_ms: i64) -> Result<Option<Reminder>> {
        let Some(day) = Local
            .timestamp_millis_opt(now_ms)
            .earliest()
            .map(|local| local.date_naive().to_string())
        else {
            return Ok(None);
        };

        let due = self.due_count(new_per_day, now_ms)?;
        if due == 0 {
            return Ok(None);
        }

        let last: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'reminder_day'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if last.as_deref() == Some(day.as_str()) {
            return Ok(None);
        }

        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES('reminder_day', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [&day],
        )?;

        Ok(Some(Reminder {
            due,
            unread: self.unread_count(now_ms)?,
        }))
    }
}

/// New cards alternate between tracks as they are introduced.
fn preferred_track(new_today: u64) -> &'static str {
    if new_today.is_multiple_of(2) {
        "rust"
    } else {
        "swe"
    }
}
