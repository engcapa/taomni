//! Reconcile the encrypted task log with the filesystem on startup.
//!
//! Restore never performs network I/O. Tasks that were active are paused (or
//! marked `restartRequired` when the partial/target/validator can no longer be
//! trusted), verified publish-pending tasks are reconciled with the target,
//! and only the user's explicit `resume`/`retry` may contact the network.

use super::engine;
use super::journal::LoadOutcome;
use super::publish::{self, TargetIdentity};
use super::state::{DEFAULT_OWNER, Inner, TaskEntry, TaskRecord, now_ms, owner_label, touch};
use crate::browser::model::{BrowserError, DownloadState, DownloadTransport, ErrorCode};
use crate::browser::network::ResolvedEgress;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

fn storage(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::StorageFailed, true).detail(detail)
}

fn source_changed(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::SourceChanged, true).detail(detail)
}

pub(crate) fn restore(inner: &Arc<Inner>) -> Result<(), BrowserError> {
    match inner.journal.load(&inner.paths) {
        LoadOutcome::Missing => {
            let mut state = inner.lock_state();
            state.tasks.clear();
            state.offers.clear();
            state.decisions.clear();
            // No journal describes any capture; leftover private temps are
            // unusable and must not accumulate.
            engine::prune_engine_temps(&inner.paths, &HashSet::new());
            Ok(())
        }
        LoadOutcome::KeyUnavailable(error) => {
            *inner
                .journal_block
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error.clone());
            Err(error)
        }
        LoadOutcome::Unsupported(error) => {
            *inner
                .journal_block
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error.clone());
            Err(error)
        }
        LoadOutcome::Corrupt(error) => {
            // Preserve the damaged bytes beside the active log and start with an
            // empty list; the next persist creates a clean active file.
            let quarantined = inner.journal.quarantine();
            tracing::warn!(
                quarantined = quarantined.is_some(),
                detail = error.detail_id.as_deref().unwrap_or("journal-corrupt"),
                "browser download journal was corrupt; starting with an empty task list"
            );
            let mut state = inner.lock_state();
            state.tasks.clear();
            state.offers.clear();
            state.decisions.clear();
            inner.persist_best_effort(&state);
            drop(state);
            engine::prune_engine_temps(&inner.paths, &HashSet::new());
            Ok(())
        }
        LoadOutcome::Loaded(entries) => {
            let now = now_ms();
            let current_route = inner.proxy_route().ok();
            let mut tasks = Vec::new();
            let mut skipped = 0usize;
            for entry in entries {
                match TaskRecord::from_persisted(entry) {
                    Ok((record, _persisted_owner)) => {
                        let record = reconcile(inner, record, current_route.as_ref(), now);
                        // Restored tasks are owned by the main window; the
                        // persisted owner label may refer to a closed window.
                        tasks.push(TaskEntry {
                            record,
                            owner_window: owner_label(Some(DEFAULT_OWNER)),
                            control: None,
                        });
                    }
                    Err(detail) => {
                        skipped += 1;
                        tracing::warn!(detail, "skipping invalid persisted browser download task");
                    }
                }
            }
            if skipped > 0 {
                tracing::warn!(
                    skipped,
                    "some persisted browser download tasks were unreadable"
                );
            }
            let mut state = inner.lock_state();
            state.tasks = tasks;
            state.offers.clear();
            state.decisions.clear();
            inner.persist_best_effort(&state);
            // Keep only the private engine captures that a paused/active task
            // can still import; everything else (completed, publish-pending,
            // needsSource, abandoned offers) is unreferenced temp.
            let keep = state
                .tasks
                .iter()
                .filter(|entry| {
                    entry.record.transport == DownloadTransport::EngineManaged
                        && ((entry.record.state == DownloadState::Paused
                            && !entry.record.publish_pending)
                            || (entry.record.state == DownloadState::Failed
                                && entry
                                    .record
                                    .error
                                    .as_ref()
                                    .is_some_and(|error| error.retryable)))
                })
                .filter_map(|entry| entry.record.engine_transfer_id.clone())
                .collect::<HashSet<_>>();
            drop(state);
            engine::prune_engine_temps(&inner.paths, &keep);
            Ok(())
        }
    }
}

