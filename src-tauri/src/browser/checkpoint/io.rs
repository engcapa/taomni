//! SQLite persistence for session checkpoints and the pending restore set.
//!
//! All sensitive payloads are sealed with the profile key (`CTX_*` contexts);
//! only schema/generation/timestamps remain in clear. This module holds the
//! `HistoryStore` methods; pure payload conversion lives in the parent module.
//! Mutations that touch both the working row and the pending row run through
//! the transaction helpers in `txn.rs`.

use super::super::history::HistoryStore;
use super::super::model::{BrowserError, CHECKPOINT_SCHEMA};
use super::super::store::now_ms;
use super::txn::{
    self, DecodedPending, DecodedWorking, PendingHeader, WorkingHeader, decode_pending,
    decode_working, read_pending_header, read_working_header,
};
use super::*;
use rusqlite::{OptionalExtension, params};

impl HistoryStore {
    /// Build and persist the working-set checkpoint. Only complete generations
    /// are written; storage errors leave the previous generation intact.
    pub fn save_working(
        &mut self,
        checkpoint: &WorkingCheckpoint,
    ) -> Result<SaveWorkingOutcome, BrowserError> {
        let existing = read_working_header(&self.conn)?;
        if existing
            .as_ref()
            .is_some_and(|header| header.schema > CHECKPOINT_SCHEMA as i64)
        {
            return Ok(SaveWorkingOutcome::PreservedNewerSchema);
        }
        let (payload, extras) = build_working_payload(checkpoint);
        let payload_json =
            serde_json::to_string(&payload).map_err(|_| storage("checkpoint-encode"))?;
        let extras_json =
            serde_json::to_string(&extras).map_err(|_| storage("checkpoint-encode"))?;
        let cipher = match self.ensure_cipher(true) {
            Ok(cipher) => cipher.clone(),
            Err(error) => {
                if checkpoint.clean_exit && key_problem(&error) {
                    let reason = error
                        .detail_id
                        .clone()
                        .unwrap_or_else(|| "key-unavailable".into());
                    // Keep an earlier valid (non-clean) generation if present;
                    // otherwise record a degraded marker for the next launch.
                    if existing.is_none() {
                        txn::write_degraded_marker_if_absent(self, checkpoint.generation, &reason)?;
                    }
                    return Ok(SaveWorkingOutcome::Degraded { reason });
                }
                return Err(error);
            }
        };
        let payload_enc = cipher.seal_text(CTX_WORKING, &payload_json)?;
        let extras_enc = cipher.seal_text(CTX_EXTRAS, &extras_json)?;
        txn::save_working_tx(self, checkpoint, &cipher, &payload_enc, &extras_enc)
    }

