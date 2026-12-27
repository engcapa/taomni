//! Managed GET worker orchestration: route resolution, partial inspection,
//! Range/If-Range request, response planning, and pause/cancel coordination.
//! Streaming, verification and publication live in `stream`/`verify`.

use super::http::{self, RedirectGuard};
use super::plan::{
    self, AttemptInput, AttemptPlan, PlannedIdentity, RecordedIdentity, ResponseFacts,
};
use super::publish;
use super::state::{Inner, TaskControl, TaskRecord};
use super::stream::{
    finalize_failed, finalize_needs_source, finalize_restart, partial_parent, partial_present,
    stop_finalize, stream_and_finish, update_task, update_task_if_running,
};
use super::verify::run_local_publish;
use crate::browser::model::{
    BrowserError, DownloadDelta, DownloadState, DownloadTransport, ErrorCode,
};
use crate::browser::network::ResolvedEgress;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, IF_RANGE, RANGE};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const PAUSE_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkerMode {
    /// Resolve the current route and continue/resume the transfer.
    Normal,
    /// Partial is already verified; re-verify locally and publish without any
    /// network request (resume of a publish-pending task or retry after a
    /// publication conflict).
    LocalPublish,
    /// Explicit resume of a previously admitted native task. Only an
    /// authenticated journal plus a complete private body can be imported.
    ResumeEngine,
}

pub(crate) async fn run_worker(
    inner: Arc<Inner>,
    task_id: String,
    control: Arc<TaskControl>,
    mode: WorkerMode,
) {
    let (transport, host, engine_id) = inner
        .lock_state()
        .task(&task_id)
        .map(|v| {
            (
                v.record.transport,
                v.record.display_host.clone().unwrap_or_default(),
                v.record.engine_transfer_id.clone(),
            )
        })
        .unwrap_or_default();
    // Acquire the per-host slot first: six requests to one site must not
    // occupy all global slots while waiting for its own per-site limit.
    let _admission = if mode != WorkerMode::LocalPublish {
        let permit = tokio::select! {
            biased;
            _=control.cancel.cancelled()=>None,
            _=control.pause.cancelled()=>None,
            permits=inner.budget.admit(&host)=>Some(permits),
        };
        if permit.is_none() {
            inner.cancel_engine(engine_id.as_deref());
            stop_finalize(&inner, &task_id, &control);
            finish_worker(&inner, &task_id, &control);
            return;
        }
        permit
    } else {
        None
    };
    match (mode, transport) {
        (WorkerMode::LocalPublish, _) => run_local_publish(&inner, &task_id, &control).await,
        (WorkerMode::Normal | WorkerMode::ResumeEngine, DownloadTransport::EngineManaged) => {
            super::engine_transfer::run_engine(
                &inner,
                &task_id,
                &control,
                mode == WorkerMode::ResumeEngine,
            )
            .await
        }
        (WorkerMode::ResumeEngine, DownloadTransport::ManagedGet) => {
            finalize_needs_source(
                &inner,
                &task_id,
                BrowserError::policy_denied("native-transfer-required"),
                None,
            );
        }
        (WorkerMode::Normal, DownloadTransport::ManagedGet) => {
            run_normal(&inner, &task_id, &control).await
        }
    }
    finish_worker(&inner, &task_id, &control);
}

