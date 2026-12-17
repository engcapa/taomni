//! Transactional checkpoint/pending storage operations.
//!
//! Startup migration, explicit restore, discard and complete working saves all
//! modify the working row and the pending restore row together. Every mutation
//! runs in one `IMMEDIATE` SQLite transaction, validates the row snapshots it
//! read, and only commits when all writes/deletes succeeded. Callers update
//! in-memory session state and native views only after the commit.

use super::super::crypto::LocalCipher;
use super::super::history::HistoryStore;
use super::super::model::BrowserError;
use super::super::store::now_ms;
use super::*;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// Snapshot of the single working checkpoint row.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct WorkingHeader {
    pub schema: i64,
    pub generation: i64,
    pub clean_exit: bool,
    pub payload_enc: String,
    pub extras_enc: String,
    pub degraded: Option<String>,
}

/// Snapshot of the single pending restore row.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PendingHeader {
    pub schema: i64,
    pub generation: u64,
    pub payload_enc: String,
}

/// Result of atomically persisting a confirmed restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RestoreCommitOutcome {
    /// Working checkpoint written and the matching pending generation deleted
    /// in one transaction.
    Committed,
    /// The pending row is absent, belongs to another generation, or uses a
    /// newer schema; nothing was changed.
    StalePending,
    /// The working row cannot be safely replaced (a newer-schema or unconsumed
    /// working row exists, or the local key is unavailable). Both rows and all
    /// ciphertext stay untouched so the caller can keep the restore prompt and
    /// retry once normal state returns.
    Retryable { reason: &'static str },
}

/// Result of atomically discarding one pending generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PendingDeleteOutcome {
    Deleted,
    /// The stored pending row is absent, newer-schema or a different generation.
    Stale,
}