    /// Read the previous working generation and any separately stored pending
    /// restore records, merge them by page ID (and canonical target), and
    /// atomically replace the pending row while deleting the consumed working
    /// row in one SQLite transaction.
    pub fn load_startup(&mut self, now_ms: u64) -> Result<StartupRestore, BrowserError> {
        let mut notices = Vec::new();
        let mut key_blocked = false;

        // 1. Previously deferred restore set, if any.
        let (pending_lookup, pending_snapshot) = self.load_pending_with_snapshot()?;
        let mut pending_newer_schema = false;
        let mut pending = match pending_lookup {
            PendingLookup::Ok(Some(data)) => Some(data),
            PendingLookup::Ok(None) => None,
            PendingLookup::KeyUnavailable => {
                key_blocked = true;
                notices.push(notice("STORAGE_FAILED", "key-unavailable", Some("retry")));
                None
            }
            PendingLookup::NewerSchema => {
                pending_newer_schema = true;
                notices.push(notice("STORAGE_FAILED", "checkpoint-schema", Some("retry")));
                None
            }
        };
        let pending_had_notice = self.take_flag("pending_notice");
        if let Some(detail) = pending_had_notice {
            notices.push(notice("STORAGE_FAILED", &detail, None));
        }

        // 2. Working generation from the previous run.
        let working_header = read_working_header(&self.conn)?;
        let mut consumed_generation = 0u64;
        let mut delete_working: Option<WorkingHeader> = None;
        let mut write_pending: Option<PendingData> = None;
        let mut clear_pending_row = false;

        if let Some(header) = working_header {
            consumed_generation = header.generation.max(0) as u64;
            if header.schema > CHECKPOINT_SCHEMA as i64 {
                // Newer version data is preserved untouched and not interpreted.
                notices.push(notice("STORAGE_FAILED", "checkpoint-schema", None));
            } else if let Some(reason) = header.degraded.clone() {
                notices.push(notice("STORAGE_FAILED", &reason, Some("retry")));
                delete_working = Some(header);
            } else if pending_newer_schema {
                // Never overwrite a newer-version pending row: keep both rows.
            } else if key_blocked {
                // Keep the encrypted row for a later run once the key is fixed.
            } else {
                match self.open_working(&header, consumed_generation) {
                    Ok(Some(fresh)) => {
                        delete_working = Some(header);
                        let merged = match pending.take() {
                            Some(existing) if !fresh.entries.is_empty() => {
                                Some(merge_pending(Some(existing), fresh))
                            }
                            Some(existing) => Some(existing),
                            None if !fresh.entries.is_empty() => Some(fresh),
                            None => None,
                        };
                        pending = merged.filter(|data| data.restorable_count() > 0);
                        if let Some(data) = pending.clone() {
                            write_pending = Some(data);
                        }
                    }
                    Ok(None) => {
                        // Corrupt record was isolated; readable pending set survives.
                        notices.push(notice("STORAGE_FAILED", "checkpoint-corrupt", None));
                        delete_working = Some(header);
                    }
                    Err(error) if key_problem(&error) => {
                        // Key unavailable while opening the working row: keep the
                        // encrypted row and the readable pending set untouched.
                        notices.push(notice(
                            "STORAGE_FAILED",
                            error.detail_id.as_deref().unwrap_or("key-unavailable"),
                            Some("retry"),
                        ));
                    }
                    Err(_) => {
                        notices.push(notice("STORAGE_FAILED", "checkpoint-corrupt", None));
                    }
                }
            }
        }

        // Drop pending sets that contain no restorable entry; nothing to prompt.
        // Rows belonging to a newer schema or an unavailable key stay untouched.
        if !pending_newer_schema && !key_blocked {
            let should_drop = pending
                .as_ref()
                .is_none_or(|data| data.restorable_count() == 0);
            if should_drop {
                pending = None;
                if pending_snapshot.is_some() {
                    clear_pending_row = true;
                }
            }
        }

        txn::apply_startup_migration(
            self,
            pending_snapshot.as_ref(),
            delete_working.as_ref(),
            write_pending.as_ref(),
            clear_pending_row,
            now_ms,
        )?;

        let working_generation = consumed_generation
            .max(pending.as_ref().map(|data| data.generation).unwrap_or(0))
            .saturating_add(1);
        Ok(StartupRestore {
            pending,
            working_generation,
            notices,
        })
    }

    /// Open the encrypted working record. Returns `Ok(None)` after isolating a
    /// corrupt record; `Err` with a key error leaves the row in place.
    fn open_working(
        &mut self,
        header: &WorkingHeader,
        expected_generation: u64,
    ) -> Result<Option<PendingData>, BrowserError> {
        if header.payload_enc.is_empty() && header.extras_enc.is_empty() {
            return Ok(Some(PendingData::new(0, Vec::new(), None)));
        }
        let cipher = self.ensure_cipher(false)?.clone();
        match decode_working(
            &cipher,
            &header.payload_enc,
            &header.extras_enc,
            expected_generation,
        ) {
            DecodedWorking::Data(data) => Ok(Some(data)),
            DecodedWorking::Corrupt(reason) => {
                txn::isolate_corrupt_on(&self.conn, "checkpoint", &header.payload_enc, reason)?;
                Ok(None)
            }
        }
    }

