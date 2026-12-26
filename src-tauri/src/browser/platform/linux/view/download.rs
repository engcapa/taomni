//! Download interception for the profile WebContext (design §7, R08).
//!
//! Every WebKit download is initially pointed at an app-private temp file
//! (`<data>/browser/private/downloads/engine/<transfer-id>.part`) so the engine
//! can never write into its default Downloads directory before Core has chosen
//! a destination. The handler then classifies the native response:
//!
//! - No complete redirect-chain evidence is exposed by this intake; even
//!   equal original/final URLs do not prove that an anonymous GET can be
//!   replayed. Save the original native response only.
//! - Auth failures, error statuses, invalid URLs and login-page responses
//!   reject before an offer. No speculative cookie probe or re-request.
//! - The response-polling path retains and revalidates the physical view lease.

use super::super::super::decide;
use super::super::super::navigation::ViewOrigin;
use super::super::PlatformDriver;
use super::super::PlatformInner;
use super::super::run_on_main;
use super::super::state;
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
    admitted: bool,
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

fn connect_engine_signals(download: &Download, transfer_id: &str) {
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
    // WebKitGTK 2.40+: a handled decision without a destination suspends
    // this native response until accept or cancel. Never use Downloads.
    download.connect_decide_destination(|_, _| true);
}

// ---------------------------------------------------------------------------
// Interception setup and response classification
// ---------------------------------------------------------------------------

/// Connect `download-started` on the profile context.
pub(crate) fn connect_download_handler(context: &WebContext, inner: &Arc<PlatformInner>) {
    let inner = inner.clone();
    context.connect_download_started(move |_context, download| {
        handle_download_started(&inner, download);
    });
}

fn resolve_origin(inner: &Arc<PlatformInner>, download: &Download) -> Option<(String, ViewOrigin)> {
    view_origin(inner, &download.web_view()?)
}

pub(super) fn view_origin(
    inner: &Arc<PlatformInner>,
    view: &WebView,
) -> Option<(String, ViewOrigin)> {
    let pointer = view.as_ptr() as usize;
    let route = inner.download_route_key()?;
    state::with_state(inner.id, |state| {
        if state.network_blocked {
            return None;
        }
        state.views.iter().find_map(|(tab_id, entry)| {
            if entry.view.as_ptr() as usize != pointer || entry.retired.get() {
                return None;
            }
            let runtime = entry.runtime();
            if runtime.crashed || runtime.document_guard.quarantined() {
                return None;
            }
            let binding = runtime.document_guard.download_binding()?;
            binding
                .matches(inner.id, tab_id, &runtime.window_label, &route)
                .then(|| (tab_id.clone(), ViewOrigin::download(binding)))
        })
    })
}

