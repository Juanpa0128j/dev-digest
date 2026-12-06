//! SQLite persistence for cards, schedules, reviews and news.

use std::path::Path;
use std::time::Duration;

use chrono::{Local, TimeZone};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use schema::MIGRATIONS;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Stable short id for a deck prompt or a generated card.
pub(crate) fn short_hash(value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    format!("{:x}", hasher.finalize())[..16].to_string()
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

mod cards;
mod corpus;
mod feeds;
mod generation;
mod inbox;
mod recall;
mod reminder;
mod schema;
mod types;

pub use types::*;

#[cfg(test)]
mod tests;