fn reconcile(
    inner: &Arc<Inner>,
    mut record: TaskRecord,
    current_route: Option<&ResolvedEgress>,
    now: u64,
) -> TaskRecord {
    record.bytes_per_second = None;
    record.eta_seconds = None;
    if let Some(route) = current_route {
        if !record.route_version.is_empty() && record.route_version != route.version {
            record.route_changed = true;
            record.route = route.label.clone();
        }
    }
    if record.transport == DownloadTransport::EngineManaged {
        return reconcile_engine(inner, record, now);
    }
    let was_active = matches!(
        record.state,
        DownloadState::Connecting
            | DownloadState::Downloading
            | DownloadState::Verifying
            | DownloadState::Pausing
            | DownloadState::Choosing
            | DownloadState::Cancelling
    );
    match record.state {
        DownloadState::Completed => {
            record.can_cleanup = false;
            record.publish_pending = false;
            record.bytes_per_second = None;
            record.eta_seconds = None;
            if record.completed_at.is_none() {
                record.completed_at = Some(now);
            }
        }
        DownloadState::Failed
        | DownloadState::Cancelled
        | DownloadState::NeedsSource
        | DownloadState::RestartRequired => {
            record.can_cleanup = partial_exists(&record);
            record.bytes_per_second = None;
            record.eta_seconds = None;
            if record.state == DownloadState::RestartRequired && record.restart_reason.is_none() {
                record.restart_reason = Some("app-restarted".into());
            }
        }
        _ => reconcile_unfinished(&mut record, was_active, now),
    }
    touch(&mut record);
    record
}

/// Restart reconciliation for an engine-managed capture. App restart destroys
/// the native engine transfer, so resume is only possible from a private temp
/// whose length matches the recorded evidence; otherwise the user must return
/// to the site and generate a fresh download (never a silent second request).
fn reconcile_engine(inner: &Arc<Inner>, mut record: TaskRecord, now: u64) -> TaskRecord {
    match record.state {
        DownloadState::Completed => {
            record.can_cleanup = false;
            record.publish_pending = false;
            record.bytes_per_second = None;
            record.eta_seconds = None;
            if record.completed_at.is_none() {
                record.completed_at = Some(now);
            }
        }
        DownloadState::Failed
        | DownloadState::Cancelled
        | DownloadState::NeedsSource
        | DownloadState::RestartRequired => {
            record.can_cleanup = partial_exists(&record);
            record.bytes_per_second = None;
            record.eta_seconds = None;
            record.publish_pending = false;
            if record.state == DownloadState::RestartRequired && record.restart_reason.is_none() {
                record.restart_reason = Some("app-restarted".into());
            }
        }
        _ => reconcile_engine_unfinished(inner, &mut record, now),
    }
    touch(&mut record);
    record
}

fn reconcile_engine_unfinished(inner: &Arc<Inner>, record: &mut TaskRecord, now: u64) {
    // A verified partial only needs the existing local publish reconciliation.
    if record.publish_pending && record.actual_sha256.is_some() {
        let actual = record.actual_sha256.clone().unwrap_or_default();
        if publish::target_matches_digest(&record.target_path, &actual)
            && super::provenance::marked(
                &record.target_path,
                record.expected_final_url.as_deref().unwrap_or(&record.url),
                &actual,
            )
        {
            record.state = DownloadState::Completed;
            record.completed_at = record.completed_at.or(Some(now));
            record.publish_pending = false;
            record.can_cleanup = false;
            record.error = None;
            record.restart_reason = None;
            return;
        }
        let partial_ok = match partial_len(record) {
            Ok(Some(len)) => publish::hash_file_sync(&record.partial_path)
                .map(|digest| {
                    digest == actual && record.expected_total.is_none_or(|total| total == len)
                })
                .unwrap_or(false),
            _ => false,
        };
        if partial_ok {
            record.state = DownloadState::Paused;
            record.publish_pending = true;
            record.can_cleanup = false;
            record.error = None;
            record.restart_reason = None;
            record.received_bytes = partial_len(record)
                .ok()
                .flatten()
                .unwrap_or(record.received_bytes);
            return;
        }
        needs_source(
            record,
            "publish-interrupted",
            source_changed("publish-interrupted"),
        );
        record.actual_sha256 = None;
        record.publish_pending = false;
        return;
    }
    if record.state == DownloadState::Verifying {
        needs_source(
            record,
            "publish-interrupted",
            source_changed("publish-interrupted"),
        );
        record.publish_pending = false;
        return;
    }
    // Only a complete private temp (exact recorded length, or a length
    // recorded when the engine finished before the pause) can be imported.
    let hint = record.expected_total.or(record.offer_total);
    let temp_len = record
        .engine_transfer_id
        .as_deref()
        .and_then(|id| engine::engine_temp_len(&inner.paths, id));
    if let (Some(temp_len), Some(hint)) = (temp_len, hint) {
        if temp_len == hint {
            record.state = DownloadState::Paused;
            record.expected_total = Some(temp_len);
            record.offer_total = None;
            record.total_bytes = Some(temp_len);
            record.received_bytes = temp_len;
            record.error = None;
            record.publish_pending = false;
            record.can_cleanup = false;
            record.restart_reason = Some("app-restarted".into());
            return;
        }
    }
    needs_source(
        record,
        "engine-transfer-interrupted",
        source_changed("engine-transfer-interrupted"),
    );
}