pub(super) fn origin_valid(inner: &Arc<PlatformInner>, tab_id: &str, origin: &ViewOrigin) -> bool {
    let Some(route) = inner.download_route_key() else {
        return false;
    };
    state::with_state(inner.id, |state| {
        let Some(entry) = state.views.get(tab_id) else {
            return false;
        };
        if entry.retired.get() || state.network_blocked {
            return false;
        }
        let runtime = entry.runtime();
        let binding = runtime.document_guard.download_binding();
        !runtime.crashed
            && !runtime.document_guard.quarantined()
            && binding.as_ref().is_some_and(|binding| {
                binding.matches(inner.id, tab_id, &runtime.window_label, &route)
            })
            && origin.matches_download(binding)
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
    // Wait for an actual final URI. Endpoint validation is a hard gate,
    // distinct from unavailable intermediate replay evidence.
    let final_url = response
        .uri()
        .map(|value| value.to_string())
        .filter(|value| !value.trim().is_empty())?;
    Some(ResponseMeta {
        final_url: Some(final_url),
        status: Some(status?),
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
    decided: bool,
    started: Instant,
}

fn handle_download_started(inner: &Arc<PlatformInner>, download: &Download) {
    // Bind to the actual initiating native view before creating a temp
    // capture or any event. Missing/retired/quarantined views fail closed.
    let Some((tab_id, origin)) = resolve_origin(inner, download) else {
        download.cancel();
        return;
    };
    let capacity_available = PENDING_PROBES.with(|probes| {
        let mut probes = probes.borrow_mut();
        probes.retain(|probe| probe.strong_count() > 0);
        probes.len() < 64
    });
    if !capacity_available {
        download.cancel();
        inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
            tab_id,
            url: String::new(),
            reason: "engine-unavailable".into(),
        }));
        return;
    }
    // Older WebKitGTK cannot defer a destination. Never start an unbounded
    // temporary capture or silently write to the platform's Downloads folder.
    let version = unsafe {
        (
            webkit2gtk::ffi::webkit_get_major_version(),
            webkit2gtk::ffi::webkit_get_minor_version(),
        )
    };
    if version < (2, 40) {
        download.cancel();
        inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
            tab_id,
            url: String::new(),
            reason: "engine-consent-unsupported".into(),
        }));
        return;
    }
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
                inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
                    tab_id,
                    url,
                    reason: "engine-unavailable".into(),
                }));
            }
            return;
        }
    };
    registry_insert(
        transfer_id.clone(),
        EngineEntry {
            admitted: false,
            download: Some(download.clone()),
            state: EngineDownloadState::Running,
            received_bytes: 0,
            total_bytes: read_response_meta(download).and_then(|meta| meta.size),
            failure: None,
            temp_path: temp_path.clone(),
        },
    );
    connect_engine_signals(download, &transfer_id);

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
            inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
                tab_id,
                url: String::new(),
                reason: "unsupported-response".into(),
            }));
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
    let (meta, request_url, method, has_credentials, elapsed, decided) = {
        let state = pending.borrow();
        (
            read_response_meta(&state.download),
            state.request_url.clone(),
            state.method.clone(),
            state.request_has_credentials,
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
        // Original and final URL alone cannot prove the redirect chain.
        // The user-approved safe fallback preserves the original response.
        let decision = classify::classify_with_chain_evidence(&facts, None, false);
        act_on_decision(pending, &meta, decision);
        return ControlFlow::Break;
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
            inner.emit(origin.wrap_download(DriverEvent::DownloadRequested {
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
            }));
        }
        InterceptionDecision::EngineManaged { .. } => {
            // Keep the engine request running into the private temp; emit the
            // opaque capture for Core's offer. The method is recorded as
            // observed (`UNKNOWN` when absent) and is never rewritten.
            inner.emit(origin.wrap_download(DriverEvent::DownloadRequested {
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
            }));
        }
        InterceptionDecision::Reject { reason } => {
            registry_cancel(&transfer_id);
            inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
                tab_id,
                url: request_url,
                reason: reason.to_string(),
            }));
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
        inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
            tab_id,
            url: request_url,
            reason: reason.to_string(),
        }));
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
    pub fn accept_engine_download(&self, transfer_id: &str) -> Result<(), BrowserError> {
        let id = transfer_id.to_owned();
        run_on_main(&self.app()?, move || {
            let pending = ENGINE_DOWNLOADS.with(|cell| {
                let mut entries = cell.borrow_mut();
                let e = entries
                    .get_mut(&id)
                    .ok_or_else(|| BrowserError::unavailable("engine-transfer-missing"))?;
                if e.admitted {
                    return Ok(None);
                }
                let d = e
                    .download
                    .clone()
                    .ok_or_else(|| BrowserError::unavailable("engine-transfer-missing"))?;
                e.admitted = true;
                Ok::<_, BrowserError>(Some((d, e.temp_path.clone())))
            })?;
            let Some((download, path)) = pending else {
                return Ok(());
            };
            // No user-chosen path and no overwrite of an unexpected artifact.
            download.set_allow_overwrite(false);
            download.set_destination(&path.to_string_lossy());
            Ok(())
        })?
    }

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
