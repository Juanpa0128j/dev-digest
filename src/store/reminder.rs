//! The daily reminder claim, kept beside the lesson data it reads.

use chrono::Local;
use rusqlite::OptionalExtension;

use super::*;

impl Store {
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