fn finish_worker(inner: &Arc<Inner>, task_id: &str, control: &Arc<TaskControl>) {
    let mut state = inner.lock_state();
    let payload = {
        let Some(entry) = state.task_mut(task_id) else {
            drop(state);
            inner.notify();
            return;
        };
        // If a newer attempt already owns the task (retry/resume raced with
        // this worker's final delta), this late finisher must not touch state
        // or clear the new control; it only wakes waiters.
        let is_current = entry
            .control
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, control));
        if !is_current {
            drop(state);
            inner.notify();
            return;
        }
        entry.control = None;
        if entry.record.state.is_active() && entry.record.state != DownloadState::Paused {
            // Safety net: a worker must never leave a task active unless it was
            // paused/cancelled/completed/failed explicitly.
            let target = if control.cancel.is_cancelled() {
                DownloadState::Cancelled
            } else if control.pause.is_cancelled() {
                DownloadState::Paused
            } else {
                DownloadState::Failed
            };
            let record = &mut entry.record;
            record.state = target;
            record.bytes_per_second = None;
            record.eta_seconds = None;
            record.publish_pending = false;
            if target == DownloadState::Failed {
                record.error =
                    Some(BrowserError::new(ErrorCode::Unavailable, true).detail("worker-stopped"));
            } else if target == DownloadState::Paused {
                record.error = None;
                record.restart_reason = None;
            }
            record.can_cleanup = target != DownloadState::Paused && partial_present(record);
            super::state::touch(record);
            Some((record.to_task(), entry.owner_window.clone()))
        } else {
            None
        }
    };
    if let Some((task, owner)) = payload {
        inner.persist_best_effort(&state);
        inner.emit(
            DownloadDelta {
                task: Some(task),
                ..Default::default()
            },
            Some(&owner),
        );
    }
    drop(state);
    inner.notify();
}

fn map_route_error(error: BrowserError) -> BrowserError {
    if error.code == ErrorCode::ProxyFailed {
        error
    } else {
        BrowserError::new(ErrorCode::ProxyFailed, true)
            .detail(error.detail_id.unwrap_or_else(|| "route".into()))
    }
}

fn recorded_identity(record: &TaskRecord) -> RecordedIdentity {
    RecordedIdentity {
        expected_total: record.expected_total,
        expected_sha256: record.expected_sha256.clone(),
        digest_source: record.digest_source.clone(),
        etag: record.etag.clone(),
        strong_etag: record.strong_etag.clone(),
        last_modified: record.last_modified.clone(),
        content_type: record.content_type.clone(),
        content_encoding: record.content_encoding.clone(),
    }
}

fn apply_identity(record: &mut TaskRecord, identity: &PlannedIdentity) {
    record.expected_total = identity.expected_total;
    record.expected_sha256 = identity.expected_sha256.clone();
    record.digest_source = identity.digest_source.clone();
    record.etag = identity.etag.clone();
    record.strong_etag = identity.strong_etag.clone();
    record.last_modified = identity.last_modified.clone();
    record.content_type = identity.content_type.clone();
    record.content_encoding = identity.content_encoding.clone();
    record.checksum_kind = if identity.expected_sha256.is_some() {
        Some("sha-256".into())
    } else {
        None
    };
}

pub(super) fn source_error(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::SourceChanged, true).detail(detail)
}

pub(super) fn storage_error(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::StorageFailed, true).detail(detail)
}

/// Final URL of the response after redirects, in the same normalized form as
/// `DownloadRequest.expected_final_url` (fragment removed).
fn response_final_url(response: &reqwest::Response) -> String {
    let mut url = response.url().clone();
    url.set_fragment(None);
    url.to_string()
}

/// Record the route label/version and the bytes already on disk at the start
/// of an attempt, emitting `Connecting` before the request is sent.
fn begin_attempt(
    inner: &Arc<Inner>,
    task_id: &str,
    control: &TaskControl,
    route: &ResolvedEgress,
    offset: u64,
) -> bool {
    update_task_if_running(inner, task_id, control, true, |record| {
        if !record.route_version.is_empty() && record.route_version != route.version {
            record.route_changed = true;
        }
        record.route = route.label.clone();
        record.route_version = route.version.clone();
        record.received_bytes = offset;
        record.state = DownloadState::Connecting;
        record.error = None;
        record.restart_reason = None;
        record.bytes_per_second = None;
        record.eta_seconds = None;
    })
}

