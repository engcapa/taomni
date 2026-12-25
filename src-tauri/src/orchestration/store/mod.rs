//! SQLite persistence, backup coordination, and legacy migration for orchestration (§3.1, §11).

pub mod legacy_import;
pub mod schema;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LegacyThreadRecord {
    pub source_kind: String,
    pub source_id: String,
    pub source_revision: String,
    pub title: String,
    pub created_at_ms: i64,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub imported: usize,
    pub skipped_duplicates: usize,
    pub quarantined: usize,
}

pub struct OrchestrationStore {
    pub(crate) conn: Connection,
    pub(crate) generation: String,
    pub(crate) max_concurrent_slots: usize,
}

impl OrchestrationStore {
    pub fn open(path: &Path, generation: impl Into<String>) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create orchestration store dir: {e}"))?;
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("failed to open orchestration store: {e}"))?;
        schema::initialize_connection(&conn)?;
        let slots: i64 = conn.query_row(
            "SELECT COALESCE((SELECT CAST(value_json AS INTEGER) FROM settings WHERE key='max_concurrent_slots'),3)", [], |row| row.get(0)
        ).map_err(|e| e.to_string())?;
        if !(1..=16).contains(&slots) {
            return Err("invalid orchestration slot setting".into());
        }
        let mut store = Self {
            conn,
            generation: generation.into(),
            max_concurrent_slots: slots as usize,
        };
        store
            .atomic(|store| {
                let now = now_ms();
                store.recover_unsettled_effects(now)?;
                // No surviving process identity can be proved by this writer. Keep
                // its slot reserved and revoke the old authorization before serving.
                let orphaned = store
                    .conn
                    .prepare(
                        "SELECT id FROM dispatches WHERE state IN ('starting','active','stopping')",
                    )
                    .and_then(|mut stmt| {
                        stmt.query_map([], |row| row.get::<_, String>(0))?
                            .collect::<rusqlite::Result<Vec<_>>>()
                    })
                    .map_err(|e| super::scheduler::store_err("recover orphaned dispatches", e))?;
                for id in orphaned {
                    store.abandon_dispatch(&id, now)?;
                }
                Ok(())
            })
            .map_err(|e| e.message_key)?;
        Ok(store)
    }

    pub fn open_read_only(path: &Path, generation: impl Into<String>) -> Result<Self, String> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("failed to open read-only orchestration store: {e}"))?;
        schema::verify_read_only_schema(&conn)?;
        let slots: i64 = conn
            .query_row(
                "SELECT COALESCE((SELECT CAST(value_json AS INTEGER) FROM settings WHERE key='max_concurrent_slots'),3)",
                [],
                |row| row.get(0),
            )
            .unwrap_or(3)
            .clamp(1, 16);
        Ok(Self {
            conn,
            generation: generation.into(),
            max_concurrent_slots: slots as usize,
        })
    }

    pub fn open_in_memory(generation: impl Into<String>) -> Result<Self, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("failed to open in-memory orchestration store: {e}"))?;
        schema::initialize_connection(&conn)?;
        Ok(Self {
            conn,
            generation: generation.into(),
            max_concurrent_slots: 3,
        })
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    pub fn max_concurrent_slots(&self) -> usize {
        self.max_concurrent_slots
    }

    #[cfg(test)]
    pub fn set_max_concurrent_slots(&mut self, slots: usize) -> usize {
        self.save_max_concurrent_slots(slots)
            .expect("initialize slot limit")
    }

    pub fn save_max_concurrent_slots(&mut self, slots: usize) -> rusqlite::Result<usize> {
        let clamped = slots.clamp(1, 16);
        self.conn.execute(
            "INSERT INTO settings(key, value_json, updated_at) VALUES('max_concurrent_slots', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![json!(clamped).to_string(), now_ms()],
        )?;
        self.max_concurrent_slots = clamped;
        Ok(clamped)
    }

    pub fn append_event(
        &self,
        run_id: Option<&str>,
        entity_id: &str,
        revision: i64,
        event_type: &str,
        projection: &Value,
        now: i64,
    ) -> Result<u64, String> {
        self.conn
            .execute(
                "INSERT INTO events(generation, run_id, entity_id, revision, event_type, projection_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    self.generation,
                    run_id,
                    entity_id,
                    revision,
                    event_type,
                    projection.to_string(),
                    now,
                ],
            )
            .map_err(|e| format!("failed to append event: {e}"))?;
        Ok(self.conn.last_insert_rowid() as u64)
    }

    pub fn watermark_seq(&self) -> Result<u64, String> {
        let seq: Option<i64> = self
            .conn
            .query_row("SELECT MAX(seq) FROM events", [], |row| row.get(0))
            .map_err(|e| format!("failed to query watermark: {e}"))?;
        Ok(seq.unwrap_or(0) as u64)
    }

    /// Consistent SQLite online backup (§11.3) — safe while WAL is active.
    pub fn backup_to_path(&self, destination: &Path) -> Result<(), String> {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create backup dir: {e}"))?;
        }
        let mut dst = Connection::open(destination)
            .map_err(|e| format!("failed to open backup target: {e}"))?;
        let backup = rusqlite::backup::Backup::new(&self.conn, &mut dst)
            .map_err(|e| format!("failed to initialize sqlite backup: {e}"))?;
        backup
            .run_to_completion(100, std::time::Duration::from_millis(5), None)
            .map_err(|e| format!("sqlite backup failed: {e}"))?;
        Ok(())
    }

    /// Idempotent legacy thread migration with corruption quarantine (§11.2 / TASK-11).
    pub fn migrate_legacy_threads(
        &mut self,
        records: &[LegacyThreadRecord],
        now: i64,
    ) -> Result<MigrationReport, String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("migration tx begin failed: {e}"))?;
        let mut report = MigrationReport {
            imported: 0,
            skipped_duplicates: 0,
            quarantined: 0,
        };
        for rec in records {
            if rec.source_kind.trim().is_empty()
                || rec.source_id.trim().is_empty()
                || rec.source_revision.trim().is_empty()
                || rec.title.trim().is_empty()
            {
                let already_quarantined: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM migration_quarantine WHERE source_kind = ?1 AND source_id = ?2 LIMIT 1",
                        params![rec.source_kind, rec.source_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| format!("failed to check quarantine duplicate: {e}"))?;
                if already_quarantined.is_some() {
                    report.skipped_duplicates += 1;
                    continue;
                }
                tx.execute(
                    "INSERT INTO migration_quarantine(source_kind, source_id, reason, quarantined_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![
                        rec.source_kind,
                        rec.source_id,
                        "missing required legacy thread fields",
                        now
                    ],
                )
                .map_err(|e| format!("failed to quarantine legacy record: {e}"))?;
                report.quarantined += 1;
                continue;
            }
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM legacy_migrations WHERE source_kind = ?1 AND source_id = ?2 AND source_revision = ?3",
                    params![rec.source_kind, rec.source_id, rec.source_revision],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| format!("failed to check legacy migration duplicate: {e}"))?;
            if exists.is_some() {
                report.skipped_duplicates += 1;
                continue;
            }
            tx.execute(
                "INSERT INTO legacy_migrations(source_kind, source_id, source_revision, imported_at, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    rec.source_kind,
                    rec.source_id,
                    rec.source_revision,
                    now,
                    json!({"title": rec.title, "createdAtMs": rec.created_at_ms, "payload": rec.payload}).to_string()
                ],
            )
            .map_err(|e| format!("failed to insert legacy migration: {e}"))?;
            report.imported += 1;
        }
        tx.commit()
            .map_err(|e| format!("migration tx commit failed: {e}"))?;
        Ok(report)
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
