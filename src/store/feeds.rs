//! News sources and items.

use rusqlite::{OptionalExtension, params};

use super::*;
use crate::news::SourceSpec;

impl Store {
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