async fn run_normal(inner: &Arc<Inner>, task_id: &str, control: &TaskControl) {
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
    // 1. Resolve the current egress route. Never fall back to direct.
    let route = match inner.proxy_route() {
        Ok(route) => route,
        Err(error) => {
            let error = map_route_error(error);
            update_task(inner, task_id, true, |record| {
                if record.route == "pending" {
                    record.route = "unavailable".into();
                }
                record.state = DownloadState::Failed;
                record.error = Some(error);
                record.bytes_per_second = None;
                record.eta_seconds = None;
                record.publish_pending = false;
                record.can_cleanup = partial_present(record);
            });
            return;
        }
    };
    if !initial.route_version.is_empty() && initial.route_version != route.version {
        // Egress changed after the picker/confirmation or while waiting for a
        // slot. Do not update the recorded route and do not make a request.
        update_task(inner, task_id, true, |record| {
            record.state = DownloadState::Paused;
            record.route_changed = true;
            record.error = Some(
                BrowserError::new(ErrorCode::ProxyFailed, true)
                    .detail("route-confirmation-required"),
            );
        });
        return;
    }
    // 2. Inspect the existing partial before building the request.
    let Some(parent) = partial_parent(&initial) else {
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
    let inspection = match publish::inspect_partial(&initial.partial_path, &parent, task_id) {
        Ok(inspection) => inspection,
        Err(error) => {
            finalize_failed(inner, task_id, error, None, false, false);
            return;
        }
    };
    let offset = inspection.len;
    if let Some(expected) = initial.expected_total {
        if offset > expected {
            finalize_restart(
                inner,
                task_id,
                "partial-too-large",
                BrowserError::new(ErrorCode::SourceChanged, true).detail("partial-too-large"),
                Some(offset),
            );
            return;
        }
    }
    if !begin_attempt(inner, task_id, control, &route, offset) {
        stop_finalize(inner, task_id, control);
        return;
    }
    // 3. Build the route-bound client and request.
    let (client, guard): (reqwest::Client, RedirectGuard) =
        match http::build_client(&route, initial.anonymous_probe) {
            Ok(client) => client,
            Err(error) => {
                finalize_failed(inner, task_id, error, Some(offset), false, false);
                return;
            }
        };
    let mut request = client.get(&initial.url).header(ACCEPT_ENCODING, "identity");
    if offset > 0 {
        request = request.header(RANGE, format!("bytes={offset}-"));
        if let Some(strong) = &initial.strong_etag {
            request = request.header(IF_RANGE, strong);
        }
    }
    // 4. Connect. Pause/cancel abort the pending request immediately.
    let response = tokio::select! {
        biased;
        _ = control.cancel.cancelled() => {
            stop_finalize(inner, task_id, control);
            return;
        }
        _ = control.pause.cancelled() => {
            stop_finalize(inner, task_id, control);
            return;
        }
        result = request.send() => result,
    };
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            if control.stop_requested() {
                stop_finalize(inner, task_id, control);
                return;
            }
            let mapped = http::map_transport_error(&error, &route);
            finalize_failed(inner, task_id, mapped, Some(offset), false, false);
            return;
        }
    };
    // 5. Validate the final response identity before writing anything. A
    // managed replay must end on the same final URL recorded from the native
    // response; any redirect (for example an expired session redirecting to a
    // login page) means the bytes no longer describe the same resource.
    let final_url_key = response_final_url(&response);
    if let Some(expected) = initial.expected_final_url.as_deref() {
        if final_url_key != expected
            || (initial.anonymous_probe
                && (response.status().is_redirection()
                    || response.headers().contains_key(reqwest::header::SET_COOKIE)))
        {
            finalize_needs_source(
                inner,
                task_id,
                source_error("final-url-changed"),
                Some(offset),
            );
            return;
        }
    }
    let status = response.status().as_u16();
    let headers = http::read_headers(response.headers());
    let content_range = response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let content_length = http::content_length(response.headers());
    let redirect_reason = if (300..400).contains(&status) {
        guard.take_reason()
    } else {
        None
    };
    let facts = ResponseFacts {
        status,
        content_length,
        content_range: content_range.as_deref(),
        headers: &headers,
        redirect_reason,
    };
    let plan = plan::plan_attempt(
        &AttemptInput {
            resume_offset: offset,
            offer_total: initial.offer_total,
            recorded: &recorded_identity(&initial),
        },
        &facts,
    );
    if control.stop_requested() {
        stop_finalize(inner, task_id, control);
        return;
    }
    match plan {
        AttemptPlan::RestartRequired { reason, error } => {
            finalize_restart(inner, task_id, reason, error, Some(offset));
        }
        AttemptPlan::Failed { error } => {
            finalize_failed(inner, task_id, error, Some(offset), false, false);
        }
        AttemptPlan::NeedsSource { error } => {
            finalize_needs_source(inner, task_id, error, Some(offset));
        }
        AttemptPlan::Fresh {
            total,
            segment,
            restarted,
            identity,
        } => {
            if control.stop_requested() {
                stop_finalize(inner, task_id, control);
                return;
            }
            let file = match super::private_parts::open(&inner.paths, &initial, &parent, None) {
                Ok(file) => file,
                Err(error) => {
                    finalize_failed(inner, task_id, error, None, false, false);
                    return;
                }
            };
            let emitted = update_task_if_running(inner, task_id, control, true, |record| {
                apply_identity(record, &identity);
                if record.expected_final_url.is_none() {
                    record.expected_final_url = Some(final_url_key.clone());
                }
                record.expected_total = identity.expected_total;
                record.offer_total = None;
                record.total_bytes = total;
                record.received_bytes = 0;
                record.actual_sha256 = None;
                // A full 200 to a Range request marks the restart. Never clear
                // a restart fact already set by an explicit whole-file Retry:
                // the retried request starts at byte zero, so `restarted` is
                // false here while the task-level fact stays true until the
                // download completes (and survives panel/app reopen).
                record.restarted |= restarted;
                record.state = DownloadState::Downloading;
                record.error = None;
                record.restart_reason = None;
                record.bytes_per_second = None;
                record.eta_seconds = None;
                record.publish_pending = false;
                record.retry_restarts = false;
                record.can_cleanup = false;
            });
            if !emitted {
                stop_finalize(inner, task_id, control);
                return;
            }
            stream_and_finish(
                inner, task_id, control, &route, response, file, &initial, 0, total, segment,
            )
            .await;
        }
        AttemptPlan::Append {
            offset: append_offset,
            total,
            segment,
            identity,
        } => {
            if control.stop_requested() {
                stop_finalize(inner, task_id, control);
                return;
            }
            let file = match super::private_parts::open(
                &inner.paths,
                &initial,
                &parent,
                Some(append_offset),
            ) {
                Ok(file) => file,
                Err(error) => {
                    finalize_failed(inner, task_id, error, None, false, false);
                    return;
                }
            };
            let emitted = update_task_if_running(inner, task_id, control, true, |record| {
                apply_identity(record, &identity);
                if record.expected_final_url.is_none() {
                    record.expected_final_url = Some(final_url_key.clone());
                }
                record.expected_total = Some(total);
                record.offer_total = None;
                record.total_bytes = Some(total);
                record.received_bytes = append_offset;
                record.state = DownloadState::Downloading;
                record.error = None;
                record.restart_reason = None;
                record.bytes_per_second = None;
                record.eta_seconds = None;
                record.publish_pending = false;
                record.retry_restarts = false;
                record.can_cleanup = false;
            });
            if !emitted {
                stop_finalize(inner, task_id, control);
                return;
            }
            stream_and_finish(
                inner,
                task_id,
                control,
                &route,
                response,
                file,
                &initial,
                append_offset,
                Some(total),
                Some(segment),
            )
            .await;
        }
        AttemptPlan::VerifyExisting {
            total,
            expected_sha256,
            identity,
        } => {
            // 416 with a complete partial: verification is decided by digest.
            let entered = update_task_if_running(inner, task_id, control, true, |record| {
                apply_identity(record, &identity);
                record.expected_total = Some(total);
                record.offer_total = None;
                record.total_bytes = Some(total);
                record.received_bytes = total;
                record.state = DownloadState::Verifying;
                record.error = None;
                record.restart_reason = None;
                record.bytes_per_second = None;
                record.eta_seconds = None;
                record.publish_pending = false;
                record.retry_restarts = false;
                record.can_cleanup = false;
            });
            if !entered {
                stop_finalize(inner, task_id, control);
                return;
            }
            if expected_sha256.is_none() {
                finalize_restart(
                    inner,
                    task_id,
                    "digest-unavailable",
                    BrowserError::new(ErrorCode::IntegrityFailed, true)
                        .detail("digest-unavailable"),
                    Some(total),
                );
                return;
            }
            super::verify::verify_publish(inner, task_id, None).await;
        }
    }
}

