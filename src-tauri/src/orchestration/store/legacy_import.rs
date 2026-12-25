//! Read-only legacy chat thread importer with corruption quarantine (§11.2 / TASK-11 / CR-09).
//! Reads the real `ai_chat_threads` (`provider_id`) and `ai_chat_messages` tables from `taomni.db`
//! without mutating `taomni.db` so personal chat and history remain untouched.

use super::{LegacyThreadRecord, MigrationReport, OrchestrationStore};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::Path;

impl OrchestrationStore {
    /// Import legacy chat threads from `taomni.db` read-only into `legacy_migrations`.
    /// Queries the real `ai_chat_threads` (`provider_id`) schema from `crate::chat::store`
    /// (falling back to `ai_threads` only if an older custom test schema exists).
    /// Corrupt or blank-title rows are quarantined in `migration_quarantine`.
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

        let has_real_threads: bool = legacy
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ai_chat_threads')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        let has_messages: bool = legacy
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='ai_chat_messages')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);

        let mut records = Vec::new();
        if has_real_threads {
            let query = if has_messages {
                "SELECT t.id, COALESCE(t.title, ''), COALESCE(t.provider_id, 'deepseek'),
                        COALESCE(t.updated_at, t.created_at, 0), COALESCE(t.created_at, 0),
                        t.linked_session_id, COALESCE(t.source, 'drawer'),
                        (SELECT COUNT(*) FROM ai_chat_messages m WHERE m.thread_id = t.id)
                 FROM ai_chat_threads t ORDER BY t.created_at ASC"
            } else {
                "SELECT t.id, COALESCE(t.title, ''), COALESCE(t.provider_id, 'deepseek'),
                        COALESCE(t.updated_at, t.created_at, 0), COALESCE(t.created_at, 0),
                        t.linked_session_id, COALESCE(t.source, 'drawer'), 0
                 FROM ai_chat_threads t ORDER BY t.created_at ASC"
            };
            let mut stmt = legacy
                .prepare(query)
                .map_err(|e| format!("query legacy ai_chat_threads failed: {e}"))?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, i64>(7)?,
                    ))
                })
                .map_err(|e| format!("iterate legacy ai_chat_threads failed: {e}"))?;
            for row in rows {
                match row {
                    Ok((
                        id,
                        title,
                        provider_id,
                        updated_at,
                        created_at,
                        linked_session_id,
                        source,
                        msg_count,
                    )) => {
                        records.push(LegacyThreadRecord {
                            source_kind: format!("legacy_chat:{provider_id}"),
                            source_id: id,
                            source_revision: updated_at.to_string(),
                            title,
                            created_at_ms: created_at,
                            payload: json!({
                                "readOnly": true,
                                "providerId": provider_id,
                                "updatedAtMs": updated_at,
                                "linkedSessionId": linked_session_id,
                                "source": source,
                                "messageCount": msg_count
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
        } else {
            return Ok(MigrationReport {
                imported: 0,
                skipped_duplicates: 0,
                quarantined: 0,
            });
        }
        self.migrate_legacy_threads(&records, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_chat_import_reads_real_ai_chat_threads_schema_idempotently_and_survives_backup_restore()
     {
        let dir = tempfile::tempdir().unwrap();
        let legacy_path = dir.path().join("taomni.db");
        let conn = Connection::open(&legacy_path).unwrap();
        // Use the REAL production chat schema (`ai_chat_threads` + `ai_chat_messages`) (CR-09)!
        crate::chat::store::init_chat_tables(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO ai_chat_threads (id, title, provider_id, created_at, updated_at, source)
             VALUES ('th-real-1', 'Production Debug Thread', 'claude_code', 1000, 1500, 'drawer');
             INSERT INTO ai_chat_messages (id, thread_id, role, content, created_at, redacted)
             VALUES ('m-1', 'th-real-1', 'user', 'Check latency', 1100, 0);
             INSERT INTO ai_chat_threads (id, title, provider_id, created_at, updated_at, source)
             VALUES ('th-corrupt', '', 'codex', 2000, 2100, 'drawer');",
        )
        .unwrap();
        drop(conn);

        let orch_db = dir.path().join("orchestration.db");
        let mut store = OrchestrationStore::open(&orch_db, "g1").unwrap();
        let r1 = store
            .import_legacy_chat_from_taomni_db(&legacy_path, 3_000)
            .unwrap();
        assert_eq!(r1.imported, 1);
        assert_eq!(r1.quarantined, 1);
        assert_eq!(r1.skipped_duplicates, 0);

        // Second run must not duplicate already-imported or already-quarantined rows.
        let r2 = store
            .import_legacy_chat_from_taomni_db(&legacy_path, 4_000)
            .unwrap();
        assert_eq!(r2.imported, 0);
        assert_eq!(r2.quarantined, 0);
        assert_eq!(r2.skipped_duplicates, 2);

        // Verify online backup & restore preserves imported legacy metadata and quarantine cleanly!
        let backup_file = dir.path().join("orchestration-backup.db");
        store.backup_to_path(&backup_file).unwrap();
        let restored = OrchestrationStore::open(&backup_file, "g2-restored").unwrap();
        let imported_cnt: i64 = restored
            .conn
            .query_row("SELECT COUNT(*) FROM legacy_migrations", [], |r| r.get(0))
            .unwrap();
        let quarantine_cnt: i64 = restored
            .conn
            .query_row("SELECT COUNT(*) FROM migration_quarantine", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(imported_cnt, 1);
        assert_eq!(quarantine_cnt, 1);

        // Original taomni.db retains both rows untouched for personal chat.
        let check = Connection::open(&legacy_path).unwrap();
        let count: i64 = check
            .query_row("SELECT COUNT(*) FROM ai_chat_threads", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }
}
