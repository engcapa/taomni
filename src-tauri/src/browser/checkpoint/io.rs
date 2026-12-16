//! SQLite persistence for session checkpoints and the pending restore set.
//!
//! All sensitive payloads are sealed with the profile key (`CTX_*` contexts);
//! only schema/generation/timestamps remain in clear. This module holds the
//! `HistoryStore` methods; pure payload conversion lives in the parent module.

use super::super::history::HistoryStore;
use super::super::model::{
    BrowserError, NoticeDelta, RestoreEntry, RestoreStatus, TabKind, CHECKPOINT_SCHEMA,
};
use super::super::store::now_ms;
use super::*;
use rusqlite::{OptionalExtension, params};

impl HistoryStore {
    /// Build and persist the working-set checkpoint. Only complete generations
    /// are written; storage errors leave the previous generation intact.
    pub fn save_working(
        &mut self,
        checkpoint: &WorkingCheckpoint,
    ) -> Result<SaveWorkingOutcome, BrowserError> {
        let existing = self.load_working_header()?;
        if let Some((schema, payload_enc)) = existing.as_ref() {
            if *schema as u32 > CHECKPOINT_SCHEMA {
                return Ok(SaveWorkingOutcome::PreservedNewerSchema);
            }
            let _ = payload_enc;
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
                        self.write_working_row(
                            &payload,
                            "",
                            "",
                            Some(&reason),
                            checkpoint.generation,
                            true,
                            now_ms(),
                        )?;
                    }
                    return Ok(SaveWorkingOutcome::Degraded { reason });
                }
                return Err(error);
            }
        };
        let payload_enc = cipher.seal_text(CTX_WORKING, &payload_json)?;
        let extras_enc = cipher.seal_text(CTX_EXTRAS, &extras_json)?;
        self.write_working_row(
            &payload,
            &payload_enc,
            &extras_enc,
            None,
            checkpoint.generation,
            checkpoint.clean_exit,
            now_ms(),
        )?;
        Ok(SaveWorkingOutcome::Saved)
    }

    fn load_working_header(&self) -> Result<Option<(i64, String)>, BrowserError> {
        self.conn
            .query_row(
                "SELECT schema, payload_enc FROM checkpoints WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|_| storage("checkpoint-read"))
    }

    #[allow(clippy::too_many_arguments)]
    fn write_working_row(
        &self,
        _payload: &WebCheckpoint,
        payload_enc: &str,
        extras_enc: &str,
        degraded: Option<&str>,
        generation: u64,
        clean_exit: bool,
        updated_at: u64,
    ) -> Result<(), BrowserError> {
        self.conn
            .execute(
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
                    CHECKPOINT_SCHEMA as i64,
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

    /// Read the previous working generation and any separately stored pending
    /// restore records, merge them by page ID (and canonical target), and leave
    /// at most one pending generation in the database.
    pub fn load_startup(&mut self, now_ms: u64) -> Result<StartupRestore, BrowserError> {
        let _ = now_ms;
        let mut notices = Vec::new();
        let mut key_blocked = false;

        // 1. Previously deferred restore set, if any.
        let mut pending = match self.load_pending()? {
            OkSome(data) => data,
            KeyUnavailable => {
                key_blocked = true;
                notices.push(notice("STORAGE_FAILED", "key-unavailable", Some("retry")));
                None
            }
        };
        let pending_had_notice = self.take_flag("pending_notice");
        if let Some(detail) = pending_had_notice {
            notices.push(notice("STORAGE_FAILED", &detail, None));
        }

        // 2. Working generation from the previous run.
        let row: Option<(i64, i64, i64, String, String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT schema, generation, clean_exit, payload_enc, extras_enc, degraded
                 FROM checkpoints WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|_| storage("checkpoint-read"))?;
        let mut consumed_generation = 0u64;
        if let Some((schema, generation, _clean_exit, payload_enc, extras_enc, degraded)) = row {
            consumed_generation = generation.max(0) as u64;
            if schema as u32 > CHECKPOINT_SCHEMA {
                // Newer version data is preserved untouched and not interpreted.
                notices.push(notice("STORAGE_FAILED", "checkpoint-schema", None));
            } else if let Some(reason) = degraded {
                let _ = self.delete_working_row();
                notices.push(notice("STORAGE_FAILED", &reason, Some("retry")));
            } else if key_blocked {
                // Keep the encrypted row for a later run once the key is fixed.
                notices.push(notice("STORAGE_FAILED", "key-unavailable", Some("retry")));
            } else {
                let opened = self.open_working(&payload_enc, &extras_enc);
                match opened {
                    Ok(Some(fresh)) => {
                        let _ = self.delete_working_row();
                        let merged = match pending.take() {
                            Some(existing) if !fresh.entries.is_empty() => {
                                Some(merge_pending(Some(existing), fresh))
                            }
                            Some(existing) => Some(existing),
                            None if !fresh.entries.is_empty() => Some(fresh),
                            None => None,
                        };
                        pending = merged.filter(|data| data.restorable_count() > 0);
                        if let Some(data) = pending.as_ref() {
                            if let Err(error) = self.save_pending(data) {
                                notices.push(notice(
                                    "STORAGE_FAILED",
                                    error.detail_id.as_deref().unwrap_or("checkpoint-write"),
                                    Some("retry"),
                                ));
                            }
                        } else if self.has_pending_row() {
                            let _ = self.clear_pending();
                        }
                    }
                    Ok(None) => {
                        // Corrupt record was isolated; readable pending set survives.
                        notices.push(notice("STORAGE_FAILED", "checkpoint-corrupt", None));
                    }
                    Err(error) => {
                        if key_problem(&error) {
                            notices.push(notice(
                                "STORAGE_FAILED",
                                error.detail_id.as_deref().unwrap_or("key-unavailable"),
                                Some("retry"),
                            ));
                        } else {
                            notices.push(notice("STORAGE_FAILED", "checkpoint-corrupt", None));
                        }
                    }
                }
            }
        }

        // Drop pending sets that contain no restorable entry; nothing to prompt.
        if pending.as_ref().is_some_and(|data| data.restorable_count() == 0) {
            pending = None;
            let _ = self.clear_pending();
        }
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
        payload_enc: &str,
        extras_enc: &str,
    ) -> Result<Option<PendingData>, BrowserError> {
        if payload_enc.is_empty() && extras_enc.is_empty() {
            return Ok(Some(PendingData::new(0, Vec::new(), None)));
        }
        let cipher = self.ensure_cipher(false)?.clone();
        let payload_json = match cipher.open_text(CTX_WORKING, payload_enc) {
            Ok(text) => text,
            Err(error) if key_problem(&error) => return Err(error),
            Err(_) => {
                self.isolate_corrupt("checkpoint", payload_enc, "decrypt");
                return Ok(None);
            }
        };
        let payload: WebCheckpoint = match serde_json::from_str(&payload_json) {
            Ok(payload) => payload,
            Err(_) => {
                self.isolate_corrupt("checkpoint", payload_enc, "decode");
                return Ok(None);
            }
        };
        if payload.schema > CHECKPOINT_SCHEMA {
            self.isolate_corrupt("checkpoint", payload_enc, "schema");
            return Ok(None);
        }
        let extras = if extras_enc.is_empty() {
            CheckpointExtras::default()
        } else {
            match cipher.open_text(CTX_EXTRAS, extras_enc) {
                Ok(text) => serde_json::from_str::<CheckpointExtras>(&text).unwrap_or_default(),
                Err(error) if key_problem(&error) => return Err(error),
                Err(_) => CheckpointExtras::default(),
            }
        };
        Ok(Some(entries_from_working(&payload, &extras)))
    }

    fn delete_working_row(&self) -> Result<(), BrowserError> {
        self.conn
            .execute("DELETE FROM checkpoints WHERE id = 1", [])
            .map_err(|_| storage("checkpoint-write"))?;
        Ok(())
    }

    fn has_pending_row(&self) -> bool {
        self.conn
            .query_row("SELECT 1 FROM pending_restore WHERE id = 1", [], |_| Ok(()))
            .optional()
            .ok()
            .flatten()
            .is_some()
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
        self.conn
            .execute(
                "INSERT INTO pending_restore (id, schema, generation, payload_enc, updated_at)
                 VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                    schema = excluded.schema,
                    generation = excluded.generation,
                    payload_enc = excluded.payload_enc,
                    updated_at = excluded.updated_at",
                params![
                    CHECKPOINT_SCHEMA as i64,
                    pending.generation as i64,
                    payload_enc,
                    now_ms() as i64,
                ],
            )
            .map_err(|_| storage("checkpoint-write"))?;
        Ok(())
    }

    /// Load the pending restore set. Returns `KeyUnavailable` (without touching
    /// the row) when the local key cannot be used, so a later run can recover
    /// it; corrupt records are isolated and returned as `Ok(None)`.
    pub fn load_pending(&mut self) -> Result<PendingLookup, BrowserError> {
        let row: Option<(i64, i64, String)> = self
            .conn
            .query_row(
                "SELECT schema, generation, payload_enc FROM pending_restore WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|_| storage("checkpoint-read"))?;
        let Some((schema, _generation, payload_enc)) = row else {
            return Ok(PendingLookup::Ok(None));
        };
        if schema as u32 > CHECKPOINT_SCHEMA {
            return Ok(PendingLookup::Ok(None));
        }
        let cipher = match self.ensure_cipher(false) {
            Ok(cipher) => cipher.clone(),
            Err(error) if key_problem(&error) => return Ok(PendingLookup::KeyUnavailable),
            Err(error) => return Err(error),
        };
        let json = match cipher.open_text(CTX_PENDING, &payload_enc) {
            Ok(json) => json,
            Err(error) if key_problem(&error) => return Ok(PendingLookup::KeyUnavailable),
            Err(_) => {
                self.isolate_corrupt("pending_restore", &payload_enc, "decrypt");
                let _ = self.clear_pending();
                let _ = self.set_flag("pending_notice", "checkpoint-corrupt");
                return Ok(PendingLookup::Ok(None));
            }
        };
        let parsed: Result<PendingData, _> = serde_json::from_str(&json);
        let data: PendingData = match parsed {
            Ok(data) if data.schema <= CHECKPOINT_SCHEMA => data,
            _ => {
                self.isolate_corrupt("pending_restore", &payload_enc, "decode");
                let _ = self.clear_pending();
                let _ = self.set_flag("pending_notice", "checkpoint-corrupt");
                return Ok(PendingLookup::Ok(None));
            }
        };
        Ok(PendingLookup::Ok(Some(data)))
    }

    pub fn clear_pending(&mut self) -> Result<(), BrowserError> {
        self.conn
            .execute("DELETE FROM pending_restore WHERE id = 1", [])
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

    pub fn site_clear_pending(&mut self) -> bool {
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

/// Small wrapper so `load_startup` can distinguish a missing key (keep the
/// encrypted row) from a genuinely absent pending set.
pub enum PendingLookup {
    Ok(Option<PendingData>),
    KeyUnavailable,
}

impl PendingLookup {
    /// True only when no pending set exists; an unavailable key is not "none".
    pub fn is_none(&self) -> bool {
        matches!(self, Self::Ok(None))
    }

    /// Test convenience: unwrap the decrypted option, panicking on key loss.
    #[cfg(test)]
    pub fn unwrap(self) -> Option<PendingData> {
        match self {
            Self::Ok(value) => value,
            Self::KeyUnavailable => panic!("pending key unavailable"),
        }
    }
}

use PendingLookup::{KeyUnavailable, Ok as OkSome};