pub(super) enum DecodedWorking {
    Data(PendingData),
    Corrupt(&'static str),
}

pub(super) enum DecodedPending {
    Data(PendingData),
    Corrupt(&'static str),
}

pub(super) fn read_working_header(
    conn: &Connection,
) -> Result<Option<WorkingHeader>, BrowserError> {
    conn.query_row(
        "SELECT schema, generation, clean_exit, payload_enc, extras_enc, degraded
         FROM checkpoints WHERE id = 1",
        [],
        |row| {
            Ok(WorkingHeader {
                schema: row.get(0)?,
                generation: row.get(1)?,
                clean_exit: row.get::<_, i64>(2)? != 0,
                payload_enc: row.get(3)?,
                extras_enc: row.get(4)?,
                degraded: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(|_| storage("checkpoint-read"))
}

pub(super) fn read_pending_header(
    conn: &Connection,
) -> Result<Option<PendingHeader>, BrowserError> {
    conn.query_row(
        "SELECT schema, generation, payload_enc FROM pending_restore WHERE id = 1",
        [],
        |row| {
            Ok(PendingHeader {
                schema: row.get(0)?,
                generation: row.get::<_, i64>(1)?.max(0) as u64,
                payload_enc: row.get(2)?,
            })
        },
    )
    .optional()
    .map_err(|_| storage("checkpoint-read"))
}

pub(super) fn pending_matches(
    conn: &Connection,
    expected: Option<&PendingHeader>,
) -> Result<bool, BrowserError> {
    let actual = read_pending_header(conn)?;
    Ok(match (expected, actual) {
        (None, None) => true,
        (Some(expected), Some(actual)) => {
            expected.schema == actual.schema
                && expected.generation == actual.generation
                && expected.payload_enc == actual.payload_enc
        }
        _ => false,
    })
}

pub(super) fn working_matches(
    conn: &Connection,
    expected: &WorkingHeader,
) -> Result<bool, BrowserError> {
    let Some(actual) = read_working_header(conn)? else {
        return Ok(false);
    };
    Ok(actual == *expected)
}

/// A complete working row that is older than the generation the current
/// session is about to write was never consumed (e.g. startup could not read
/// the key). It must be preserved before a new working row replaces it.
pub(super) fn unconsumed_working(
    header: &WorkingHeader,
    new_generation: u64,
) -> Option<&WorkingHeader> {
    if header.degraded.is_some() || (header.payload_enc.is_empty() && header.extras_enc.is_empty())
    {
        return None;
    }
    let old_generation = header.generation.max(0) as u64;
    (old_generation.saturating_add(1) < new_generation).then_some(header)
}

pub(super) fn decode_pending(cipher: &LocalCipher, payload_enc: &str) -> DecodedPending {
    let json = match cipher.open_text(CTX_PENDING, payload_enc) {
        Ok(json) => json,
        Err(_) => return DecodedPending::Corrupt("decrypt"),
    };
    let parsed: Result<PendingData, _> = serde_json::from_str(&json);
    match parsed {
        Ok(data) if data.schema <= CHECKPOINT_SCHEMA => DecodedPending::Data(data),
        _ => DecodedPending::Corrupt("decode"),
    }
}

pub(super) fn decode_working(
    cipher: &LocalCipher,
    payload_enc: &str,
    extras_enc: &str,
    expected_generation: u64,
) -> DecodedWorking {
    if payload_enc.is_empty() && extras_enc.is_empty() {
        return DecodedWorking::Data(PendingData::new(0, Vec::new(), None));
    }
    let payload_json = match cipher.open_text(CTX_WORKING, payload_enc) {
        Ok(text) => text,
        Err(_) => return DecodedWorking::Corrupt("decrypt"),
    };
    let payload: WebCheckpoint = match serde_json::from_str(&payload_json) {
        Ok(payload) => payload,
        Err(_) => return DecodedWorking::Corrupt("decode"),
    };
    if payload.schema > CHECKPOINT_SCHEMA {
        return DecodedWorking::Corrupt("schema");
    }
    if payload.generation != expected_generation {
        return DecodedWorking::Corrupt("generation");
    }
    let extras = if extras_enc.is_empty() {
        CheckpointExtras::default()
    } else {
        cipher
            .open_text(CTX_EXTRAS, extras_enc)
            .ok()
            .and_then(|text| serde_json::from_str::<CheckpointExtras>(&text).ok())
            .unwrap_or_default()
    };
    DecodedWorking::Data(entries_from_working(&payload, &extras))
}

pub(super) fn isolate_corrupt_on(
    conn: &Connection,
    source: &str,
    raw: &str,
    reason: &str,
) -> Result<(), BrowserError> {
    conn.execute(
        "INSERT INTO corrupted_records (source, raw, reason, isolated_at) VALUES (?1, ?2, ?3, ?4)",
        params![source, raw, reason, now_ms() as i64],
    )
    .map_err(|_| storage("history-write"))?;
    Ok(())
}

pub(super) fn write_pending_row(
    conn: &Connection,
    generation: u64,
    payload_enc: &str,
    updated_at: u64,
) -> Result<(), BrowserError> {
    conn.execute(
        "INSERT INTO pending_restore (id, schema, generation, payload_enc, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET
            schema = excluded.schema,
            generation = excluded.generation,
            payload_enc = excluded.payload_enc,
            updated_at = excluded.updated_at",
        params![
            CHECKPOINT_SCHEMA as i64,
            generation as i64,
            payload_enc,
            updated_at as i64,
        ],
    )
    .map_err(|_| storage("checkpoint-write"))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_working_row(
    conn: &Connection,
    generation: u64,
    clean_exit: bool,
    schema: i64,
    payload_enc: &str,
    extras_enc: &str,
    degraded: Option<&str>,
    updated_at: u64,
) -> Result<(), BrowserError> {
    conn.execute(
        "INSERT INTO checkpoints (id, schema, generation, clean_exit, payload_enc, extras_enc, degraded, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
            schema = excluded.schema,
            generation = excluded.generation,
            clean_exit = excluded.clean_exit,
            payload_enc = excluded.payload_enc,
            extras_enc = excluded.extras_enc,
            degraded = excluded.degraded,
            updated_at = excluded.updated_at",
        params![
            schema,
            generation as i64,
            clean_exit as i64,
            payload_enc,
            extras_enc,
            degraded,
            updated_at as i64,
        ],
    )
    .map_err(|_| storage("checkpoint-write"))?;
    Ok(())
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<(), BrowserError> {
    conn.execute(
        "INSERT INTO browser_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )
    .map_err(|_| storage("checkpoint-write"))?;
    Ok(())
}

impl HistoryStore {
    /// Record an isolated corrupt pending row and drop it in one transaction.
    pub(super) fn record_pending_corrupt(
        &mut self,
        raw: &str,
        reason: &str,
    ) -> Result<(), BrowserError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage("checkpoint-write"))?;
        isolate_corrupt_on(&tx, "pending_restore", raw, reason)?;
        tx.execute(
            "DELETE FROM pending_restore WHERE id = 1 AND schema <= ?1",
            params![CHECKPOINT_SCHEMA as i64],
        )
        .map_err(|_| storage("checkpoint-clear"))?;
        set_meta(&tx, "pending_notice", "checkpoint-corrupt")?;
        tx.commit().map_err(|_| storage("checkpoint-write"))?;
        Ok(())
    }

    /// Read the generation of a readable current-schema pending row.
    pub fn pending_generation(&self) -> Result<Option<u64>, BrowserError> {
        let Some(header) = read_pending_header(&self.conn)? else {
            return Ok(None);
        };
        if header.schema > CHECKPOINT_SCHEMA as i64 {
            return Ok(None);
        }
        Ok(Some(header.generation))
    }

    /// Atomically delete only the pending row matching `generation` and schema.
    pub fn delete_pending_generation(
        &mut self,
        generation: u64,
    ) -> Result<PendingDeleteOutcome, BrowserError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage("checkpoint-clear"))?;
        let Some(pending) = read_pending_header(&tx)? else {
            return Ok(PendingDeleteOutcome::Stale);
        };
        if pending.schema > CHECKPOINT_SCHEMA as i64 || pending.generation != generation {
            return Ok(PendingDeleteOutcome::Stale);
        }
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::DiscardDeletePending, "checkpoint-clear")?;
        let deleted = tx
            .execute(
                "DELETE FROM pending_restore
                 WHERE id = 1 AND schema = ?1 AND generation = ?2 AND payload_enc = ?3",
                params![
                    pending.schema,
                    pending.generation as i64,
                    pending.payload_enc
                ],
            )
            .map_err(|_| storage("checkpoint-clear"))?;
        if deleted != 1 {
            return Ok(PendingDeleteOutcome::Stale);
        }
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::DiscardCommit, "checkpoint-clear")?;
        tx.commit().map_err(|_| storage("checkpoint-clear"))?;
        Ok(PendingDeleteOutcome::Deleted)
    }

    /// Commit a confirmed restore: write the post-restore working checkpoint
    /// and delete the pending row matching `expected_generation` in one
    /// transaction. A newer-schema or unconsumed working row, or an
    /// unavailable local key, blocks the write without touching either row:
    /// the caller receives a retryable outcome and can retry later.
    pub fn commit_restore(
        &mut self,
        checkpoint: &WorkingCheckpoint,
        expected_generation: u64,
    ) -> Result<RestoreCommitOutcome, BrowserError> {
        let existing = read_working_header(&self.conn)?;
        let preserve_newer = existing
            .as_ref()
            .is_some_and(|header| header.schema > CHECKPOINT_SCHEMA as i64);
        let sealed = if preserve_newer {
            None
        } else {
            let (payload, extras) = build_working_payload(checkpoint);
            let payload_json =
                serde_json::to_string(&payload).map_err(|_| storage("checkpoint-encode"))?;
            let extras_json =
                serde_json::to_string(&extras).map_err(|_| storage("checkpoint-encode"))?;
            let cipher = match self.ensure_cipher(true) {
                Ok(cipher) => cipher.clone(),
                Err(error) if key_problem(&error) => {
                    let reason = match error.detail_id.as_deref() {
                        Some("key-permissions") => "key-permissions",
                        _ => "key-unavailable",
                    };
                    return Ok(RestoreCommitOutcome::Retryable { reason });
                }
                Err(error) => return Err(error),
            };
            Some((
                cipher.seal_text(CTX_WORKING, &payload_json)?,
                cipher.seal_text(CTX_EXTRAS, &extras_json)?,
            ))
        };
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage("checkpoint-write"))?;
        let Some(pending) = read_pending_header(&tx)? else {
            return Ok(RestoreCommitOutcome::StalePending);
        };
        if pending.schema > CHECKPOINT_SCHEMA as i64 || pending.generation != expected_generation {
            return Ok(RestoreCommitOutcome::StalePending);
        }
        let current = read_working_header(&tx)?;
        match (existing.as_ref(), current.as_ref()) {
            (None, None) => {}
            (Some(old), Some(new)) if old == new => {}
            _ => return Err(storage("checkpoint-stale")),
        }
        if current
            .as_ref()
            .is_some_and(|header| header.schema > CHECKPOINT_SCHEMA as i64)
        {
            // Never overwrite newer-version data, and never consume the readable
            // pending generation while the working row cannot be replaced.
            return Ok(RestoreCommitOutcome::Retryable {
                reason: "checkpoint-schema",
            });
        }
        if current
            .as_ref()
            .and_then(|header| unconsumed_working(header, checkpoint.generation))
            .is_some()
        {
            // An older complete working generation was never consumed; keep
            // both records so neither the pending set nor that generation is
            // lost, and let the caller retry once the working row is normal.
            return Ok(RestoreCommitOutcome::Retryable {
                reason: "checkpoint-unconsumed",
            });
        }
        let (payload_enc, extras_enc) = sealed.as_ref().expect("sealed working payload");
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::RestoreWriteWorking, "checkpoint-write")?;
        write_working_row(
            &tx,
            checkpoint.generation,
            checkpoint.clean_exit,
            CHECKPOINT_SCHEMA as i64,
            payload_enc,
            extras_enc,
            None,
            now_ms(),
        )?;
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::RestoreDeletePending, "checkpoint-clear")?;
        let deleted = tx
            .execute(
                "DELETE FROM pending_restore
                 WHERE id = 1 AND schema = ?1 AND generation = ?2 AND payload_enc = ?3",
                params![
                    pending.schema,
                    pending.generation as i64,
                    pending.payload_enc
                ],
            )
            .map_err(|_| storage("checkpoint-clear"))?;
        if deleted != 1 {
            return Err(storage("pending-stale"));
        }
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::RestoreCommit, "checkpoint-write")?;
        tx.commit().map_err(|_| storage("checkpoint-write"))?;
        Ok(RestoreCommitOutcome::Committed)
    }
}

