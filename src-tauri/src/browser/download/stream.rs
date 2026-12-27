//! Streaming body transfer and terminal state finalization.
//!
//! Pause/cancel/failure paths stop the network first, flush and sync what was
//! written, and only then publish the new state and delta. A partial is never
//! deleted without validating that the path still names this task's regular
//! file next to the target.

use super::http;
use super::publish;
use super::state::{
    Inner, PERSIST_INTERVAL_MS, PROGRESS_CHUNK_BYTES, PROGRESS_INTERVAL_MS, TaskControl, TaskRecord,
};
use crate::browser::model::{BrowserError, DownloadDelta, DownloadState, ErrorCode};
use crate::browser::network::ResolvedEgress;
use futures::StreamExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) fn partial_parent(record: &TaskRecord) -> Option<PathBuf> {
    record.target_path.parent().map(Path::to_path_buf)
}

pub(super) fn inspect_len(record: &TaskRecord) -> Option<u64> {
    let parent = partial_parent(record)?;
    publish::inspect_partial(&record.partial_path, &parent, &record.id)
        .ok()
        .filter(|inspection| inspection.exists)
        .map(|inspection| inspection.len)
}

pub(super) fn partial_present(record: &TaskRecord) -> bool {
    inspect_len(record).is_some()
}

fn cleanup_partial(inner: &Inner, record: &TaskRecord) -> bool {
    let Some(parent) = partial_parent(record) else {
        return true;
    };
    match super::private_parts::remove(
        &inner.paths,
        &record.partial_path,
        &parent,
        &record.id,
        record.dir_identity.as_ref(),
    ) {
        Ok(_) => false,
        Err(_) => inspect_len(record).is_some(),
    }
}

/// Apply `update`, bump version/timestamp, persist best-effort and emit one
/// delta. Returns false when the task no longer exists.
pub(super) fn update_task(
    inner: &Arc<Inner>,
    task_id: &str,
    persist: bool,
    update: impl FnOnce(&mut TaskRecord),
) -> bool {
    let mut state = inner.lock_state();
    let payload = {
        let Some(entry) = state.task_mut(task_id) else {
            return false;
        };
        update(&mut entry.record);
        super::state::touch(&mut entry.record);
        (entry.record.to_task(), entry.owner_window.clone())
    };
    if persist {
        inner.persist_best_effort(&state);
    }
    inner.emit(
        DownloadDelta {
            task: Some(payload.0),
            ..Default::default()
        },
        Some(&payload.1),
    );
    true
}

/// Apply a running-phase transition only if no pause/cancel was requested and
/// the task is not already `Pausing`/`Cancelling`. The stop check and the state
/// change happen under the same lock as `pause`/`cancel`, so a worker can never
/// move from `Pausing` into `Downloading`/`Verifying` behind the manager's back.
pub(super) fn update_task_if_running(
    inner: &Arc<Inner>,
    task_id: &str,
    control: &TaskControl,
    persist: bool,
    update: impl FnOnce(&mut TaskRecord),
) -> bool {
    let mut state = inner.lock_state();
    let payload = {
        let Some(entry) = state.task_mut(task_id) else {
            return false;
        };
        if control.stop_requested()
            || matches!(
                entry.record.state,
                DownloadState::Pausing | DownloadState::Cancelling
            )
        {
            return false;
        }
        update(&mut entry.record);
        super::state::touch(&mut entry.record);
        (entry.record.to_task(), entry.owner_window.clone())
    };
    if persist {
        inner.persist_best_effort(&state);
    }
    inner.emit(
        DownloadDelta {
            task: Some(payload.0),
            ..Default::default()
        },
        Some(&payload.1),
    );
    true
}

/// Pause after the worker stopped reading and flushed/synced the partial.
pub(crate) fn finalize_paused(inner: &Arc<Inner>, task_id: &str) {
    let actual = {
        let state = inner.lock_state();
        state
            .task(task_id)
            .and_then(|entry| inspect_len(&entry.record))
    };
    update_task(inner, task_id, true, |record| {
        if let Some(actual) = actual {
            record.received_bytes = actual;
        }
        record.state = DownloadState::Paused;
        record.error = None;
        record.restart_reason = None;
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.can_cleanup = false;
    });
}

