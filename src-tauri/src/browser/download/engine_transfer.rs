//! Engine-managed download capture import (R08).
//!
//! An engine-owned response (site cookies/auth, redirect, one-time URL,
//! unknown/non-GET method, HTML attachment) is fetched only once by the native
//! engine into an app-private temp file. This worker waits for the capture to
//! finish (or finds a complete capture after a restart), copies it into the
//! per-task partial next to the user's chosen target, verifies it and publishes
//! atomically. It never issues a network request and never re-issues the
//! source request; identity/length/digest failures end in `needsSource` with
//! the old artifact and safe partials preserved.

use super::engine;
use super::publish;
use super::state::{Inner, TaskControl, TaskRecord};
use super::stream::{
    finalize_cancelled, finalize_failed, finalize_needs_source, finalize_paused, partial_parent,
    stop_finalize, update_task, update_task_if_running,
};
use super::transfer::{source_error, storage_error};
use crate::browser::model::{
    BrowserError, DownloadDelta, DownloadState, EngineDownloadState, ErrorCode,
};
use std::sync::Arc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Engine-managed capture import (R08)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImportOutcome {
    /// The helper already finalized the task (terminal state or retryable
    /// failure); the worker must simply finish.
    Stopped,
    /// Paused before verification started: the regular partial (if any) and
    /// the complete private engine temp are both kept for resume/restart.
    Paused,
    /// Cancelled by the user: caller aborts the engine and finalizes cancelled.
    Cancelled,
}

enum EngineTemp {
    Complete(u64),
    Oversized(u64),
    Unusable { temp_len: Option<u64> },
}

fn engine_temp_inspection(
    inner: &Arc<Inner>,
    transfer_id: &str,
    expected_total: Option<u64>,
    offer_total: Option<u64>,
) -> EngineTemp {
    let Some(len) = engine::engine_temp_len(&inner.paths, transfer_id) else {
        return EngineTemp::Unusable { temp_len: None };
    };
    match expected_total.or(offer_total) {
        Some(hint) if hint == len => EngineTemp::Complete(len),
        Some(hint) if len > hint => EngineTemp::Oversized(len),
        _ => EngineTemp::Unusable {
            temp_len: Some(len),
        },
    }
}

fn engine_report_progress(inner: &Arc<Inner>, task_id: &str, received: u64, total: Option<u64>) {
    let mut state = inner.lock_state();
    let payload = {
        let Some(entry) = state.task_mut(task_id) else {
            return;
        };
        let record = &mut entry.record;
        if record.state != DownloadState::Connecting && record.state != DownloadState::Downloading {
            return;
        }
        if record.received_bytes == received && (total.is_none() || record.total_bytes == total) {
            return;
        }
        record.received_bytes = received;
        if total.is_some() {
            record.total_bytes = total;
        }
        if record.state == DownloadState::Connecting {
            record.state = DownloadState::Downloading;
        }
        super::state::touch(record);
        (record.to_task(), entry.owner_window.clone())
    };
    inner.emit(
        DownloadDelta {
            task: Some(payload.0),
            ..Default::default()
        },
        Some(&payload.1),
    );
}

