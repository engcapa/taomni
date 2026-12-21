//! Download interception for the profile WebContext (design §7, R08).
//!
//! Every WebKit download is initially pointed at an app-private temp file
//! (`<data>/browser/private/downloads/engine/<transfer-id>.part`) so the engine
//! can never write into its default Downloads directory before Core has chosen
//! a destination. The handler then classifies the native response:
//!
//! - replay-safe anonymous public `GET` → the engine transfer is cancelled and
//!   removed, and `DownloadRequested { transport: ManagedGet }` lets Core
//!   replay it with its independent client (identity is re-checked there:
//!   final URL, MIME type, validators, length and digest).
//! - authenticated / redirected / one-time / unknown-method / non-GET →
//!   the engine keeps its only request and captures the body into the private
//!   temp; `DownloadRequested { transport: EngineManaged }` carries the opaque
//!   transfer id, final URL, status and response metadata. Core never issues a
//!   second request for these bytes.
//! - auth failures (`401`/`403`), error statuses and login-page redirects →
//!   `DownloadRejected` (notice only; no offer, task or artifact).
//!
//! WebKitGTK may add cookies outside the exposed request headers, so a
//! candidate anonymous GET is only accepted after the profile CookieManager
//! confirms no cookie applies to the request URL; any probe error routes to
//! `EngineManaged` (conservative). Cookie and header values are never stored,
//! logged or emitted.

use super::super::super::decide;
use super::super::super::navigation::ViewOrigin;
use super::super::PlatformDriver;
use super::super::PlatformInner;
use super::super::run_on_main;
use super::super::state::{self, emit_view_event};
use crate::browser::download::classify::{self, InterceptionDecision, InterceptionFacts};
use crate::browser::download::engine;
use crate::browser::driver::DriverEvent;
use crate::browser::model::{
    BrowserError, DownloadTransport, EngineDownloadState, EngineDownloadStatus,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use webkit2gtk::glib;
use webkit2gtk::glib::ControlFlow;
use webkit2gtk::glib::object::ObjectType;
use webkit2gtk::*;

/// Maximum time to wait for the final (non-3xx) native response before
/// rejecting: a download whose response identity cannot be read is not offered.
const RESPONSE_WAIT: Duration = Duration::from_millis(5000);
/// Maximum time to wait for the CookieManager probe; on timeout the transfer
/// is conservatively treated as engine-managed.
const COOKIE_WAIT: Duration = Duration::from_millis(1500);
const POLL_INTERVAL: Duration = Duration::from_millis(25);

thread_local! {
    /// Engine-managed captures keyed by opaque transfer id. Main-thread only;
    /// holds the WebKit `Download` handle so Core can query progress and abort
    /// from any thread through the `PlatformDriver` engine methods.
    static ENGINE_DOWNLOADS: RefCell<HashMap<String, EngineEntry>> = RefCell::new(HashMap::new());
    /// Unaccepted download probes whose originating view/epoch must remain
    /// valid until the first offer/rejection decision.
    static PENDING_PROBES: RefCell<Vec<std::rc::Weak<RefCell<ProbeState>>>> =
        RefCell::new(Vec::new());
}

struct EngineEntry {
    download: Option<Download>,
    state: EngineDownloadState,
    received_bytes: u64,
    total_bytes: Option<u64>,
    failure: Option<String>,
    temp_path: std::path::PathBuf,
}

fn unknown_status() -> EngineDownloadStatus {
    EngineDownloadStatus {
        state: EngineDownloadState::Unknown,
        received_bytes: 0,
        total_bytes: None,
        failure: None,
    }
}

fn registry_insert(transfer_id: String, entry: EngineEntry) {
    ENGINE_DOWNLOADS.with(|cell| {
        cell.borrow_mut().insert(transfer_id, entry);
    });
}

fn registry_with(transfer_id: &str, update: impl FnOnce(&mut EngineEntry)) {
    ENGINE_DOWNLOADS.with(|cell| {
        if let Some(entry) = cell.borrow_mut().get_mut(transfer_id) {
            update(entry);
        }
    });
}

fn registry_state(transfer_id: &str) -> Option<EngineDownloadState> {
    ENGINE_DOWNLOADS.with(|cell| cell.borrow().get(transfer_id).map(|entry| entry.state))
}

fn registry_status(transfer_id: &str) -> EngineDownloadStatus {
    ENGINE_DOWNLOADS.with(|cell| match cell.borrow().get(transfer_id) {
        Some(entry) => EngineDownloadStatus {
            state: entry.state,
            received_bytes: entry.received_bytes,
            total_bytes: entry.total_bytes,
            failure: entry.failure.clone(),
        },
        None => unknown_status(),
    })
}

/// Abort an engine capture (if present) and remove its private temp file.
fn registry_cancel(transfer_id: &str) -> bool {
    let removed = ENGINE_DOWNLOADS.with(|cell| cell.borrow_mut().remove(transfer_id));
    if let Some(entry) = removed {
        if let Some(download) = entry.download {
            download.cancel();
        }
        let _ = std::fs::remove_file(&entry.temp_path);
        true
    } else {
        false
    }
}

fn classify_engine_failure(error: &glib::Error) -> &'static str {
    let text = error.message().to_ascii_lowercase();
    if text.contains("cancel") {
        "cancelled"
    } else if text.contains("storage")
        || text.contains("write")
        || text.contains("disk")
        || text.contains("file")
    {
        "storage"
    } else if text.contains("network")
        || text.contains("connect")
        || text.contains("resolve")
        || text.contains("tls")
        || text.contains("proxy")
        || text.contains("timeout")
        || text.contains("http")
    {
        "network"
    } else {
        "engine"
    }
}