/// Cancel: stop network, flush/sync and remove the validated partial. When
/// removal fails the partial survives and `can_cleanup = true`.
pub(crate) fn finalize_cancelled(inner: &Arc<Inner>, task_id: &str) {
    let mut state = inner.lock_state();
    let payload = {
        let Some(entry) = state.task_mut(task_id) else {
            return;
        };
        let actual = inspect_len(&entry.record);
        let remaining = cleanup_partial(inner, &entry.record);
        let record = &mut entry.record;
        if let Some(actual) = actual {
            record.received_bytes = actual;
        }
        record.state = DownloadState::Cancelled;
        record.error = None;
        record.restart_reason = None;
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.retry_restarts = false;
        record.actual_sha256 = None;
        record.can_cleanup = remaining;
        super::state::touch(record);
        (record.to_task(), entry.owner_window.clone())
    };
    inner.persist_best_effort(&state);
    inner.emit(
        DownloadDelta {
            task: Some(payload.0),
            ..Default::default()
        },
        Some(&payload.1),
    );
}

pub(super) fn finalize_failed(
    inner: &Arc<Inner>,
    task_id: &str,
    error: BrowserError,
    received: Option<u64>,
    retry_restarts: bool,
    publish_pending: bool,
) {
    update_task(inner, task_id, true, |record| {
        if let Some(received) = received {
            record.received_bytes = received;
        }
        record.state = DownloadState::Failed;
        record.error = Some(error);
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = publish_pending;
        record.retry_restarts = retry_restarts;
        record.can_cleanup = partial_present(record);
    });
}

pub(super) fn finalize_integrity_failure(
    inner: &Arc<Inner>,
    task_id: &str,
    actual: String,
    received: u64,
) {
    update_task(inner, task_id, true, |record| {
        record.state = DownloadState::Failed;
        record.received_bytes = received;
        record.actual_sha256 = Some(actual);
        record.checksum_kind = if record.expected_sha256.is_some() {
            Some("sha-256".into())
        } else {
            Some("none".into())
        };
        record.error =
            Some(BrowserError::new(ErrorCode::IntegrityFailed, true).detail("checksum-mismatch"));
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.retry_restarts = true;
        record.can_cleanup = partial_present(record);
    });
}

/// Integrity failure for an engine-managed capture: the bytes came from the
/// engine's single native response, so a digest mismatch can never be fixed by
/// re-issuing the request. Keep the old target and safe partial, record both
/// digests and send the user back to the site (`needsSource`).
pub(super) fn finalize_integrity_needs_source(
    inner: &Arc<Inner>,
    task_id: &str,
    actual: String,
    received: u64,
) {
    update_task(inner, task_id, true, |record| {
        record.state = DownloadState::NeedsSource;
        record.received_bytes = received;
        record.actual_sha256 = Some(actual);
        record.checksum_kind = if record.expected_sha256.is_some() {
            Some("sha-256".into())
        } else {
            Some("none".into())
        };
        record.error =
            Some(BrowserError::new(ErrorCode::IntegrityFailed, true).detail("checksum-mismatch"));
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.retry_restarts = false;
        record.can_cleanup = partial_present(record);
    });
}

pub(super) fn finalize_restart(
    inner: &Arc<Inner>,
    task_id: &str,
    reason: &'static str,
    error: BrowserError,
    received: Option<u64>,
) {
    update_task(inner, task_id, true, |record| {
        if let Some(received) = received {
            record.received_bytes = received;
        }
        record.state = DownloadState::RestartRequired;
        record.restart_reason = Some(reason.to_owned());
        record.error = Some(error);
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.retry_restarts = false;
        record.can_cleanup = partial_present(record);
    });
}

pub(super) fn finalize_needs_source(
    inner: &Arc<Inner>,
    task_id: &str,
    error: BrowserError,
    received: Option<u64>,
) {
    update_task(inner, task_id, true, |record| {
        if let Some(received) = received {
            record.received_bytes = received;
        }
        record.state = DownloadState::NeedsSource;
        record.error = Some(error);
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.retry_restarts = false;
        record.can_cleanup = partial_present(record);
    });
}