/// Pause all active tasks and wait until their workers acknowledge, then make
/// sure the journal reflects the paused state. Used by `prepare_exit`,
/// `on_network_changed` and `shutdown`. Already-paused tasks only get
/// `routeChanged` marked (when requested) and never resume automatically.
pub(crate) fn pause_all_active(inner: &Arc<Inner>, mark_route_changed: bool) {
    let mut pending: Vec<(String, Option<CancellationToken>)> = Vec::new();
    {
        let mut state = inner.lock_state();
        let mut deltas: Vec<(DownloadDelta, String)> = Vec::new();
        for entry in state.tasks.iter_mut() {
            let id = entry.record.id.clone();
            match entry.record.state {
                DownloadState::Connecting | DownloadState::Downloading => {
                    entry.record.state = DownloadState::Pausing;
                    if mark_route_changed {
                        entry.record.route_changed = true;
                    }
                    super::state::touch(&mut entry.record);
                    deltas.push((
                        DownloadDelta {
                            task: Some(entry.record.to_task()),
                            ..Default::default()
                        },
                        entry.owner_window.clone(),
                    ));
                    let pause = entry.control.as_ref().map(|control| control.pause.clone());
                    // Cancel under the state lock (see `pause`).
                    if let Some(token) = &pause {
                        token.cancel();
                    }
                    pending.push((id, pause));
                }
                DownloadState::Pausing => {
                    if mark_route_changed && !entry.record.route_changed {
                        entry.record.route_changed = true;
                        super::state::touch(&mut entry.record);
                        deltas.push((
                            DownloadDelta {
                                task: Some(entry.record.to_task()),
                                ..Default::default()
                            },
                            entry.owner_window.clone(),
                        ));
                    }
                    let pause = entry.control.as_ref().map(|control| control.pause.clone());
                    if let Some(token) = &pause {
                        token.cancel();
                    }
                    pending.push((id, pause));
                }
                DownloadState::Paused => {
                    if mark_route_changed && !entry.record.route_changed {
                        entry.record.route_changed = true;
                        super::state::touch(&mut entry.record);
                        deltas.push((
                            DownloadDelta {
                                task: Some(entry.record.to_task()),
                                ..Default::default()
                            },
                            entry.owner_window.clone(),
                        ));
                    }
                }
                _ => {}
            }
        }
        if !deltas.is_empty() {
            inner.persist_best_effort(&state);
        }
        for (delta, owner) in deltas {
            inner.emit(delta, Some(&owner));
        }
    }
    for (_, pause) in &pending {
        if let Some(token) = pause {
            token.cancel();
        }
    }
    for (id, _) in &pending {
        let _ = inner.wait_until_settled(id, PAUSE_TIMEOUT);
    }
    let _ = inner.wait_for_verifying(Duration::from_secs(30));
}
