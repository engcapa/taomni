//! SQLite persistence, backup coordination, and legacy migration for orchestration (§3.1, §11).

mod backup;
pub(in crate::orchestration) mod delegate_ready_index;
#[cfg(all(test, target_os = "linux"))]
mod delegate_ready_index_native_tests;
pub mod legacy_import;
#[cfg(test)]
mod restore_tests;
pub mod schema;
pub(crate) mod snapshot;
mod upgrade;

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
    // Must outlive Connection, including SQLite's final checkpoint.
    #[cfg(windows)]
    private: Option<taomni_profile_locks::windows_private_files::PrivateSqlite>,
    pub(crate) generation: String,
    pub(crate) max_concurrent_slots: usize,
    live_authorization_clock: bool,
    // A private Gemini answer may only accompany its explicitly approved
    // follow-up while the original unlocked instance still holds the text.
    #[cfg(target_os = "linux")]
    pub(super) gemini_contexts:
        std::collections::BTreeMap<String, std::sync::Weak<super::model_gateway::GeminiContext>>,
}

impl OrchestrationStore {
    pub fn open(path: &Path, generation: impl Into<String>) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create orchestration store dir: {e}"))?;
        }
        #[cfg(windows)]
        let private = Some(
            taomni_profile_locks::windows_private_files::PrivateSqlite::open(path, true)
                .map_err(|_| "orch.error.unsafeDatabaseProfile")?,
        );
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
            #[cfg(windows)]
            private,
            generation: generation.into(),
            max_concurrent_slots: slots as usize,
            live_authorization_clock: false,
            #[cfg(target_os = "linux")]
            gemini_contexts: Default::default(),
        };
        store
            .atomic(|store| {
                let now = now_ms();
                store
                    .conn
                    .execute("DELETE FROM settings WHERE key IN ('retention.preview.v1','document.expiry.v1.pending','artifact.retire.v1.preview','artifact.retire.v1.reconcile','checkpoint.review.v1') OR key GLOB 'provider.recheck.v1.*'", [])
                    .map_err(|e| super::scheduler::store_err("expire old cleanup consent", e))?;
                // Query-local session evidence for usage and budget reconciliation.
                store.conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS usage_identity_session
                       ON sessions(provider,profile_ref,native_session_ref,dispatch_id);
                     CREATE INDEX IF NOT EXISTS usage_observation_session
                       ON usage_records(session_id,provider_instance,account_scope,dispatch_id);"
                ).map_err(|e|super::scheduler::store_err("index shared usage sessions",e))?;
                // Additive lookup index only. No persisted row or schema ABI changes.
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS local_ipc_receipt_lookup
                     ON idempotency_keys(generation,request_id) WHERE principal_id GLOB 'local-ipc:?*'", []
                ).map_err(|e|super::scheduler::store_err("index local request history",e))?;
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS billing_pin_instance
                     ON dispatch_billing_pins(json_extract(identity_json,'$.provider'),
                        json_extract(identity_json,'$.issuer'),json_extract(identity_json,'$.instance'))", []
                ).map_err(|e|super::scheduler::store_err("index login generation history",e))?;
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS dispatch_acp_activity
                     ON events(entity_id,generation,revision,seq) WHERE event_type='dispatch.acp_background'", []
                ).map_err(|e|super::scheduler::store_err("index active ACP background evidence",e))?;
                #[cfg(unix)]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS dispatch_resident_decision
                     ON events(entity_id,generation,run_id,seq) WHERE event_type='approval.decided'", []
                ).map_err(|e|super::scheduler::store_err("index local approval decisions",e))?;
                #[cfg(unix)]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS approval_sqlite_history ON events(entity_id,generation,run_id,seq)
                     WHERE event_type IN ('approval.opened','domain.sqlite_metadata_read','approval.sqlite_withdrawn')", []
                ).map_err(|e|super::scheduler::store_err("index private SQLite decisions",e))?;
                #[cfg(unix)]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS directory_access_history ON events(entity_id,generation,run_id,seq)
                     WHERE event_type='approval.directory_access'", []
                ).map_err(|e|super::scheduler::store_err("index directory access decisions",e))?;
                #[cfg(target_os = "linux")]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS owner_task_notice_limit ON audit_log(created_at)
                     WHERE policy='notice.task.status.v1' AND decision='attempt'", []
                ).map_err(|e|super::scheduler::store_err("index owner notice attempts",e))?;
                super::handoff_release::outcome::index_receipts(&store.conn)
                    .map_err(|e| super::scheduler::store_err("index receiving attempts", e))?;
                #[cfg(target_os = "linux")]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS owner_task_notice_settlement ON events(entity_id,event_type,generation,seq)
                     WHERE event_type IN ('dispatch.claimed','dispatch.settled')", []
                ).map_err(|e|super::scheduler::store_err("index owner notice settlements",e))?;
                #[cfg(target_os = "linux")]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS owner_task_notice_unresolved ON effects(dispatch_id)
                     WHERE state NOT IN ('confirmed','failed')", []
                ).map_err(|e|super::scheduler::store_err("index unfinished notice effects",e))?;
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS worktree_observation_receipt ON audit_log(operation_id)", []
                ).map_err(|e|super::scheduler::store_err("index checkout observation receipts",e))?;
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS project_billing_origin
                     ON events(entity_id,generation,seq)
                     WHERE event_type IN ('run.created','task.created','task.ready','dispatch.claimed')", []
                ).map_err(|e|super::scheduler::store_err("index original billing assignments",e))?;
                #[cfg(target_os = "linux")]
                delegate_ready_index::install(&store.conn)
                    .map_err(|e|super::scheduler::store_err("index orphan delegated dispatch facts",e))?;
                #[cfg(target_os = "linux")]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS provider_rotation_timeline
                     ON events(entity_id,generation,seq) WHERE event_type IN (
                     'provider.account_selected','provider.rotation_scheduled','provider.rotation_applied',
                     'provider.rotation_cancelled','provider.rotation_blocked')", []
                ).map_err(|e|super::scheduler::store_err("index provider login changes",e))?;
                #[cfg(target_os = "linux")]
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS dispatch_exit_history
                     ON events(entity_id,generation,event_type,seq)
                     WHERE event_type='pty.exit_observed' OR event_type='pty.exit_recovered'",[]
                ).map_err(|e|super::scheduler::store_err("index dispatch history",e))?;
                store.conn.execute(
                    "CREATE INDEX IF NOT EXISTS race_selection_history
                     ON events(generation,entity_id,seq) WHERE event_type='race.winner_selected'", []
                ).map_err(|e|super::scheduler::store_err("index winner selection evidence",e))?;
                // R4-02: Scrub any historical leaked MCP secret receipts & revoke exposed grants.
                store.scrub_sensitive_receipts_and_revoke_leaked_grants(now)?;
                // R4-02 / AC-17: Bind external MCP grants and active runtime authorizations to
                // profile/restore generation so restoring a backup NEVER revives old authorizations.
                store.reconcile_generation_authorizations(now)?;
                store.recover_unsettled_effects(now)?;
                super::worker_sessions::recover(&store.conn, now)?;
                super::history_index::recover(store)?;
                // R5-04: Any SSH execution left `starting` or `running` across restart has unknown
                // remote liveness and MUST become `unverifiable` before serving!
                store.recover_orphaned_ssh_executions_on_startup(now)?;
                // Revoke every surviving authorization. Only a positive exit
                // already observed by the old writer may reclaim a PTY slot.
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
                    #[cfg(target_os = "linux")]
                    super::managed_pty::exit_record::recover(store, &id, now)?;
                    #[cfg(not(target_os = "linux"))]
                    store.abandon_dispatch(&id, now)?;
                }
                // R5-07: Backfill any unattributed usage rows & reconcile settled dispatch budgets on reopen.
                store.reconcile_all_settled_dispatch_budgets(now)?;
                Ok(())
            })
            .map_err(|e| e.message_key)?;
        Ok(store)
    }

    pub fn open_read_only(path: &Path, generation: impl Into<String>) -> Result<Self, String> {
        #[cfg(windows)]
        let private = Some(
            taomni_profile_locks::windows_private_files::PrivateSqlite::open(path, false)
                .map_err(|_| "orch.error.unsafeDatabaseProfile")?,
        );
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("failed to open read-only orchestration store: {e}"))?;
        schema::verify_read_only_schema(&conn)?;
        #[cfg(windows)]
        if let Some(guard) = &private {
            guard
                .verify()
                .map_err(|_| "orch.error.unsafeDatabaseProfile")?;
        }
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
            #[cfg(windows)]
            private,
            generation: generation.into(),
            max_concurrent_slots: slots as usize,
            live_authorization_clock: false,
            #[cfg(target_os = "linux")]
            gemini_contexts: Default::default(),
        })
    }

    pub fn open_in_memory(generation: impl Into<String>) -> Result<Self, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("failed to open in-memory orchestration store: {e}"))?;
        schema::initialize_connection(&conn)?;
        super::handoff_release::outcome::index_receipts(&conn).map_err(|e| e.to_string())?;
        Ok(Self {
            conn,
            #[cfg(windows)]
            private: None,
            generation: generation.into(),
            max_concurrent_slots: 3,
            live_authorization_clock: false,
            #[cfg(target_os = "linux")]
            gemini_contexts: Default::default(),
        })
    }

    #[cfg(windows)]
    pub(super) fn verify_database(&self) -> Result<(), super::contract::OrchestrationError> {
        if let Some(guard) = &self.private {
            guard.verify().map_err(|_| {
                super::contract::OrchestrationError::new(
                    super::contract::ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.unsafeDatabaseProfile",
                )
            })?;
        }
        Ok(())
    }

    /// Wire commands use fresh wall time within the writer; deterministic
    /// store-level tests and historical reconciliation retain their input clock.
    pub(crate) fn live_authorization<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let previous = self.live_authorization_clock;
        self.live_authorization_clock = true;
        let value = f(self);
        self.live_authorization_clock = previous;
        value
    }

    pub(super) fn authorization_now(&self, supplied: i64) -> i64 {
        if self.live_authorization_clock {
            supplied.max(now_ms())
        } else {
            supplied
        }
    }

    pub(super) fn uses_live_authorization_clock(&self) -> bool {
        self.live_authorization_clock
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
        // Share one monotone revision across guarded and legacy callers.
        // Never overflow into a floating-point SQLite value or reuse a revision.
        let changed = self.conn.execute(
            "INSERT INTO settings(key, value_json, updated_at) VALUES('max_concurrent_slots', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json,
               updated_at = MAX(excluded.updated_at, settings.updated_at + 1)
             WHERE typeof(settings.updated_at)='integer'
               AND settings.updated_at BETWEEN 0 AND 9223372036854775806",
            params![json!(clamped).to_string(), now_ms()],
        )?;
        if changed != 1 {
            return Err(rusqlite::Error::StatementChangedRows(changed));
        }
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

    /// R4-02: Scrub any historical `idempotency_keys.receipt_json` containing plaintext MCP tokens
    /// and revoke every affected grant immediately.
    pub(crate) fn scrub_sensitive_receipts_and_revoke_leaked_grants(
        &mut self,
        now: i64,
    ) -> Result<(), super::contract::OrchestrationError> {
        let leaked_rows: Vec<(String, String, String, String, Option<String>, String)> = self
            .conn
            .prepare(
                "SELECT generation, principal_id, command, request_id, entity_ref, receipt_json
                 FROM idempotency_keys
                 WHERE receipt_json IS NOT NULL
                   AND (json_type(receipt_json, '$.token') IS NOT NULL
                     OR json_type(receipt_json, '$.tokenOnce') IN ('text','object','array'))",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| super::scheduler::store_err("scan sensitive receipts", e))?;
        for (gen_id, principal_id, command, request_id, entity_ref, raw_receipt) in leaked_rows {
            let mut val: Value = serde_json::from_str(&raw_receipt).unwrap_or_else(|_| json!({}));
            let grant_id = entity_ref.clone().or_else(|| {
                val.get("grantId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            });
            if let Some(obj) = val.as_object_mut() {
                obj.remove("token");
                obj.remove("tokenOnce");
                obj.insert("tokenRedacted".into(), json!(true));
            }
            self.conn
                .execute(
                    "UPDATE idempotency_keys SET receipt_json = ?5
                     WHERE generation = ?1 AND principal_id = ?2 AND command = ?3 AND request_id = ?4",
                    params![gen_id, principal_id, command, request_id, val.to_string()],
                )
                .map_err(|e| super::scheduler::store_err("scrub sensitive receipt", e))?;
            if let Some(gid) = grant_id {
                self.conn
                    .execute(
                        "UPDATE p3_external_mcp_grants
                         SET revoked_at_ms = COALESCE(revoked_at_ms, ?2)
                         WHERE grant_id = ?1",
                        params![gid, now],
                    )
                    .map_err(|e| super::scheduler::store_err("revoke leaked mcp grant", e))?;
            }
        }
        super::domain_replay::redact_legacy(self)
            .map_err(|e| super::scheduler::store_err("redact historical domain receipts", e))?;
        Ok(())
    }

    /// R4-02 / AC-17: Invalidate any External MCP grants bound to a prior profile/restore generation
    /// and expire active runtime authorizations whenever the profile generation advances.
    pub(crate) fn reconcile_generation_authorizations(
        &mut self,
        now: i64,
    ) -> Result<(), super::contract::OrchestrationError> {
        let prev_gen: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'active_generation'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| super::scheduler::store_err("read active_generation", e))?
            .and_then(|raw| serde_json::from_str::<String>(&raw).ok());

        // Revoke any MCP grant whose creation generation does not match current generation.
        self.conn
            .execute(
                "UPDATE p3_external_mcp_grants
                 SET revoked_at_ms = COALESCE(revoked_at_ms, ?2)
                 WHERE revoked_at_ms IS NULL
                   AND (created_generation = '' OR created_generation != ?1)",
                params![self.generation, now],
            )
            .map_err(|e| {
                super::scheduler::store_err("revoke mismatched generation mcp grants", e)
            })?;

        if prev_gen.as_deref() != Some(self.generation.as_str()) {
            // A missing/unreadable legacy generation is not a proof that any
            // active authorization belongs to this profile. Fresh stores have
            // no such rows, while old or restored ones require reauthorization.
            self.conn
                .execute(
                    "UPDATE grants SET revoked_at=COALESCE(revoked_at,?1) WHERE revoked_at IS NULL",
                    params![now],
                )
                .map_err(|e| {
                    super::scheduler::store_err("revoke grants on generation change", e)
                })?;
            self.conn.execute_batch(
                "UPDATE approvals SET state='expired',version=version+1,canonical_args_json=NULL
                   WHERE consumed_at IS NULL AND state IN ('open','allowed');
                 UPDATE mobile_handovers SET state='revoked' WHERE state='pending';
                 DELETE FROM settings WHERE key GLOB 'document.undo.v1.*' OR key GLOB 'billing.inbox.v1.*'
                   OR key GLOB 'pty.exit.v1.*' OR key GLOB 'pty.interrupted.v1.*';
                 DELETE FROM pr_delivery WHERE phase='preview';"
            ).map_err(|e|super::scheduler::store_err("invalidate transient authorization on generation change",e))?;
            backup::suspend_automation(&self.conn)
                .map_err(|e| super::scheduler::store_err("suspend old automation", e))?;
            let frozen = self
                .conn
                .prepare("SELECT id FROM runs WHERE state='active'")
                .and_then(|mut stmt| {
                    stmt.query_map([], |r| r.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .map_err(|e| super::scheduler::store_err("list restored runs", e))?;
            self.conn
                .execute("UPDATE runs SET state='frozen' WHERE state='active'", [])
                .map_err(|e| super::scheduler::store_err("freeze restored runs", e))?;
            for run in frozen {
                self.append_event(
                    Some(&run),
                    &run,
                    1,
                    "run.frozen",
                    &json!({"runId":run,"reason":"generation_changed"}),
                    now,
                )
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            }
        }
        self.conn
            .execute(
                "INSERT INTO settings(key, value_json, updated_at) VALUES ('active_generation', ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![json!(self.generation).to_string(), now],
            )
            .map_err(|e| super::scheduler::store_err("persist active_generation", e))?;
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
