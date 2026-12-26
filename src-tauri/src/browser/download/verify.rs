//! Verification and atomic publication for a completed partial.
//!
//! `verify_publish` runs during the non-interruptible `Verifying` phase:
//! length check → SHA-256 over the partial → compare with the expected or
//! locked digest → mark publish-pending in the journal → revalidate target
//! identity → atomic replace/rename → mark `Completed`. Any failure keeps the
//! old target untouched and leaves the partial for retry/cleanup.

use super::publish::{self, PublishRequest};
use super::state::{Inner, TaskControl, TaskRecord, now_ms};
use super::stream::{
    finalize_failed, finalize_integrity_failure, finalize_integrity_needs_source,
    finalize_needs_source, finalize_restart, partial_parent, update_task,
};
use crate::browser::model::{BrowserError, DownloadState, DownloadTransport, ErrorCode};
use std::sync::Arc;

/// Verify the partial and publish it. `locked_digest` is used when the task
/// was verified before (local publish retry) and there is no server expected
/// digest; a mismatch is an integrity failure rather than silent acceptance.
pub(super) async fn verify_publish(
    inner: &Arc<Inner>,
    task_id: &str,
    locked_digest: Option<String>,
) {
    let Some(record) = inner
        .lock_state()
        .task(task_id)
        .map(|entry| entry.record.clone())
    else {
        return;
    };
    // The directory that will receive the file is verified first: if it was
    // moved/replaced (or is missing), the partial path inside it is no longer
    // trustworthy and the task must fail without touching the old target.
    if let Some(dir_identity) = &record.dir_identity {
        if let Err(error) = publish::verify_dir_identity(dir_identity) {
            finalize_failed(inner, task_id, error, None, false, false);
            return;
        }
    }
    let Some(parent) = partial_parent(&record) else {
        finalize_failed(
            inner,
            task_id,
            BrowserError::new(ErrorCode::StorageFailed, false).detail("target-invalid"),
            None,
            false,
            false,
        );
        return;
    };
    let inspection = match publish::inspect_partial(&record.partial_path, &parent, task_id) {
        Ok(inspection) => inspection,
        Err(error) => {
            finalize_failed(inner, task_id, error, None, false, false);
            return;
        }
    };
    if !inspection.exists {
        finalize_failed(
            inner,
            task_id,
            BrowserError::new(ErrorCode::StorageFailed, true).detail("partial-missing"),
            None,
            false,
            false,
        );
        return;
    }
    let actual_len = inspection.len;
    if let Some(total) = record.expected_total {
        if actual_len != total {
            let detail = if actual_len < total {
                "short-read"
            } else {
                "length-mismatch"
            };
            let error = BrowserError::new(ErrorCode::IntegrityFailed, true).detail(detail);
            if record.transport == DownloadTransport::EngineManaged {
                inner.cancel_engine(record.engine_transfer_id.as_deref());
                finalize_needs_source(inner, task_id, error, Some(actual_len));
            } else {
                finalize_failed(inner, task_id, error, Some(actual_len), false, false);
            }
            return;
        }
    }
    let (digest, verified_file) = match publish::hash_for_publish(&record.partial_path).await {
        Ok(digest) => digest,
        Err(error) => {
            finalize_failed(inner, task_id, error, Some(actual_len), false, false);
            return;
        }
    };
    if let Some(dir) = &record.dir_identity {
        if let Err(e) = super::private_parts::attest(&inner.paths, task_id, dir, &verified_file) {
            finalize_failed(inner, task_id, e, Some(actual_len), false, true);
            return;
        }
    }
    let expected = record.expected_sha256.as_deref();
    let locked = locked_digest.as_deref();
    let mismatch = match (expected, locked) {
        (Some(expected), _) => digest != expected,
        (None, Some(locked)) => digest != locked,
        (None, None) => false,
    };
    if mismatch {
        if record.transport == DownloadTransport::EngineManaged {
            // Engine-managed bytes are the single native response; retrying
            // cannot produce a different body without a second request.
            inner.cancel_engine(record.engine_transfer_id.as_deref());
            finalize_integrity_needs_source(inner, task_id, digest, actual_len);
        } else {
            finalize_integrity_failure(inner, task_id, digest, actual_len);
        }
        return;
    }
    let checksum_kind = if expected.is_some() || locked.is_some() {
        "sha-256"
    } else {
        "none"
    };
    // Persist the verified digest and pending flag before the rename so a crash
    // during publication can be reconciled on restore without re-downloading.
    let marked = update_task(inner, task_id, true, |record| {
        record.actual_sha256 = Some(digest.clone());
        record.checksum_kind = Some(checksum_kind.into());
        record.received_bytes = actual_len;
        record.publish_pending = true;
        record.can_cleanup = true;
        record.state = DownloadState::Verifying;
    });
    if !marked {
        return;
    }
    // The partial is verified and durable; the engine capture temp is no
    // longer needed for this task (retries publish the partial locally).
    inner.cancel_engine(record.engine_transfer_id.as_deref());
    let Some(marked_record) = inner
        .lock_state()
        .task(task_id)
        .map(|entry| entry.record.clone())
    else {
        return;
    };
    let Some(dir_identity) = marked_record.dir_identity.clone() else {
        finalize_failed(
            inner,
            task_id,
            BrowserError::new(ErrorCode::StorageFailed, true).detail("target-dir-changed"),
            Some(actual_len),
            false,
            true,
        );
        return;
    };
    let recorded_target = marked_record.target_identity.clone().unwrap_or_default();
    let completed_at = now_ms();
    let source = marked_record
        .expected_final_url
        .as_deref()
        .unwrap_or(&marked_record.url);
    let publish_result = super::provenance::mark(
        &verified_file,
        &marked_record.partial_path,
        source,
        &digest,
        completed_at,
    )
    .and_then(|()| {
        if !super::provenance::same_file(&verified_file, &marked_record.partial_path) {
            return Err(BrowserError::storage("partial-identity"));
        }
        publish::publish_partial(&PublishRequest {
            partial: &marked_record.partial_path,
            target: &marked_record.target_path,
            file_name: &marked_record.file_name,
            task_id,
            overwrite: marked_record.overwrite,
            dir_identity: &dir_identity,
            recorded_target: &recorded_target,
        })
    });
    if let Err(error) = publish_result {
        finalize_failed(inner, task_id, error, Some(actual_len), false, true);
        return;
    }
    update_task(inner, task_id, true, |record| {
        record.state = DownloadState::Completed;
        record.completed_at = Some(completed_at);
        record.received_bytes = actual_len;
        if record.total_bytes.is_none() {
            record.total_bytes = Some(actual_len);
        }
        record.error = None;
        record.restart_reason = None;
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.retry_restarts = false;
        record.can_cleanup = false;
        record.actual_sha256 = Some(digest.clone());
        record.checksum_kind = Some(checksum_kind.into());
    });
}