/// Write a degraded clean-exit marker only when no working row exists.
pub(super) fn write_degraded_marker_if_absent(
    store: &mut HistoryStore,
    generation: u64,
    reason: &str,
) -> Result<(), BrowserError> {
    let tx = store
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| storage("checkpoint-write"))?;
    if read_working_header(&tx)?.is_none() {
        write_working_row(
            &tx,
            generation,
            true,
            CHECKPOINT_SCHEMA as i64,
            "",
            "",
            Some(reason),
            now_ms(),
        )?;
    }
    tx.commit().map_err(|_| storage("checkpoint-write"))?;
    Ok(())
}

/// Apply the startup load migration in one transaction: optionally write the
/// merged pending set and/or delete the consumed working row. Row snapshots
/// taken before decryption are re-validated inside the transaction so a
/// concurrent writer can never be silently overwritten.
pub(super) fn apply_startup_migration(
    store: &mut HistoryStore,
    pending_before: Option<&PendingHeader>,
    working_to_delete: Option<&WorkingHeader>,
    pending_write: Option<&PendingData>,
    clear_pending: bool,
    now: u64,
) -> Result<(), BrowserError> {
    if pending_write.is_none() && !clear_pending && working_to_delete.is_none() {
        return Ok(());
    }
    let sealed_pending = match pending_write {
        Some(data) => {
            let cipher = store.ensure_cipher(true)?.clone();
            let json = serde_json::to_string(data).map_err(|_| storage("checkpoint-encode"))?;
            Some((data.generation, cipher.seal_text(CTX_PENDING, &json)?))
        }
        None => None,
    };
    let tx = store
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| storage("checkpoint-write"))?;
    if (sealed_pending.is_some() || clear_pending) && !pending_matches(&tx, pending_before)? {
        return Err(storage("pending-stale"));
    }
    if let Some((generation, payload_enc)) = sealed_pending.as_ref() {
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::StartupWritePending, "checkpoint-write")?;
        write_pending_row(&tx, *generation, payload_enc, now)?;
    }
    if clear_pending {
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::StartupDeletePending, "checkpoint-clear")?;
        let deleted = tx
            .execute("DELETE FROM pending_restore WHERE id = 1", [])
            .map_err(|_| storage("checkpoint-clear"))?;
        if deleted != 1 {
            return Err(storage("pending-stale"));
        }
    }
    if let Some(expected) = working_to_delete {
        if !working_matches(&tx, expected)? {
            return Err(storage("checkpoint-generation"));
        }
        #[cfg(test)]
        faults::maybe_fail(faults::FaultPoint::StartupDeleteWorking, "checkpoint-write")?;
        let deleted = tx
            .execute(
                "DELETE FROM checkpoints WHERE id = 1 AND schema = ?1 AND generation = ?2",
                params![expected.schema, expected.generation],
            )
            .map_err(|_| storage("checkpoint-write"))?;
        if deleted != 1 {
            return Err(storage("checkpoint-generation"));
        }
    }
    #[cfg(test)]
    faults::maybe_fail(faults::FaultPoint::StartupCommit, "checkpoint-write")?;
    tx.commit().map_err(|_| storage("checkpoint-write"))?;
    Ok(())
}