/// Finalize the stop that interrupted a waiting/streaming worker: cancel
/// always wins over pause when both tokens are set.
pub(super) fn stop_finalize(inner: &Arc<Inner>, task_id: &str, control: &TaskControl) {
    if control.cancel.is_cancelled() {
        finalize_cancelled(inner, task_id);
    } else {
        finalize_paused(inner, task_id);
    }
}

fn report_progress(
    inner: &Arc<Inner>,
    task_id: &str,
    downloaded: u64,
    total: Option<u64>,
    rate: Option<(u64, u64)>,
    persist: bool,
) {
    let mut state = inner.lock_state();
    let payload = {
        let Some(entry) = state.task_mut(task_id) else {
            return;
        };
        let record = &mut entry.record;
        if record.state != DownloadState::Downloading {
            return;
        }
        record.received_bytes = downloaded;
        if total.is_some() {
            record.total_bytes = total;
        }
        if let Some((bytes_per_second, eta_seconds)) = rate {
            record.bytes_per_second = Some(bytes_per_second);
            record.eta_seconds = Some(eta_seconds);
        }
        super::state::touch(record);
        (record.to_task(), entry.owner_window.clone())
    };
    if persist {
        inner.persist_best_effort(&state);
    }
    inner.emit(
        DownloadDelta {
            task: Some(payload.0),
            ..Default::default()
        },
        Some(&payload.1),
    );
}

pub(super) enum StreamOutcome {
    Complete { downloaded: u64, actual_len: u64 },
    Paused,
    Cancelled,
    Failed { error: BrowserError, received: u64 },
}