/// Resume/retry a task whose partial was already verified (publish failed
/// earlier, or restore found a verified partial). No network request is made.
pub(super) async fn run_local_publish(inner: &Arc<Inner>, task_id: &str, control: &TaskControl) {
    if control.cancel.is_cancelled() {
        super::stream::finalize_cancelled(inner, task_id);
        return;
    }
    if control.pause.is_cancelled() {
        super::stream::finalize_paused(inner, task_id);
        return;
    }
    let Some(record) = inner
        .lock_state()
        .task(task_id)
        .map(|entry| entry.record.clone())
    else {
        return;
    };
    // The directory that will receive the file is verified first: if it was
    // moved/replaced (or is missing), the partial path inside it is no longer
    // trustworthy and the task must fail without touching the old target.
    if let Some(dir_identity) = &record.dir_identity {
        if let Err(error) = publish::verify_dir_identity(dir_identity) {
            finalize_failed(inner, task_id, error, None, false, false);
            return;
        }
    }
    let Some(parent) = partial_parent(&record) else {
        finalize_failed(
            inner,
            task_id,
            BrowserError::new(ErrorCode::StorageFailed, false).detail("target-invalid"),
            None,
            false,
            false,
        );
        return;
    };
    let inspection = match publish::inspect_partial(&record.partial_path, &parent, task_id) {
        Ok(inspection) => inspection,
        Err(error) => {
            finalize_failed(inner, task_id, error, None, false, false);
            return;
        }
    };
    if !inspection.exists {
        // The rename already happened before a crash: the target is the result.
        if let Some(actual) = &record.actual_sha256 {
            if publish::target_matches_digest(&record.target_path, actual)
                && super::provenance::marked(
                    &record.target_path,
                    record.expected_final_url.as_deref().unwrap_or(&record.url),
                    actual,
                )
            {
                let completed_at = now_ms();
                update_task(inner, task_id, true, |record| {
                    record.state = DownloadState::Completed;
                    record.completed_at = record.completed_at.or(Some(completed_at));
                    record.error = None;
                    record.restart_reason = None;
                    record.bytes_per_second = None;
                    record.eta_seconds = None;
                    record.publish_pending = false;
                    record.can_cleanup = false;
                });
                inner.cancel_engine(record.engine_transfer_id.as_deref());
                return;
            }
        }
        if record.transport == DownloadTransport::EngineManaged {
            inner.cancel_engine(record.engine_transfer_id.as_deref());
            finalize_needs_source(
                inner,
                task_id,
                BrowserError::new(ErrorCode::SourceChanged, true).detail("partial-missing"),
                None,
            );
        } else {
            finalize_restart(
                inner,
                task_id,
                "partial-missing",
                BrowserError::new(ErrorCode::SourceChanged, true).detail("partial-missing"),
                None,
            );
        }
        return;
    }
    let actual_len = inspection.len;
    let locked = record.actual_sha256.clone();
    update_task(inner, task_id, true, |record| {
        record.state = DownloadState::Verifying;
        record.received_bytes = actual_len;
        record.error = None;
        record.restart_reason = None;
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = true;
        record.retry_restarts = false;
        record.can_cleanup = false;
    });
    verify_publish(inner, task_id, locked).await;
}

#[allow(dead_code)]
fn _unused_record_type(_record: &TaskRecord) {}