/// Preserve a complete unconsumed working row as pending before the session
/// writes its own newer working row. A corrupt old row is isolated first; if a
/// newer-schema pending row exists we refuse to overwrite either record.
fn migrate_unconsumed_working(
    tx: &Connection,
    cipher: &LocalCipher,
    old_header: &WorkingHeader,
    now: u64,
) -> Result<(), BrowserError> {
    let pending_header = read_pending_header(tx)?;
    if pending_header
        .as_ref()
        .is_some_and(|header| header.schema > CHECKPOINT_SCHEMA as i64)
    {
        return Err(storage("checkpoint-unconsumed"));
    }
    let existing_pending = match pending_header.as_ref() {
        Some(header) => match decode_pending(cipher, &header.payload_enc) {
            DecodedPending::Data(data) => Some(data),
            DecodedPending::Corrupt(reason) => {
                isolate_corrupt_on(tx, "pending_restore", &header.payload_enc, reason)?;
                None
            }
        },
        None => None,
    };
    let old_generation = old_header.generation.max(0) as u64;
    let old_data = match decode_working(
        cipher,
        &old_header.payload_enc,
        &old_header.extras_enc,
        old_generation,
    ) {
        DecodedWorking::Data(data) => data,
        DecodedWorking::Corrupt(reason) => {
            isolate_corrupt_on(tx, "checkpoint", &old_header.payload_enc, reason)?;
            return Ok(());
        }
    };
    if old_data.entries.is_empty() {
        return Ok(());
    }
    let merged = match existing_pending {
        Some(existing) => merge_pending(Some(existing), old_data),
        None => old_data,
    };
    if merged.restorable_count() == 0 {
        return Ok(());
    }
    let json = serde_json::to_string(&merged).map_err(|_| storage("checkpoint-encode"))?;
    let payload_enc = cipher.seal_text(CTX_PENDING, &json)?;
    #[cfg(test)]
    faults::maybe_fail(faults::FaultPoint::SaveWritePending, "checkpoint-write")?;
    write_pending_row(tx, merged.generation, &payload_enc, now)?;
    Ok(())
}

