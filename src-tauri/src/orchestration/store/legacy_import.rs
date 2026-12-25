//! Read-only legacy chat thread importer with corruption quarantine (§11.2 / TASK-11).
//! Reads legacy `taomni.db` without mutating it so personal chat & history remain untouched.

use super::{LegacyThreadRecord, MigrationReport, OrchestrationStore};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::Path;

impl OrchestrationStore {
    /// Import legacy chat threads from `taomni.db` read-only into `legacy_migrations`.
    /// Corrupt or incomplete rows are quarantined in `migration_quarantine`.
    /// Re-running on an already-migrated database skips all previously imported revisions.
    pub fn import_legacy_chat_from_taomni_db(
        &mut self,
        taomni_db_path: &Path,
        now: i64,
    ) -> Result<MigrationReport, String> {
        if !taomni_db_path.is_file() {
            return Ok(MigrationReport {
                imported: 0,
                skipped_duplicates: 0,
                quarantined: 0,
            });
        }
        let legacy = Connection::open_with_flags(
            taomni_db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("failed to open legacy taomni.db read-only: {e}"))?;

        let has_threads: bool = legacy
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ai_threads')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_threads {
            return Ok(MigrationReport {
                imported: 0,
                skipped_duplicates: 0,
                quarantined: 0,
            });
        }

        let mut stmt = legacy
            .prepare(
                "SELECT id, COALESCE(title, ''), COALESCE(provider, 'legacy'),
                        COALESCE(updated_at, created_at, 0), COALESCE(created_at, 0)
                 FROM ai_threads ORDER BY created_at ASC",
            )
            .map_err(|e| format!("query legacy ai_threads failed: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                let id: String = r.get(0)?;
                let title: String = r.get(1)?;
                let provider: String = r.get(2)?;
                let updated_at: i64 = r.get(3)?;
                let created_at: i64 = r.get(4)?;
                Ok((id, title, provider, updated_at, created_at))
            })
            .map_err(|e| format!("iterate legacy ai_threads failed: {e}"))?;

        let mut records = Vec::new();
        for row in rows {
            match row {
                Ok((id, title, provider, updated_at, created_at)) => {
                    records.push(LegacyThreadRecord {
                        source_kind: format!("legacy_chat:{provider}"),
                        source_id: id,
                        source_revision: updated_at.to_string(),
                        title,
                        created_at_ms: created_at,
                        payload: json!({
                            "readOnly": true,
                            "provider": provider,
                            "updatedAtMs": updated_at
                        }),
                    });
                }
                Err(e) => {
                    records.push(LegacyThreadRecord {
                        source_kind: "legacy_chat:corrupt".into(),
                        source_id: String::new(),
                        source_revision: String::new(),
                        title: String::new(),
                        created_at_ms: now,
                        payload: Value::String(e.to_string()),
                    });
                }
            }
        }
        self.migrate_legacy_threads(&records, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_chat_import_is_read_only_idempotent_and_quarantines_corrupt_rows() {
        let dir = tempfile::tempdir().unwrap();
        let legacy_path = dir.path().join("taomni.db");
        let conn = Connection::open(&legacy_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE ai_threads (
                id TEXT PRIMARY KEY,
                title TEXT,
                provider TEXT,
                created_at INTEGER,
                updated_at INTEGER
            );
            INSERT INTO ai_threads VALUES ('th-1', 'Old Debug Chat', 'claude', 1000, 1500);
            INSERT INTO ai_threads VALUES ('th-bad', '', 'codex', 2000, 2100);",
        )
        .unwrap();
        drop(conn);

        let mut store =
            OrchestrationStore::open(&dir.path().join("orchestration.db"), "g1").unwrap();
        let r1 = store
            .import_legacy_chat_from_taomni_db(&legacy_path, 3_000)
            .unwrap();
        assert_eq!(r1.imported, 1);
        assert_eq!(r1.quarantined, 1);
        assert_eq!(r1.skipped_duplicates, 0);

        // Second run must not duplicate already-imported rows.
        let r2 = store
            .import_legacy_chat_from_taomni_db(&legacy_path, 4_000)
            .unwrap();
        assert_eq!(r2.imported, 0);
        assert_eq!(r2.skipped_duplicates, 1);

        // Original taomni.db retains both rows untouched for personal chat.
        let check = Connection::open(&legacy_path).unwrap();
        let count: i64 = check
            .query_row("SELECT COUNT(*) FROM ai_threads", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }
}
