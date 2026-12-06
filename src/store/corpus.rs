//! Corpus loading: parse lesson files and upsert them.

use std::collections::HashSet;
use std::path::Path;

use rusqlite::params;
use sha2::{Digest, Sha256};

use super::*;
use crate::corpus;

impl Store {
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
            let mut stmt =
                tx.prepare("SELECT id, content_hash, active FROM cards WHERE origin = 'authored'")?;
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

        tx.execute("UPDATE cards SET active = 0 WHERE origin = 'authored'", [])?;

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
}

fn hash_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