/// Import the complete engine-captured temp file into the task partial next to
/// the user's chosen target, then verify and publish atomically. No network
/// request is ever made here and no second owner exists for these bytes.
async fn import_engine_temp(
    inner: &Arc<Inner>,
    task_id: &str,
    control: &TaskControl,
    transfer_id: &str,
    reported_total: Option<u64>,
    offer_total: Option<u64>,
) -> ImportOutcome {
    let Some(record) = inner
        .lock_state()
        .task(task_id)
        .map(|entry| entry.record.clone())
    else {
        return ImportOutcome::Stopped;
    };
    if control.cancel.is_cancelled() {
        return ImportOutcome::Cancelled;
    }
    if control.pause.is_cancelled() {
        return ImportOutcome::Paused;
    }
    let Some(temp_path) = engine::engine_temp_file(&inner.paths, transfer_id) else {
        finalize_needs_source(
            inner,
            task_id,
            source_error("engine-transfer-missing"),
            None,
        );
        return ImportOutcome::Stopped;
    };
    let temp_len = match std::fs::symlink_metadata(&temp_path) {
        Ok(meta) if !meta.file_type().is_symlink() && meta.is_file() => meta.len(),
        _ => {
            inner.cancel_engine(Some(transfer_id));
            finalize_needs_source(
                inner,
                task_id,
                source_error("engine-transfer-interrupted"),
                None,
            );
            return ImportOutcome::Stopped;
        }
    };
    // The captured file must agree with every length hint recorded from the
    // native response; a mismatch means the capture cannot be proven whole.
    let hint = record.expected_total.or(offer_total).or(reported_total);
    if let Some(hint) = hint {
        if hint != temp_len {
            let detail = if temp_len > hint {
                "size-changed"
            } else {
                "engine-transfer-interrupted"
            };
            inner.cancel_engine(Some(transfer_id));
            finalize_needs_source(inner, task_id, source_error(detail), Some(temp_len));
            return ImportOutcome::Stopped;
        }
    }
    let Some(parent) = partial_parent(&record) else {
        finalize_failed(
            inner,
            task_id,
            storage_error("target-invalid"),
            None,
            false,
            false,
        );
        return ImportOutcome::Stopped;
    };
    // Move the task into its streaming phase with the authoritative total.
    let entered = update_task_if_running(inner, task_id, control, true, |record| {
        record.expected_total = Some(temp_len);
        record.offer_total = None;
        record.total_bytes = Some(temp_len);
        record.received_bytes = 0;
        record.state = DownloadState::Downloading;
        record.error = None;
        record.restart_reason = None;
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.retry_restarts = false;
        record.can_cleanup = false;
    });
    if !entered {
        return if control.cancel.is_cancelled() {
            ImportOutcome::Cancelled
        } else {
            ImportOutcome::Paused
        };
    }
    let mut source = match tokio::fs::File::open(&temp_path).await {
        Ok(file) => file,
        Err(_) => {
            inner.cancel_engine(Some(transfer_id));
            finalize_needs_source(
                inner,
                task_id,
                source_error("engine-transfer-interrupted"),
                Some(0),
            );
            return ImportOutcome::Stopped;
        }
    };
    let mut file = match publish::open_partial_fresh(&record.partial_path, &parent, task_id) {
        Ok(file) => file,
        Err(error) => {
            finalize_failed(inner, task_id, error, Some(0), false, false);
            return ImportOutcome::Stopped;
        }
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut copied = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    let mut last_report = std::time::Instant::now();
    let mut interrupted: Option<ImportOutcome> = None;
    loop {
        if control.cancel.is_cancelled() {
            interrupted = Some(ImportOutcome::Cancelled);
            break;
        }
        if control.pause.is_cancelled() {
            interrupted = Some(ImportOutcome::Paused);
            break;
        }
        if copied >= temp_len {
            break;
        }
        let read = match source.read(&mut buffer).await {
            Ok(0) => break,
            Ok(read) => read,
            Err(_) => {
                finalize_failed(
                    inner,
                    task_id,
                    storage_error("engine-read"),
                    Some(copied),
                    false,
                    false,
                );
                return ImportOutcome::Stopped;
            }
        };
        let next = copied.saturating_add(read as u64);
        if next > temp_len {
            inner.cancel_engine(Some(transfer_id));
            finalize_needs_source(inner, task_id, source_error("size-changed"), Some(copied));
            return ImportOutcome::Stopped;
        }
        if file.write_all(&buffer[..read]).await.is_err() {
            finalize_failed(
                inner,
                task_id,
                storage_error("write"),
                Some(copied),
                false,
                false,
            );
            return ImportOutcome::Stopped;
        }
        copied = next;
        if last_report.elapsed() >= Duration::from_millis(150) || copied == temp_len {
            engine_report_progress(inner, task_id, copied, Some(temp_len));
            last_report = std::time::Instant::now();
        }
    }
    let mut sync_ok = file.flush().await.is_ok();
    if sync_ok {
        sync_ok = file.sync_all().await.is_ok();
    }
    drop(file);
    drop(source);
    if let Some(outcome) = interrupted {
        return outcome;
    }
    if !sync_ok {
        finalize_failed(
            inner,
            task_id,
            storage_error("sync"),
            Some(copied),
            false,
            false,
        );
        return ImportOutcome::Stopped;
    }
    if copied != temp_len {
        inner.cancel_engine(Some(transfer_id));
        finalize_needs_source(
            inner,
            task_id,
            source_error("engine-transfer-interrupted"),
            Some(copied),
        );
        return ImportOutcome::Stopped;
    }
    let entered = update_task_if_running(inner, task_id, control, true, |record| {
        record.received_bytes = temp_len;
        record.total_bytes = Some(temp_len);
        record.state = DownloadState::Verifying;
        record.error = None;
        record.restart_reason = None;
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.can_cleanup = false;
    });
    if !entered {
        return if control.cancel.is_cancelled() {
            ImportOutcome::Cancelled
        } else {
            ImportOutcome::Paused
        };
    }
    super::verify::verify_publish(inner, task_id, None).await;
    ImportOutcome::Stopped
}

pub(super) async fn run_engine(
    inner: &Arc<Inner>,
    task_id: &str,
    control: &TaskControl,
    previously_admitted: bool,
) {
    let Some(initial) = inner
        .lock_state()
        .task(task_id)
        .map(|entry| entry.record.clone())
    else {
        return;
    };
    if control.cancel.is_cancelled() || control.pause.is_cancelled() {
        stop_finalize(inner, task_id, control);
        return;
    }
    let Some(transfer_id) = initial.engine_transfer_id.clone() else {
        finalize_needs_source(
            inner,
            task_id,
            source_error("engine-transfer-missing"),
            None,
        );
        return;
    };
    // The native operation belongs to its original effective route. Never
    // relabel that operation with the current route or release it after a
    // route/vault failure; it cannot be replayed as a new request.
    let route = match inner.proxy_route() {
        Ok(route) if initial.route_version.is_empty() || initial.route_version == route.version => {
            route
        }
        Ok(_) => {
            inner.cancel_engine(Some(&transfer_id));
            finalize_needs_source(inner, task_id, source_error("route-changed"), None);
            return;
        }
        Err(error) => {
            inner.cancel_engine(Some(&transfer_id));
            finalize_needs_source(inner, task_id, error, None);
            return;
        }
    };
    {
        let mut state = inner.lock_state();
        if let Some(entry) = state.task_mut(task_id) {
            entry.record.route = route.label;
            entry.record.route_version = route.version;
        }
    }
    // Release only the already bound native response after an approved target
    // has been journaled and a transfer slot admitted this worker.
    let local_only = previously_admitted
        && inner.engine_status(&transfer_id).state == EngineDownloadState::Unknown;
    // A restarted engine cannot approve or release the expired native handle.
    // Enter only the length/identity-checked private-file import leg in this case.
    if !local_only
        && let Err(error) = inner
            .engine_hooks()
            .ok_or_else(|| source_error("engine-unavailable"))
            .and_then(|h| (h.accept)(&transfer_id))
    {
        inner.cancel_engine(Some(&transfer_id));
        finalize_needs_source(inner, task_id, error, None);
        return;
    }
    let offer_total = initial.offer_total;
    let expected_total = initial.expected_total;
    loop {
        if control.cancel.is_cancelled() {
            inner.cancel_engine(Some(&transfer_id));
            finalize_cancelled(inner, task_id);
            return;
        }
        let mut status = inner.engine_status(&transfer_id);
        if local_only {
            status.state = EngineDownloadState::Unknown;
        }
        match status.state {
            EngineDownloadState::Running => {
                if control.pause.is_cancelled() {
                    // WebKitGTK has no download pause: abort the native
                    // transfer and discard its private temp. Resume reports
                    // needsSource; no second request is ever issued.
                    inner.cancel_engine(Some(&transfer_id));
                    finalize_paused(inner, task_id);
                    return;
                }
                engine_report_progress(
                    inner,
                    task_id,
                    status.received_bytes,
                    status.total_bytes.or(offer_total),
                );
                tokio::select! {
                    biased;
                    _ = control.cancel.cancelled() => {}
                    _ = control.pause.cancelled() => {}
                    _ = tokio::time::sleep(Duration::from_millis(60)) => {}
                }
            }
            EngineDownloadState::Finished => {
                if control.pause.is_cancelled() {
                    // The engine body is already complete: keep the private
                    // temp (and record its complete length) so resume or a
                    // restart can import and publish it without new network.
                    let len = engine::engine_temp_len(&inner.paths, &transfer_id)
                        .or(Some(status.received_bytes));
                    if let Some(len) = len {
                        let hint = expected_total.or(status.total_bytes).or(offer_total);
                        if let Some(hint) = hint {
                            if hint != len {
                                inner.cancel_engine(Some(&transfer_id));
                                finalize_needs_source(
                                    inner,
                                    task_id,
                                    source_error("size-changed"),
                                    Some(len),
                                );
                                return;
                            }
                        }
                        update_task(inner, task_id, true, |record| {
                            if record.expected_total.is_none() {
                                record.expected_total = Some(len);
                            }
                            record.received_bytes = len;
                            record.total_bytes = Some(len);
                        });
                        finalize_paused(inner, task_id);
                    } else {
                        inner.cancel_engine(Some(&transfer_id));
                        finalize_paused(inner, task_id);
                    }
                    return;
                }
                match import_engine_temp(
                    inner,
                    task_id,
                    control,
                    &transfer_id,
                    status.total_bytes,
                    offer_total,
                )
                .await
                {
                    ImportOutcome::Stopped => {}
                    ImportOutcome::Paused => finalize_paused(inner, task_id),
                    ImportOutcome::Cancelled => {
                        inner.cancel_engine(Some(&transfer_id));
                        finalize_cancelled(inner, task_id);
                    }
                }
                return;
            }
            EngineDownloadState::Failed
            | EngineDownloadState::Cancelled
            | EngineDownloadState::Unknown => {
                if control.pause.is_cancelled() {
                    inner.cancel_engine(Some(&transfer_id));
                    finalize_paused(inner, task_id);
                    return;
                }
                // No live engine owns the transfer (failed, aborted, or the
                // app restarted). Only a captured temp whose length matches
                // the recorded evidence may be imported; otherwise the user
                // must return to the site — never issue a second request.
                match engine_temp_inspection(inner, &transfer_id, expected_total, offer_total) {
                    EngineTemp::Complete(len) => {
                        match import_engine_temp(
                            inner,
                            task_id,
                            control,
                            &transfer_id,
                            Some(len),
                            offer_total,
                        )
                        .await
                        {
                            ImportOutcome::Stopped => {}
                            ImportOutcome::Paused => finalize_paused(inner, task_id),
                            ImportOutcome::Cancelled => {
                                inner.cancel_engine(Some(&transfer_id));
                                finalize_cancelled(inner, task_id);
                            }
                        }
                    }
                    EngineTemp::Oversized(_) => {
                        inner.cancel_engine(Some(&transfer_id));
                        finalize_needs_source(
                            inner,
                            task_id,
                            source_error("size-changed"),
                            Some(status.received_bytes),
                        );
                    }
                    EngineTemp::Unusable { temp_len } => {
                        let received = temp_len.unwrap_or(status.received_bytes);
                        inner.cancel_engine(Some(&transfer_id));
                        if status.state == EngineDownloadState::Failed {
                            match status.failure.as_deref() {
                                Some("storage") => finalize_failed(
                                    inner,
                                    task_id,
                                    storage_error("engine-storage"),
                                    Some(received),
                                    false,
                                    false,
                                ),
                                Some("auth-expired") => finalize_needs_source(
                                    inner,
                                    task_id,
                                    BrowserError::new(ErrorCode::PolicyDenied, true)
                                        .detail("auth-expired"),
                                    Some(received),
                                ),
                                _ => finalize_needs_source(
                                    inner,
                                    task_id,
                                    source_error("engine-transfer-failed"),
                                    Some(received),
                                ),
                            }
                        } else {
                            finalize_needs_source(
                                inner,
                                task_id,
                                source_error("engine-transfer-interrupted"),
                                Some(received),
                            );
                        }
                    }
                }
                return;
            }
        }
    }
}