/// Transactional working save. When an older complete row was never consumed
/// (startup key-blocked), it is folded into the pending set in the same
/// transaction so a later empty/partial working set cannot erase it.
pub(super) fn save_working_tx(
    store: &mut HistoryStore,
    checkpoint: &WorkingCheckpoint,
    cipher: &LocalCipher,
    payload_enc: &str,
    extras_enc: &str,
) -> Result<SaveWorkingOutcome, BrowserError> {
    let tx = store
        .conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| storage("checkpoint-write"))?;
    let current = read_working_header(&tx)?;
    if current
        .as_ref()
        .is_some_and(|header| header.schema > CHECKPOINT_SCHEMA as i64)
    {
        return Ok(SaveWorkingOutcome::PreservedNewerSchema);
    }
    if let Some(old) = current
        .as_ref()
        .and_then(|header| unconsumed_working(header, checkpoint.generation))
    {
        migrate_unconsumed_working(&tx, cipher, old, now_ms())?;
    }
    #[cfg(test)]
    faults::maybe_fail(faults::FaultPoint::SaveWriteWorking, "checkpoint-write")?;
    write_working_row(
        &tx,
        checkpoint.generation,
        checkpoint.clean_exit,
        CHECKPOINT_SCHEMA as i64,
        payload_enc,
        extras_enc,
        None,
        now_ms(),
    )?;
    #[cfg(test)]
    faults::maybe_fail(faults::FaultPoint::SaveCommit, "checkpoint-write")?;
    tx.commit().map_err(|_| storage("checkpoint-write"))?;
    Ok(SaveWorkingOutcome::Saved)
}