fn connect_engine_signals(download: &Download, transfer_id: &str, temp_text: &str) {
    let id = transfer_id.to_string();
    download.connect_received_data(move |download, _length| {
        let received = download.received_data_length();
        registry_with(&id, |entry| {
            if entry.state == EngineDownloadState::Running {
                entry.received_bytes = received;
            }
        });
    });
    let id = transfer_id.to_string();
    download.connect_finished(move |download| {
        let received = download.received_data_length();
        registry_with(&id, |entry| {
            entry.received_bytes = received;
            entry.state = EngineDownloadState::Finished;
            entry.download = None;
        });
    });
    let id = transfer_id.to_string();
    download.connect_failed(move |_download, error| {
        let detail = classify_engine_failure(error);
        registry_with(&id, |entry| {
            entry.state = EngineDownloadState::Failed;
            entry.failure = Some(detail.to_string());
            entry.download = None;
        });
    });
    let dest = temp_text.to_string();
    download.connect_decide_destination(move |download, _suggested| {
        download.set_destination(&dest);
        true
    });
}

// ---------------------------------------------------------------------------
// Interception setup and response classification
// ---------------------------------------------------------------------------

/// Connect `download-started` on the profile context.
pub(crate) fn connect_download_handler(context: &WebContext, inner: &Arc<PlatformInner>) {
    let inner = inner.clone();
    context.connect_download_started(move |context, download| {
        handle_download_started(&inner, context, download);
    });
}

fn resolve_origin(inner: &Arc<PlatformInner>, download: &Download) -> Option<(String, ViewOrigin)> {
    let pointer = download.web_view()?.as_ptr() as usize;
    state::with_state(inner.id, |state| {
        state.views.iter().find_map(|(tab_id, entry)| {
            if entry.view.as_ptr() as usize != pointer || entry.retired.get() {
                return None;
            }
            let runtime = entry.runtime();
            if runtime.crashed || runtime.document_guard.quarantined() {
                return None;
            }
            if runtime.active_epoch != Some(runtime.view_epoch) {
                return None;
            }
            Some((
                tab_id.clone(),
                ViewOrigin::new(runtime.view_id, runtime.view_epoch, None),
            ))
        })
    })
}

/// WebKitGTK exposes no per-navigation identifier. Linux intake therefore
/// binds the exact logical view instance, Core epoch and current top-level
/// active document epoch; a same-view page navigation that reuses the same
/// Core epoch cannot be distinguished natively (recorded limitation).
fn origin_valid(inner: &Arc<PlatformInner>, tab_id: &str, origin: &ViewOrigin) -> bool {
    state::with_state(inner.id, |state| {
        let Some(entry) = state.views.get(tab_id) else {
            return false;
        };
        if entry.retired.get() {
            return false;
        }
        let runtime = entry.runtime();
        let live = !runtime.crashed
            && !runtime.document_guard.quarantined()
            && runtime.active_epoch == Some(runtime.view_epoch);
        origin.matches(Some(runtime.view_id), live, Some(runtime.view_epoch), None)
    })
}