fn needs_source(record: &mut TaskRecord, reason: &str, error: BrowserError) {
    record.state = DownloadState::NeedsSource;
    record.restart_reason = Some(reason.to_owned());
    record.error = Some(error);
    record.publish_pending = false;
    record.retry_restarts = false;
    record.bytes_per_second = None;
    record.eta_seconds = None;
    record.can_cleanup = partial_exists(record);
    record.received_bytes = partial_len(record)
        .ok()
        .flatten()
        .unwrap_or(record.received_bytes);
}

fn partial_exists(record: &TaskRecord) -> bool {
    record
        .target_path
        .parent()
        .and_then(|parent| publish::inspect_partial(&record.partial_path, parent, &record.id).ok())
        .map(|inspection| inspection.exists)
        .unwrap_or(false)
}

fn partial_len(record: &TaskRecord) -> Result<Option<u64>, BrowserError> {
    let parent = record
        .target_path
        .parent()
        .ok_or_else(|| storage("target-invalid"))?;
    let inspection = publish::inspect_partial(&record.partial_path, parent, &record.id)?;
    Ok(inspection.exists.then_some(inspection.len))
}

fn reconcile_unfinished(record: &mut TaskRecord, was_active: bool, now: u64) {
    // Publish-pending tasks were verified before the crash: distinguish an
    // already-published target from a pending local publication.
    if record.publish_pending && record.actual_sha256.is_some() {
        let actual = record.actual_sha256.clone().unwrap_or_default();
        if publish::target_matches_digest(&record.target_path, &actual)
            && super::provenance::marked(
                &record.target_path,
                record.expected_final_url.as_deref().unwrap_or(&record.url),
                &actual,
            )
        {
            record.state = DownloadState::Completed;
            record.completed_at = record.completed_at.or(Some(now));
            record.publish_pending = false;
            record.can_cleanup = false;
            record.error = None;
            record.restart_reason = None;
            return;
        }
        let partial_ok = match partial_len(record) {
            Ok(Some(len)) => publish::hash_file_sync(&record.partial_path)
                .map(|digest| {
                    digest == actual && record.expected_total.is_none_or(|total| total == len)
                })
                .unwrap_or(false),
            _ => false,
        };
        if partial_ok {
            record.state = DownloadState::Paused;
            record.publish_pending = true;
            record.can_cleanup = false;
            record.error = None;
            record.restart_reason = None;
            record.received_bytes = partial_len(record)
                .ok()
                .flatten()
                .unwrap_or(record.received_bytes);
            record.bytes_per_second = None;
            record.eta_seconds = None;
            return;
        }
        mark_restart(
            record,
            "publish-interrupted",
            source_changed("publish-interrupted"),
            was_active,
        );
        record.actual_sha256 = None;
        record.publish_pending = false;
        return;
    }
    if was_active && record.state == DownloadState::Verifying {
        mark_restart(
            record,
            "publish-interrupted",
            source_changed("publish-interrupted"),
            true,
        );
        record.publish_pending = false;
        return;
    }
    // The target directory must still resolve to the directory that was
    // recorded when the user chose the save path.
    let Some(parent) = record.target_path.parent().map(Path::to_path_buf) else {
        mark_restart(
            record,
            "target-invalid",
            storage("target-invalid"),
            was_active,
        );
        return;
    };
    let dir_identity = match &record.dir_identity {
        Some(identity) => identity.clone(),
        None => {
            // Older/partial records: snapshot the current canonical parent.
            let resolved = match publish::resolve_target(&record.target_display) {
                Ok(resolved) => resolved,
                Err(error) => {
                    mark_restart(record, "target-invalid", error, was_active);
                    return;
                }
            };
            record.target_identity = Some(resolved.target_identity.clone());
            resolved.dir_identity
        }
    };
    let canonical_parent = match publish::verify_dir_identity(&dir_identity) {
        Ok(parent) => parent,
        Err(error) => {
            let reason = if error.detail_id.as_deref() == Some("target-dir-changed") {
                "target-dir-changed"
            } else {
                "target-missing"
            };
            mark_restart(record, reason, error, was_active);
            return;
        }
    };
    if canonical_parent != parent {
        mark_restart(
            record,
            "target-dir-changed",
            storage("target-dir-changed"),
            was_active,
        );
        return;
    }
    // Re-check the target file identity; a replaced/removed link or a new file
    // the user did not confirm must not be overwritten silently.
    let target = canonical_parent.join(&record.file_name);
    let recorded_target = record.target_identity.clone().unwrap_or_default();
    match std::fs::symlink_metadata(&target) {
        Ok(meta) => {
            let plain_file = meta.is_file() && !meta.file_type().is_symlink();
            #[cfg(windows)]
            let plain_file = plain_file && {
                use std::os::windows::fs::MetadataExt;
                meta.file_attributes() & 0x400 == 0
            };
            if !plain_file {
                mark_restart(
                    record,
                    "target-invalid",
                    storage("target-invalid"),
                    was_active,
                );
                return;
            }
            if !record.overwrite {
                mark_restart(
                    record,
                    "overwrite-required",
                    BrowserError::new(ErrorCode::OverwriteRequired, true)
                        .detail("overwrite-required"),
                    was_active,
                );
                return;
            }
            let current = current_target_identity(&meta);
            if !same_target_identity(&recorded_target, &current) {
                mark_restart(
                    record,
                    "target-changed",
                    BrowserError::new(ErrorCode::OverwriteRequired, true).detail("target-changed"),
                    was_active,
                );
                return;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if recorded_target.existed && !record.overwrite {
                mark_restart(
                    record,
                    "target-changed",
                    BrowserError::new(ErrorCode::OverwriteRequired, true).detail("target-changed"),
                    was_active,
                );
                return;
            }
        }
        Err(_) => {
            mark_restart(
                record,
                "target-invalid",
                storage("target-inspect"),
                was_active,
            );
            return;
        }
    }
    let partial = match partial_len(record) {
        Ok(partial) => partial,
        Err(error) => {
            let reason = if error.detail_id.as_deref() == Some("partial-invalid") {
                "partial-invalid"
            } else {
                "partial-identity"
            };
            mark_restart(record, reason, error, was_active);
            return;
        }
    };
    let Some(len) = partial else {
        // Nothing was written yet: a fresh resume from byte zero is safe.
        record.state = DownloadState::Paused;
        record.received_bytes = 0;
        record.error = None;
        record.publish_pending = false;
        record.can_cleanup = false;
        let _ = was_active;
        record.restart_reason = Some("app-restarted".into());
        return;
    };
    record.received_bytes = len;
    if let Some(total) = record.expected_total {
        if len > total {
            mark_restart(
                record,
                "partial-too-large",
                source_changed("partial-too-large"),
                was_active,
            );
            return;
        }
    }
    if len > 0 && record.strong_etag.is_none() {
        // Cross-restart appends require a strong validator; without one the
        // bytes already on disk cannot be proven to describe the same resource.
        mark_restart(
            record,
            "no-strong-validator",
            source_changed("no-strong-validator"),
            was_active,
        );
        return;
    }
    record.state = DownloadState::Paused;
    record.error = None;
    record.publish_pending = false;
    record.can_cleanup = false;
    let _ = was_active;
    record.restart_reason = Some("app-restarted".into());
}

fn mark_restart(record: &mut TaskRecord, reason: &str, error: BrowserError, was_active: bool) {
    record.state = DownloadState::RestartRequired;
    record.restart_reason = Some(reason.to_owned());
    record.error = Some(error);
    record.publish_pending = false;
    record.bytes_per_second = None;
    record.eta_seconds = None;
    record.can_cleanup = partial_exists(record);
    record.received_bytes = partial_len(record)
        .ok()
        .flatten()
        .unwrap_or(record.received_bytes);
    let _ = was_active;
}

fn current_target_identity(meta: &std::fs::Metadata) -> TargetIdentity {
    let (dev, ino) = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            (Some(meta.dev()), Some(meta.ino()))
        }
        #[cfg(not(unix))]
        {
            (None, None)
        }
    };
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64);
    TargetIdentity {
        existed: true,
        len: Some(meta.len()),
        mtime_ms,
        dev,
        ino,
    }
}

fn same_target_identity(recorded: &TargetIdentity, current: &TargetIdentity) -> bool {
    if !recorded.existed {
        return false;
    }
    let same_inode = match (recorded.dev, recorded.ino, current.dev, current.ino) {
        (Some(a), Some(b), Some(c), Some(d)) => a == c && b == d,
        _ => true,
    };
    same_inode && recorded.len == current.len && recorded.mtime_ms == current.mtime_ms
}