    fn take_flag(&self, key: &str) -> Option<String> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM browser_meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if value.is_some() {
            let _ = self
                .conn
                .execute("DELETE FROM browser_meta WHERE key = ?1", params![key]);
        }
        value
    }

    // ── Pending restore row ────────────────────────────────────────────────

    pub fn save_pending(&mut self, pending: &PendingData) -> Result<(), BrowserError> {
        let json = serde_json::to_string(pending).map_err(|_| storage("checkpoint-encode"))?;
        let cipher = self.ensure_cipher(true)?.clone();
        let payload_enc = cipher.seal_text(CTX_PENDING, &json)?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|_| storage("checkpoint-write"))?;
        if read_pending_header(&tx)?.is_some_and(|header| header.schema > CHECKPOINT_SCHEMA as i64)
        {
            return Err(storage("checkpoint-schema"));
        }
        txn::write_pending_row(&tx, pending.generation, &payload_enc, now_ms())?;
        tx.commit().map_err(|_| storage("checkpoint-write"))?;
        Ok(())
    }

    /// Load the pending restore set. Returns `KeyUnavailable` (without touching
    /// the row) when the local key cannot be used, so a later run can recover
    /// it; corrupt records are isolated and returned as `Ok(None)`; newer
    /// schema rows are left untouched and reported as `NewerSchema`.
    pub fn load_pending(&mut self) -> Result<PendingLookup, BrowserError> {
        let (lookup, _snapshot) = self.load_pending_with_snapshot()?;
        Ok(lookup)
    }

    fn load_pending_with_snapshot(
        &mut self,
    ) -> Result<(PendingLookup, Option<PendingHeader>), BrowserError> {
        let Some(header) = read_pending_header(&self.conn)? else {
            return Ok((PendingLookup::Ok(None), None));
        };
        if header.schema > CHECKPOINT_SCHEMA as i64 {
            return Ok((PendingLookup::NewerSchema, Some(header)));
        }
        let cipher = match self.ensure_cipher(false) {
            Ok(cipher) => cipher.clone(),
            Err(error) if key_problem(&error) => {
                return Ok((PendingLookup::KeyUnavailable, Some(header)));
            }
            Err(error) => return Err(error),
        };
        match decode_pending(&cipher, &header.payload_enc) {
            DecodedPending::Data(data) => Ok((PendingLookup::Ok(Some(data)), Some(header))),
            DecodedPending::Corrupt(reason) => {
                self.record_pending_corrupt(&header.payload_enc, reason)?;
                Ok((PendingLookup::Ok(None), None))
            }
        }
    }

    pub fn clear_pending(&mut self) -> Result<(), BrowserError> {
        self.conn
            .execute(
                "DELETE FROM pending_restore WHERE id = 1 AND schema <= ?1",
                params![CHECKPOINT_SCHEMA as i64],
            )
            .map_err(|_| storage("checkpoint-clear"))?;
        Ok(())
    }

    /// Remove the working session checkpoint (profile generation rotation or
    /// backup restore). Newer-schema rows are preserved untouched.
    pub fn clear_working(&mut self) -> Result<(), BrowserError> {
        self.conn
            .execute(
                "DELETE FROM checkpoints WHERE id = 1 AND schema <= ?1",
                params![CHECKPOINT_SCHEMA as i64],
            )
            .map_err(|_| storage("checkpoint-clear"))?;
        Ok(())
    }

    /// "Clear site data" is retryable across restarts: the marker is written
    /// before the OS store is removed and only cleared after success.
    pub fn set_site_clear_pending(&mut self) -> Result<(), BrowserError> {
        self.set_flag("site_clear_pending", "1")
    }

    pub fn clear_site_clear_pending(&mut self) -> Result<(), BrowserError> {
        self.conn
            .execute(
                "DELETE FROM browser_meta WHERE key = 'site_clear_pending'",
                [],
            )
            .map_err(|_| storage("checkpoint-clear"))?;
        Ok(())
    }

    pub fn site_clear_pending(&self) -> bool {
        self.take_flag_peek("site_clear_pending").is_some()
    }

    fn take_flag_peek(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM browser_meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn set_flag(&self, key: &str, value: &str) -> Result<(), BrowserError> {
        self.conn
            .execute(
                "INSERT INTO browser_meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(|_| storage("checkpoint-write"))?;
        Ok(())
    }
}

/// Small wrapper so `load_startup` can distinguish a missing/newer key from a
/// genuinely absent pending set.
pub enum PendingLookup {
    Ok(Option<PendingData>),
    KeyUnavailable,
    NewerSchema,
}

impl PendingLookup {
    /// True only when no pending set exists; an unavailable key or newer schema
    /// row is not "none".
    pub fn is_none(&self) -> bool {
        matches!(self, Self::Ok(None))
    }

    /// Test convenience: unwrap the decrypted option, panicking on key loss or
    /// a newer-schema row.
    #[cfg(test)]
    pub fn unwrap(self) -> Option<PendingData> {
        match self {
            Self::Ok(value) => value,
            Self::KeyUnavailable => panic!("pending key unavailable"),
            Self::NewerSchema => panic!("pending schema newer than supported"),
        }
    }
}