/// Consume the response body, write to the partial and finalize completion
/// (entering `Verifying` then `verify_publish`) or pause/cancel/failure.
#[allow(clippy::too_many_arguments)]
pub(super) async fn stream_and_finish(
    inner: &Arc<Inner>,
    task_id: &str,
    control: &TaskControl,
    route: &ResolvedEgress,
    response: reqwest::Response,
    file: tokio::fs::File,
    initial: &TaskRecord,
    offset: u64,
    total: Option<u64>,
    segment: Option<u64>,
) {
    let Some(parent) = partial_parent(initial) else {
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
    let outcome = stream_body(
        inner,
        task_id,
        control,
        route,
        response,
        file,
        &initial.partial_path,
        &parent,
        offset,
        total,
        segment,
    )
    .await;
    match outcome {
        StreamOutcome::Complete {
            downloaded,
            actual_len,
        } => {
            let entered = update_task_if_running(inner, task_id, control, true, |record| {
                record.received_bytes = actual_len;
                record.total_bytes = record.total_bytes.or(Some(downloaded));
                record.state = DownloadState::Verifying;
                record.error = None;
                record.restart_reason = None;
                record.bytes_per_second = None;
                record.eta_seconds = None;
                record.publish_pending = false;
                record.can_cleanup = false;
            });
            if !entered {
                stop_finalize(inner, task_id, control);
                return;
            }
            super::verify::verify_publish(inner, task_id, None).await;
        }
        StreamOutcome::Paused => finalize_paused(inner, task_id),
        StreamOutcome::Cancelled => finalize_cancelled(inner, task_id),
        StreamOutcome::Failed { error, received } => {
            if control.stop_requested() {
                stop_finalize(inner, task_id, control);
            } else {
                finalize_failed(inner, task_id, error, Some(received), false, false);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn stream_body(
    inner: &Arc<Inner>,
    task_id: &str,
    control: &TaskControl,
    route: &ResolvedEgress,
    response: reqwest::Response,
    mut file: tokio::fs::File,
    partial: &Path,
    parent: &Path,
    offset: u64,
    total: Option<u64>,
    segment: Option<u64>,
) -> StreamOutcome {
    use tokio::io::AsyncWriteExt;
    let mut downloaded = offset;
    let mut last_emit = Instant::now();
    let mut last_emit_bytes = downloaded;
    let mut last_persist = Instant::now();
    let mut rate_anchor = Instant::now();
    let mut rate_bytes = downloaded;
    let mut terminal: Option<StreamOutcome> = None;
    let mut body = response.bytes_stream();
    loop {
        let next = tokio::select! {
            biased;
            _ = control.cancel.cancelled() => {
                terminal = Some(StreamOutcome::Cancelled);
                break;
            }
            _ = control.pause.cancelled() => {
                terminal = Some(StreamOutcome::Paused);
                break;
            }
            chunk = body.next() => chunk,
        };
        let Some(chunk) = next else {
            break;
        };
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => {
                terminal = Some(StreamOutcome::Failed {
                    error: http::map_transport_error(&error, route),
                    received: downloaded,
                });
                break;
            }
        };
        if chunk.is_empty() {
            continue;
        }
        let Some(next_len) = downloaded.checked_add(chunk.len() as u64) else {
            terminal = Some(StreamOutcome::Failed {
                error: BrowserError::new(ErrorCode::IntegrityFailed, true).detail("size-overflow"),
                received: downloaded,
            });
            break;
        };
        if total.is_some_and(|total| next_len > total)
            || segment.is_some_and(|segment| next_len - offset > segment)
        {
            terminal = Some(StreamOutcome::Failed {
                error: BrowserError::new(ErrorCode::IntegrityFailed, true)
                    .detail("response-too-long"),
                received: downloaded,
            });
            break;
        }
        if file.write_all(&chunk).await.is_err() {
            terminal = Some(StreamOutcome::Failed {
                error: BrowserError::new(ErrorCode::StorageFailed, true).detail("write"),
                received: downloaded,
            });
            break;
        }
        downloaded = next_len;
        let now = Instant::now();
        let due = now.duration_since(last_emit)
            >= Duration::from_millis(PROGRESS_INTERVAL_MS as u64)
            || downloaded.saturating_sub(last_emit_bytes) >= PROGRESS_CHUNK_BYTES
            || total == Some(downloaded)
            || segment.is_some_and(|segment| downloaded - offset == segment);
        if due {
            let elapsed = now.duration_since(rate_anchor).as_secs_f64();
            let rate = if elapsed >= 0.2 {
                let bytes = downloaded.saturating_sub(rate_bytes);
                let bps = ((bytes as f64 / elapsed).round() as u64).max(1);
                rate_anchor = now;
                rate_bytes = downloaded;
                let eta = match total {
                    Some(total) if total > downloaded => Some((total - downloaded) / bps),
                    Some(_) => Some(0),
                    None => None,
                };
                Some((bps, eta.unwrap_or(0)))
            } else {
                None
            };
            let persist =
                now.duration_since(last_persist) >= Duration::from_millis(PERSIST_INTERVAL_MS);
            if persist {
                last_persist = now;
            }
            report_progress(inner, task_id, downloaded, total, rate, persist);
            last_emit = now;
            last_emit_bytes = downloaded;
        }
    }
    drop(body);
    // Stop the network before waiting for disk work. Always flush/sync what was
    // written so pause/cancel confirmation reflects durable bytes.
    let mut sync_ok = file.flush().await.is_ok();
    if sync_ok {
        sync_ok = file.sync_all().await.is_ok();
    }
    drop(file);
    let actual_len = publish::inspect_partial(partial, parent, task_id)
        .ok()
        .filter(|inspection| inspection.exists)
        .map(|inspection| inspection.len)
        .unwrap_or(downloaded);
    match terminal {
        Some(StreamOutcome::Paused) => StreamOutcome::Paused,
        Some(StreamOutcome::Cancelled) => StreamOutcome::Cancelled,
        Some(StreamOutcome::Failed { error, .. }) => StreamOutcome::Failed {
            error,
            received: actual_len,
        },
        Some(StreamOutcome::Complete { .. }) | None => {
            if !sync_ok {
                StreamOutcome::Failed {
                    error: BrowserError::new(ErrorCode::StorageFailed, true).detail("sync"),
                    received: actual_len,
                }
            } else if actual_len != downloaded {
                StreamOutcome::Failed {
                    error: BrowserError::new(ErrorCode::IntegrityFailed, true)
                        .detail("length-mismatch"),
                    received: actual_len,
                }
            } else if segment.is_some_and(|segment| downloaded.saturating_sub(offset) != segment)
                || total.is_some_and(|total| downloaded != total)
            {
                StreamOutcome::Failed {
                    error: BrowserError::new(ErrorCode::IntegrityFailed, true).detail("short-read"),
                    received: actual_len,
                }
            } else {
                StreamOutcome::Complete {
                    downloaded,
                    actual_len,
                }
            }
        }
    }
}