fn request_has_credentials(request: Option<&URIRequest>) -> bool {
    let Some(request) = request else {
        return false;
    };
    let Some(headers) = request.http_headers() else {
        return false;
    };
    ["Cookie", "Authorization", "Proxy-Authorization"]
        .iter()
        .any(|name| headers.one(name).is_some())
}

/// Response metadata read from the native `URIResponse` once the final
/// (non-redirect) response is available. No cookie/header values are retained
/// beyond the metadata fields Core needs for identity and the offer.
struct ResponseMeta {
    final_url: Option<String>,
    status: Option<u16>,
    mime: Option<String>,
    suggested_name: Option<String>,
    size: Option<u64>,
    etag: Option<String>,
    last_modified: Option<String>,
    digest_sha256: Option<String>,
    has_content_disposition: bool,
    response_sets_cookie: bool,
}

fn read_response_meta(download: &Download) -> Option<ResponseMeta> {
    let response = download.response()?;
    let raw_status = response.status_code();
    if raw_status == 0 {
        return None;
    }
    let status = u16::try_from(raw_status).ok();
    if status.is_some_and(|value| (300..=399).contains(&value)) {
        // Redirect still being followed by the engine; wait for the final
        // response before classifying identity.
        return None;
    }
    let headers = response.http_headers();
    let header = |name: &str| -> Option<String> {
        headers
            .as_ref()
            .and_then(|headers| headers.one(name))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    let content_type = header("Content-Type").or_else(|| {
        response
            .mime_type()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    });
    let content_length =
        header("Content-Length").and_then(|value| decide::parse_content_length(Some(&value)));
    let size = content_length.or_else(|| {
        let length = response.content_length();
        (length > 0).then_some(length)
    });
    let digest_sha256 = header("Digest")
        .as_deref()
        .and_then(decide::parse_digest_sha256)
        .or_else(|| {
            header("Content-Digest")
                .as_deref()
                .and_then(decide::parse_digest_sha256)
        })
        .or_else(|| {
            header("Repr-Digest")
                .as_deref()
                .and_then(decide::parse_digest_sha256)
        });
    let final_url = response
        .uri()
        .map(|value| value.to_string())
        .filter(|value| !value.trim().is_empty());
    Some(ResponseMeta {
        final_url,
        status,
        mime: content_type,
        suggested_name: response
            .suggested_filename()
            .map(|value| value.to_string())
            .filter(|value| !value.trim().is_empty()),
        size,
        etag: header("ETag"),
        last_modified: header("Last-Modified"),
        digest_sha256,
        has_content_disposition: header("Content-Disposition").is_some(),
        response_sets_cookie: header("Set-Cookie").is_some(),
    })
}

struct ProbeState {
    inner: Arc<PlatformInner>,
    download: Download,
    transfer_id: String,
    tab_id: String,
    origin: ViewOrigin,
    request_url: String,
    method: Option<String>,
    request_has_credentials: bool,
    cookie_manager: Option<CookieManager>,
    /// `Some(true)` when cookies apply (or the probe failed conservatively).
    cookies: Option<bool>,
    cookie_probe_sent: bool,
    decided: bool,
    started: Instant,
}

fn handle_download_started(inner: &Arc<PlatformInner>, context: &WebContext, download: &Download) {
    // Bind to the actual initiating native view/epoch before creating a temp
    // capture or any event. Missing/retired/quarantined views fail closed.
    let Some((tab_id, origin)) = resolve_origin(inner, download) else {
        download.cancel();
        return;
    };
    // Never let the engine write into its default Downloads directory: point
    // it at an app-private temp file before any decision is made.
    let transfer_id = uuid::Uuid::new_v4().to_string();
    let temp_path = match engine::prepare_engine_temp(&inner.paths, &transfer_id) {
        Ok(path) => path,
        Err(_) => {
            download.cancel();
            let request = download.request();
            let raw = request
                .as_ref()
                .and_then(|request| request.uri())
                .map(|value| value.to_string())
                .unwrap_or_default();
            if let Ok(url) = decide::validate_target_url(&raw) {
                emit_view_event(
                    inner,
                    origin.epoch,
                    DriverEvent::DownloadRejected {
                        tab_id,
                        url,
                        reason: "engine-unavailable".into(),
                    },
                );
            }
            return;
        }
    };
    let temp_text = temp_path.to_string_lossy().into_owned();
    registry_insert(
        transfer_id.clone(),
        EngineEntry {
            download: Some(download.clone()),
            state: EngineDownloadState::Running,
            received_bytes: 0,
            total_bytes: read_response_meta(download).and_then(|meta| meta.size),
            failure: None,
            temp_path: temp_path.clone(),
        },
    );
    connect_engine_signals(download, &transfer_id, &temp_text);
    download.set_allow_overwrite(true);
    download.set_destination(&temp_text);

    let request = download.request();
    let raw_uri = request
        .as_ref()
        .and_then(|request| request.uri())
        .map(|value| value.to_string())
        .unwrap_or_default();
    let Ok(request_url) = decide::validate_target_url(&raw_uri) else {
        // Only validated HTTP(S) non-reserved targets are offered. The engine
        // was already redirected to the private temp, so nothing user-visible
        // can be written by this probe.
        registry_cancel(&transfer_id);
        if origin_valid(inner, &tab_id, &origin) {
            emit_view_event(
                inner,
                origin.epoch,
                DriverEvent::PermissionDenied {
                    tab_id,
                    kind: "download".into(),
                },
            );
        }
        return;
    };
    let method = request
        .as_ref()
        .and_then(|request| request.http_method())
        .map(|value| value.to_string())
        .filter(|value| !value.trim().is_empty());
    let pending = Rc::new(RefCell::new(ProbeState {
        inner: Arc::clone(inner),
        download: download.clone(),
        transfer_id,
        tab_id,
        origin,
        request_url,
        method,
        request_has_credentials: request_has_credentials(request.as_ref()),
        cookie_manager: context.cookie_manager(),
        cookies: None,
        cookie_probe_sent: false,
        decided: false,
        started: Instant::now(),
    }));
    PENDING_PROBES.with(|probes| {
        let mut probes = probes.borrow_mut();
        probes.retain(|probe| probe.strong_count() > 0);
        probes.push(Rc::downgrade(&pending));
    });
    let first = Rc::clone(&pending);
    if tick_probe(&first) == ControlFlow::Break {
        return;
    }
    let tick = Rc::clone(&pending);
    let _source = glib::timeout_add_local(POLL_INTERVAL, move || tick_probe(&tick));
}

fn tick_probe(pending: &Rc<RefCell<ProbeState>>) -> ControlFlow {
    let (
        meta,
        request_url,
        method,
        has_credentials,
        cookie_manager,
        cookies,
        probe_sent,
        elapsed,
        decided,
    ) = {
        let state = pending.borrow();
        (
            read_response_meta(&state.download),
            state.request_url.clone(),
            state.method.clone(),
            state.request_has_credentials,
            state.cookie_manager.clone(),
            state.cookies,
            state.cookie_probe_sent,
            state.started.elapsed(),
            state.decided,
        )
    };
    if decided {
        return ControlFlow::Break;
    }
    let stale_transfer = {
        let state = pending.borrow();
        if origin_valid(&state.inner, &state.tab_id, &state.origin) {
            None
        } else {
            Some(state.transfer_id.clone())
        }
    };
    if let Some(transfer_id) = stale_transfer {
        pending.borrow_mut().decided = true;
        registry_cancel(&transfer_id);
        return ControlFlow::Break;
    }
    if let Some(meta) = meta {
        let facts = InterceptionFacts {
            method: method.clone(),
            request_url: request_url.clone(),
            final_url: meta.final_url.clone(),
            status: meta.status,
            content_type: meta.mime.clone(),
            request_has_credentials: has_credentials,
            response_sets_cookie: meta.response_sets_cookie,
            has_content_disposition: meta.has_content_disposition,
        };
        let site_cookies = if probe_sent {
            Some(cookies.unwrap_or(true))
        } else {
            None
        };
        match classify::classify_interception(&facts, site_cookies) {
            InterceptionDecision::ProbeCookies => {
                if let Some(has_cookies) = cookies {
                    // Probe result arrived between ticks; classify again.
                    let decision = classify::classify_interception(&facts, Some(has_cookies));
                    act_on_decision(pending, &meta, decision);
                    return ControlFlow::Break;
                }
                if elapsed >= COOKIE_WAIT {
                    // Conservative: a probe that cannot prove anonymity keeps
                    // the native engine as the single transfer owner.
                    act_on_decision(
                        pending,
                        &meta,
                        InterceptionDecision::EngineManaged {
                            reason: "cookie-probe-failed",
                        },
                    );
                    return ControlFlow::Break;
                }
                if !probe_sent {
                    match &cookie_manager {
                        Some(manager) => {
                            pending.borrow_mut().cookie_probe_sent = true;
                            let manager = manager.clone();
                            let probe = Rc::clone(pending);
                            let probe_url = request_url.clone();
                            manager.cookies(
                                &probe_url,
                                None::<&webkit2gtk::gio::Cancellable>,
                                move |result| {
                                    let has = match result {
                                        Ok(list) => !list.is_empty(),
                                        Err(_) => true,
                                    };
                                    if let Ok(mut state) = probe.try_borrow_mut() {
                                        state.cookies = Some(has);
                                    }
                                },
                            );
                        }
                        None => {
                            act_on_decision(
                                pending,
                                &meta,
                                InterceptionDecision::EngineManaged {
                                    reason: "cookie-probe-unavailable",
                                },
                            );
                            return ControlFlow::Break;
                        }
                    }
                }
                return ControlFlow::Continue;
            }
            decision => {
                act_on_decision(pending, &meta, decision);
                return ControlFlow::Break;
            }
        }
    }
    // No final response yet: abort/reject on engine failure or timeout. A 3xx
    // response with no reachable target must never become an offer.
    let state = registry_state(&pending.borrow().transfer_id);
    let engine_gone = matches!(
        state,
        None | Some(EngineDownloadState::Failed) | Some(EngineDownloadState::Cancelled)
    );
    if engine_gone || elapsed >= RESPONSE_WAIT {
        reject_pending(pending, "unsupported-response");
        return ControlFlow::Break;
    }
    ControlFlow::Continue
}

fn act_on_decision(
    pending: &Rc<RefCell<ProbeState>>,
    meta: &ResponseMeta,
    decision: InterceptionDecision,
) {
    let (inner, transfer_id, tab_id, origin, request_url, method) = {
        let mut state = pending.borrow_mut();
        if state.decided {
            return;
        }
        state.decided = true;
        (
            Arc::clone(&state.inner),
            state.transfer_id.clone(),
            state.tab_id.clone(),
            state.origin.clone(),
            state.request_url.clone(),
            state.method.clone(),
        )
    };
    if !origin_valid(&inner, &tab_id, &origin) {
        registry_cancel(&transfer_id);
        return;
    }
    match decision {
        InterceptionDecision::ManagedGet => {
            // The engine transfer is stopped and its private temp removed
            // before Core's independent client re-issues the GET.
            registry_cancel(&transfer_id);
            emit_view_event(
                &inner,
                origin.epoch,
                DriverEvent::DownloadRequested {
                    tab_id,
                    url: request_url.clone(),
                    method: "GET".into(),
                    suggested_name: decide::download_file_name(
                        meta.suggested_name.as_deref(),
                        &request_url,
                    ),
                    size: meta.size,
                    mime: meta.mime.clone(),
                    etag: meta.etag.clone(),
                    last_modified: meta.last_modified.clone(),
                    digest_sha256: meta.digest_sha256.clone(),
                    transport: DownloadTransport::ManagedGet,
                    // Classification proved there was no redirect.
                    final_url: Some(request_url),
                    status: meta.status,
                    engine_transfer_id: None,
                },
            );
        }
        InterceptionDecision::EngineManaged { .. } => {
            // Keep the engine request running into the private temp; emit the
            // opaque capture for Core's offer. The method is recorded as
            // observed (`UNKNOWN` when absent) and is never rewritten.
            emit_view_event(
                &inner,
                origin.epoch,
                DriverEvent::DownloadRequested {
                    tab_id,
                    url: request_url.clone(),
                    method: method.unwrap_or_else(|| "UNKNOWN".into()),
                    suggested_name: decide::download_file_name(
                        meta.suggested_name.as_deref(),
                        &request_url,
                    ),
                    size: meta.size,
                    mime: meta.mime.clone(),
                    etag: meta.etag.clone(),
                    last_modified: meta.last_modified.clone(),
                    digest_sha256: meta.digest_sha256.clone(),
                    transport: DownloadTransport::EngineManaged,
                    final_url: meta.final_url.clone(),
                    status: meta.status,
                    engine_transfer_id: Some(transfer_id),
                },
            );
        }
        InterceptionDecision::Reject { reason } => {
            registry_cancel(&transfer_id);
            emit_view_event(
                &inner,
                origin.epoch,
                DriverEvent::DownloadRejected {
                    tab_id,
                    url: request_url,
                    reason: reason.to_string(),
                },
            );
        }
        InterceptionDecision::ProbeCookies => {
            // Caller never passes ProbeCookies here.
            registry_cancel(&transfer_id);
        }
    }
}

fn reject_pending(pending: &Rc<RefCell<ProbeState>>, reason: &'static str) {
    let (inner, transfer_id, tab_id, origin, request_url) = {
        let mut state = pending.borrow_mut();
        if state.decided {
            return;
        }
        state.decided = true;
        (
            Arc::clone(&state.inner),
            state.transfer_id.clone(),
            state.tab_id.clone(),
            state.origin.clone(),
            state.request_url.clone(),
        )
    };
    registry_cancel(&transfer_id);
    if origin_valid(&inner, &tab_id, &origin) {
        emit_view_event(
            &inner,
            origin.epoch,
            DriverEvent::DownloadRejected {
                tab_id,
                url: request_url,
                reason: reason.to_string(),
            },
        );
    }
}

/// Cancel all unaccepted pending probes (network block / teardown) and remove
/// their private temps. Established accepted engine captures are not touched.
pub(crate) fn cancel_pending_downloads() {
    let probes: Vec<Rc<RefCell<ProbeState>>> = PENDING_PROBES.with(|probes| {
        probes
            .borrow_mut()
            .drain(..)
            .filter_map(|probe| probe.upgrade())
            .collect()
    });
    for probe in probes {
        let transfer_id = {
            let mut state = probe.borrow_mut();
            if state.decided {
                None
            } else {
                state.decided = true;
                Some(state.transfer_id.clone())
            }
        };
        if let Some(transfer_id) = transfer_id {
            registry_cancel(&transfer_id);
        }
    }
}

// ---------------------------------------------------------------------------
// Driver-facing engine capture queries/abort (called from Core worker threads)
// ---------------------------------------------------------------------------

impl PlatformDriver {
    /// Snapshot one engine-managed capture. Unknown ids report `Unknown`.
    pub fn engine_download_status(
        &self,
        transfer_id: &str,
    ) -> Result<EngineDownloadStatus, BrowserError> {
        if !engine::valid_transfer_id(transfer_id) {
            return Ok(unknown_status());
        }
        let Ok(app) = self.app() else {
            return Ok(unknown_status());
        };
        let id = transfer_id.to_string();
        run_on_main(&app, move || registry_status(&id))
    }

    /// Abort an engine-managed capture and remove its private temp file.
    /// Idempotent for unknown ids.
    pub fn cancel_engine_download(&self, transfer_id: &str) -> Result<(), BrowserError> {
        if !engine::valid_transfer_id(transfer_id) {
            return Ok(());
        }
        if let Ok(app) = self.app() {
            let id = transfer_id.to_string();
            let _ = run_on_main(&app, move || registry_cancel(&id));
        }
        // Also remove a leftover temp when no live entry/GTK loop exists (for
        // example a failed startup or an id recovered before registration).
        engine::discard_engine_temp(&self.inner.paths, transfer_id);
        Ok(())
    }
}
