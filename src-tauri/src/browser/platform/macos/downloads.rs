//! WKDownload interception classification and native single-response capture.
//!
//! WKWebView exposes the original request (URL, method, headers) and the final
//! response (URL, status, headers) to the download delegate. Missing method or
//! response facts are never inferred as a public GET; they stay engine-owned
//! (single native response into a private temp file) or are rejected with a
//! stable reason. Original/final URL equality does not prove a complete
//! redirect chain, so native responses stay engine-owned. No cookie probe
//! or second request is issued. No cookie/header values enter the renderer.

use super::super::super::download::classify::{
    self, DownloadMetadata, DownloadPlan, InterceptionFacts,
};
use super::super::super::download::engine;
use super::super::decide;
use super::super::navigation::{PolicyIntent, PolicyIntentTable, ViewOrigin};
use super::PlatformInner;
use super::delegates::{request_credentials, request_method_opt, request_url};
use super::state;
use crate::browser::driver::DriverEvent;
use crate::browser::model::{DownloadTransport, EngineDownloadState, EngineDownloadStatus};
use block2::RcBlock;
use objc2::Message;
use objc2::rc::Retained;
use objc2_foundation::{
    NSHTTPURLResponse, NSProgressReporting, NSString, NSURL, NSURLRequest, NSURLResponse,
};
use objc2_web_kit::{WKDownload, WKNavigationAction, WKNavigationResponse, WKWebView};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

thread_local! {
    /// Engine-managed captures keyed by opaque transfer id (main thread only).
    static CAPTURES: RefCell<HashMap<String, EngineCapture>> = RefCell::new(HashMap::new());
    /// Reverse lookup from `WKDownload` object address to transfer id.
    static CAPTURE_BY_DOWNLOAD: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
    /// Pending download intakes bound to their exact origin view generation.
    static INTAKE_ORIGINS: RefCell<HashMap<usize, DownloadIntake>> = RefCell::new(HashMap::new());
    /// Policy-time action/response intake evidence keyed by native object address.
    static ACTION_INTENTS: RefCell<PolicyIntentTable> = RefCell::new(PolicyIntentTable::default());
    static RESPONSE_INTENTS: RefCell<PolicyIntentTable> = RefCell::new(PolicyIntentTable::default());
    static ACTION_OBJECTS: RefCell<HashMap<u64, Retained<WKNavigationAction>>> =
        RefCell::new(HashMap::new());
    static RESPONSE_OBJECTS: RefCell<HashMap<u64, Retained<WKNavigationResponse>>> =
        RefCell::new(HashMap::new());
}

#[derive(Clone)]
pub(super) struct DownloadIntake {
    pub tab_id: String,
    pub origin: ViewOrigin,
    // Preserve object identity until the destination callback consumes it.
    _download: Retained<WKDownload>,
}

const POLICY_INTENT_TTL_MS: u64 = 30_000;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}

pub(super) fn current_origin(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
) -> Option<ViewOrigin> {
    if inner.is_blocked() {
        return None;
    }
    let snapshot = inner.route_snapshot().ok()?;
    if snapshot.proxy_url.is_none() && super::environment::system_proxy_enabled() {
        return None;
    }
    let route = snapshot.key;
    state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, webview)
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return None;
        }
        let binding = entry.runtime.document_guard.download_binding()?;
        binding
            .matches(inner.id, tab, &entry.window_label, &route)
            .then(|| ViewOrigin::download(binding))
    })
    .flatten()
}

fn insert_intake(download: &WKDownload, tab: &str, origin: ViewOrigin) -> bool {
    INTAKE_ORIGINS.with(|origins| {
        let mut origins = origins.borrow_mut();
        if origins.len() >= 64 || origins.contains_key(&download_key(download)) {
            return false;
        }
        origins.insert(
            download_key(download),
            DownloadIntake {
                tab_id: tab.to_string(),
                origin,
                _download: download.retain(),
            },
        );
        true
    })
}

fn remove_action_objects(keys: &[u64]) {
    if keys.is_empty() {
        return;
    }
    ACTION_OBJECTS.with(|objects| {
        let mut objects = objects.borrow_mut();
        for key in keys {
            objects.remove(key);
        }
    });
}

fn remove_response_objects(keys: &[u64]) {
    if keys.is_empty() {
        return;
    }
    RESPONSE_OBJECTS.with(|objects| {
        let mut objects = objects.borrow_mut();
        for key in keys {
            objects.remove(key);
        }
    });
}

fn prune_action_intents(inner: &Arc<PlatformInner>, tab: &str) {
    let now = now_ms();
    let removed = ACTION_INTENTS.with(|intents| {
        intents
            .borrow_mut()
            .prune(now, POLICY_INTENT_TTL_MS, |intent| {
                intent.tab_id != tab || origin_valid(inner, tab, &intent.origin)
            })
    });
    remove_action_objects(&removed);
}

fn prune_response_intents(inner: &Arc<PlatformInner>, tab: &str) {
    let now = now_ms();
    let removed = RESPONSE_INTENTS.with(|intents| {
        intents
            .borrow_mut()
            .prune(now, POLICY_INTENT_TTL_MS, |intent| {
                intent.tab_id != tab || origin_valid(inner, tab, &intent.origin)
            })
    });
    remove_response_objects(&removed);
}

fn prune_all_policy_intents() {
    let now = now_ms();
    let removed_actions = ACTION_INTENTS.with(|intents| {
        intents
            .borrow_mut()
            .prune(now, POLICY_INTENT_TTL_MS, |_| true)
    });
    remove_action_objects(&removed_actions);
    let removed_responses = RESPONSE_INTENTS.with(|intents| {
        intents
            .borrow_mut()
            .prune(now, POLICY_INTENT_TTL_MS, |_| true)
    });
    remove_response_objects(&removed_responses);
}

fn origin_valid_on(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: Option<&WKWebView>,
    origin: &ViewOrigin,
) -> bool {
    if inner.is_blocked() {
        return false;
    }
    let Ok(snapshot) = inner.route_snapshot() else {
        return false;
    };
    if snapshot.proxy_url.is_none() && super::environment::system_proxy_enabled() {
        return false;
    }
    let route = snapshot.key;
    state::with_view(inner.id, tab, |entry| {
        if webview.is_some_and(|webview| !std::ptr::eq(&*entry.webview, webview))
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return false;
        }
        let binding = entry.runtime.document_guard.download_binding();
        binding
            .as_ref()
            .is_some_and(|binding| binding.matches(inner.id, tab, &entry.window_label, &route))
            && origin.matches_download(binding)
    })
    .unwrap_or(false)
}

/// Record policy-time action intake evidence bound to the committed source
/// document origin and exact retained action object.
pub(super) fn remember_action_intent(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    key: usize,
    request_key: &str,
    origin: ViewOrigin,
    action: &WKNavigationAction,
) -> bool {
    prune_action_intents(inner, tab);
    if !origin_valid_on(inner, tab, Some(webview), &origin) {
        return false;
    }
    let evicted = ACTION_INTENTS.with(|intents| {
        intents.borrow_mut().record(
            key as u64,
            PolicyIntent {
                tab_id: tab.to_string(),
                origin,
                request_key: request_key.to_string(),
                created_at_ms: now_ms(),
            },
        )
    });
    remove_action_objects(&evicted);
    ACTION_OBJECTS.with(|objects| {
        objects.borrow_mut().insert(key as u64, action.retain());
    });
    true
}

pub(super) fn remember_response_intent(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    key: usize,
    response_key: &str,
    origin: ViewOrigin,
    response: &WKNavigationResponse,
) -> bool {
    prune_response_intents(inner, tab);
    if !origin_valid_on(inner, tab, Some(webview), &origin) {
        return false;
    }
    let evicted = RESPONSE_INTENTS.with(|intents| {
        intents.borrow_mut().record(
            key as u64,
            PolicyIntent {
                tab_id: tab.to_string(),
                origin,
                request_key: response_key.to_string(),
                created_at_ms: now_ms(),
            },
        )
    });
    remove_response_objects(&evicted);
    RESPONSE_OBJECTS.with(|objects| {
        objects.borrow_mut().insert(key as u64, response.retain());
    });
    true
}

/// Bind a didBecomeDownload intake from the policy-time action evidence. A
/// missing/mismatched/stale intent fails closed; never take the current epoch.
pub(super) fn bind_action_origin(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    key: usize,
    request_key: &str,
    download: &WKDownload,
) -> bool {
    let origin = ACTION_INTENTS.with(|intents| {
        intents
            .borrow_mut()
            .take_valid(key as u64, tab, request_key, |origin| {
                origin_valid_on(inner, tab, Some(webview), origin)
            })
    });
    remove_action_objects(&[key as u64]);
    let Some(origin) = origin else {
        return false;
    };
    insert_intake(download, tab, origin)
}

pub(super) fn bind_response_origin(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    key: usize,
    response_key: &str,
    download: &WKDownload,
) -> bool {
    let origin = RESPONSE_INTENTS.with(|intents| {
        intents
            .borrow_mut()
            .take_valid(key as u64, tab, response_key, |origin| {
                origin_valid_on(inner, tab, Some(webview), origin)
            })
    });
    remove_response_objects(&[key as u64]);
    let Some(origin) = origin else {
        return false;
    };
    insert_intake(download, tab, origin)
}

pub(super) fn take_origin(download: &WKDownload) -> Option<DownloadIntake> {
    INTAKE_ORIGINS.with(|origins| origins.borrow_mut().remove(&download_key(download)))
}

/// Drop all pending policy/intake evidence for a destroyed native view.
pub(super) fn forget_tab(tab: &str) {
    let removed_actions = ACTION_INTENTS.with(|intents| intents.borrow_mut().forget_tab(tab));
    remove_action_objects(&removed_actions);
    let removed_responses = RESPONSE_INTENTS.with(|intents| intents.borrow_mut().forget_tab(tab));
    remove_response_objects(&removed_responses);
    INTAKE_ORIGINS.with(|origins| {
        origins
            .borrow_mut()
            .retain(|_, intake| intake.tab_id != tab);
    });
}

/// Re-check the physical view lease and actual route before any offer,
/// rejection notice or engine capture is bound to the tab.
pub(super) fn origin_valid(inner: &Arc<PlatformInner>, tab: &str, origin: &ViewOrigin) -> bool {
    origin_valid_on(inner, tab, None, origin)
}

struct EngineCapture {
    download: Retained<WKDownload>,
    download_key: usize,
    destination: Option<RcBlock<dyn Fn(*mut NSURL)>>,
    temp_path: PathBuf,
    state: EngineDownloadState,
    total: Option<u64>,
    failure: Option<String>,
}

fn download_key(download: &WKDownload) -> usize {
    download as *const WKDownload as usize
}

fn unknown_status() -> EngineDownloadStatus {
    EngineDownloadStatus {
        state: EngineDownloadState::Unknown,
        received_bytes: 0,
        total_bytes: None,
        failure: None,
    }
}

fn cancel_completion(completion: &RcBlock<dyn Fn(*mut NSURL)>) {
    completion.call((std::ptr::null_mut(),));
}

fn header(response: &NSHTTPURLResponse, name: &str) -> Option<String> {
    response
        .valueForHTTPHeaderField(&NSString::from_str(name))
        .map(|value| value.to_string())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn digest_header(response: &NSHTTPURLResponse) -> Option<String> {
    ["Digest", "Content-Digest", "Repr-Digest"]
        .iter()
        .filter_map(|name| header(response, name))
        .find_map(|value| decide::parse_digest_sha256(&value))
}

/// Read plain metadata facts from one native download. No credential or header
/// value is retained beyond the allowlisted identifiers used by Core.
fn observe_download(
    request: &NSURLRequest,
    response: &NSURLResponse,
) -> (InterceptionFacts, DownloadMetadata) {
    let request_uri = request_url(request);
    let http = response.downcast_ref::<NSHTTPURLResponse>();
    let content_type = response
        .MIMEType()
        .map(|value| value.to_string())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| http.and_then(|response| header(response, "Content-Type")));
    let size = http
        .and_then(|response| header(response, "Content-Length"))
        .and_then(|value| decide::parse_content_length(Some(&value)))
        .or_else(|| {
            let length = response.expectedContentLength();
            (length > 0).then_some(length as u64)
        });
    let etag = http.and_then(|response| header(response, "ETag"));
    let last_modified = http.and_then(|response| header(response, "Last-Modified"));
    let digest_sha256 = http.and_then(digest_header);
    let has_content_disposition = http
        .and_then(|response| header(response, "Content-Disposition"))
        .is_some();
    let response_sets_cookie = http
        .and_then(|response| header(response, "Set-Cookie"))
        .is_some();
    let final_url = response
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|value| value.to_string())
        .filter(|value| !value.trim().is_empty());
    let facts = InterceptionFacts {
        method: request_method_opt(request),
        request_url: request_uri,
        final_url,
        status: http.map(|response| response.statusCode().max(0) as u16),
        content_type,
        request_has_credentials: request_credentials(request),
        response_sets_cookie,
        has_content_disposition,
    };
    let metadata = DownloadMetadata {
        etag,
        last_modified,
        digest_sha256,
        size,
    };
    (facts, metadata)
}

fn apply_plan(
    inner: &Arc<PlatformInner>,
    tab: &str,
    download: &WKDownload,
    request_url: &str,
    suggested_name: &str,
    plan: DownloadPlan,
    origin: &ViewOrigin,
    completion: RcBlock<dyn Fn(*mut NSURL)>,
) {
    if !origin_valid(inner, tab, origin) {
        cancel_completion(&completion);
        return;
    }
    match plan {
        DownloadPlan::Reject { reason } => {
            cancel_completion(&completion);
            inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
                tab_id: tab.to_string(),
                url: request_url.to_string(),
                reason: reason.to_string(),
            }));
        }
        DownloadPlan::ManagedGet(facts) => {
            cancel_completion(&completion);
            inner.emit(origin.wrap_download(DriverEvent::DownloadRequested {
                tab_id: tab.to_string(),
                method: facts.method,
                suggested_name: suggested_name.to_string(),
                size: facts.size,
                mime: facts.mime,
                etag: facts.etag,
                last_modified: facts.last_modified,
                digest_sha256: facts.digest_sha256,
                transport: DownloadTransport::ManagedGet,
                final_url: facts.final_url,
                status: facts.status,
                engine_transfer_id: None,
                url: facts.url,
            }));
        }
        DownloadPlan::EngineManaged { facts, .. } => {
            let transfer_id = uuid::Uuid::new_v4().to_string();
            let temp_path = match engine::prepare_engine_temp(&inner.paths, &transfer_id) {
                Ok(path) => path,
                Err(_) => {
                    cancel_completion(&completion);
                    inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
                        tab_id: tab.to_string(),
                        url: facts.url,
                        reason: "engine-unavailable".into(),
                    }));
                    return;
                }
            };
            let retained = download.retain();
            let key = download_key(download);
            CAPTURES.with(|captures| {
                captures.borrow_mut().insert(
                    transfer_id.clone(),
                    EngineCapture {
                        destination: Some(completion),
                        download: retained,
                        download_key: key,
                        temp_path: temp_path.clone(),
                        state: EngineDownloadState::Running,
                        total: facts.size,
                        failure: None,
                    },
                );
            });
            CAPTURE_BY_DOWNLOAD.with(|map| {
                map.borrow_mut().insert(key, transfer_id.clone());
            });
            // The destination callback remains unanswered until the real user
            // confirms. A cancelled/expired offer completes it with nil.
            inner.emit(origin.wrap_download(DriverEvent::DownloadRequested {
                tab_id: tab.to_string(),
                method: facts.method,
                suggested_name: suggested_name.to_string(),
                size: facts.size,
                mime: facts.mime,
                etag: facts.etag,
                last_modified: facts.last_modified,
                digest_sha256: facts.digest_sha256,
                transport: DownloadTransport::EngineManaged,
                final_url: facts.final_url,
                status: facts.status,
                engine_transfer_id: Some(transfer_id),
                url: facts.url,
            }));
        }
    }
}

/// Handle `download:decideDestinationUsingResponse:suggestedFilename:...`.
pub(super) fn handle_download(
    inner: &Arc<PlatformInner>,
    tab: &str,
    download: &WKDownload,
    request: &NSURLRequest,
    response: &NSURLResponse,
    suggested_filename: &str,
    origin: ViewOrigin,
    completion_handler: &block2::Block<dyn Fn(*mut NSURL)>,
) {
    let completion = completion_handler.copy();
    if !origin_valid(inner, tab, &origin) {
        cancel_completion(&completion);
        return;
    }
    let uri = request_url(request);
    let Ok(url) = decide::validate_target_url(&uri) else {
        cancel_completion(&completion);
        inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
            tab_id: tab.to_string(),
            url: String::new(),
            reason: "unsupported-response".into(),
        }));
        return;
    };
    let suggested_name = decide::download_file_name(Some(suggested_filename), &url);
    let (mut facts, metadata) = observe_download(request, response);
    facts.request_url = url;
    // A native response must expose its actual HTTP endpoint and status.
    // Missing endpoint safety is not the same as missing replay proof.
    if facts.status.is_none() || facts.final_url.is_none() {
        cancel_completion(&completion);
        inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
            tab_id: tab.to_string(),
            url: String::new(),
            reason: "unsupported-response".into(),
        }));
        return;
    }
    // WKDownload's original/final URLs do not prove the intermediate hops.
    // Keep the native response without a cookie probe or a second request.
    let plan = classify::plan_with_chain_evidence(&facts, None, &metadata, true, false);
    apply_plan(
        inner,
        tab,
        download,
        &facts.request_url,
        &suggested_name,
        plan,
        &origin,
        completion,
    );
}

/// `downloadDidFinish:` — the single native response is complete on disk.
pub(super) fn mark_finished(download: &WKDownload) {
    prune_all_policy_intents();
    let key = download_key(download);
    INTAKE_ORIGINS.with(|origins| {
        origins.borrow_mut().remove(&key);
    });
    let Some(id) = CAPTURE_BY_DOWNLOAD.with(|map| map.borrow().get(&key).cloned()) else {
        return;
    };
    CAPTURES.with(|captures| {
        if let Some(capture) = captures.borrow_mut().get_mut(&id) {
            let progress = download.progress();
            let completed = progress.completedUnitCount().max(0) as u64;
            let total = progress.totalUnitCount();
            if capture.total.is_none() && total > 0 {
                capture.total = Some(total as u64);
            }
            capture.state = EngineDownloadState::Finished;
            if completed > 0 {
                capture.total = capture.total.or(Some(completed));
            }
        }
    });
}

fn failure_detail(error: &objc2_foundation::NSError) -> &'static str {
    let code = error.code();
    if code == -999 {
        "cancelled"
    } else if code == -1001 {
        "timeout"
    } else if (-3999..=-3000).contains(&code) {
        "storage"
    } else {
        "network"
    }
}

/// `download:didFailWithError:resumeData:` — clear the capture for import.
pub(super) fn mark_failed(download: &WKDownload, error: &objc2_foundation::NSError) {
    prune_all_policy_intents();
    let key = download_key(download);
    INTAKE_ORIGINS.with(|origins| {
        origins.borrow_mut().remove(&key);
    });
    let Some(id) = CAPTURE_BY_DOWNLOAD.with(|map| map.borrow().get(&key).cloned()) else {
        return;
    };
    CAPTURES.with(|captures| {
        if let Some(capture) = captures.borrow_mut().get_mut(&id) {
            capture.state = EngineDownloadState::Failed;
            capture.failure = Some(failure_detail(error).to_string());
        }
    });
}

pub(super) fn engine_accept(id: &str) -> Result<(), crate::browser::model::BrowserError> {
    if CAPTURES.with(|r| r.borrow().get(id).is_some_and(|e| e.destination.is_none())) {
        // The same admitted original response can be imported again locally.
        // Never release a second deferral or request the bytes again.
        return Ok(());
    }
    let result = CAPTURES.with(|captures| {
        captures
            .borrow_mut()
            .get_mut(id)
            .and_then(|e| e.destination.take().map(|d| (d, e.temp_path.clone())))
    });
    let Some((complete, path)) = result else {
        return Err(crate::browser::model::BrowserError::unavailable(
            "engine-transfer-missing",
        ));
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    complete.call((Retained::as_ptr(&url) as *mut NSURL,));
    Ok(())
}

/// Snapshot one engine-managed capture on the main thread.
pub(super) fn engine_status(transfer_id: &str) -> EngineDownloadStatus {
    CAPTURES.with(|captures| {
        let captures = captures.borrow();
        let Some(capture) = captures.get(transfer_id) else {
            return unknown_status();
        };
        let progress = capture.download.progress();
        let completed = progress.completedUnitCount().max(0) as u64;
        let total = progress.totalUnitCount();
        EngineDownloadStatus {
            state: capture.state,
            received_bytes: completed,
            total_bytes: capture.total.or((total > 0).then_some(total as u64)),
            failure: capture.failure.clone(),
        }
    })
}

/// Abort one engine-managed capture and remove its private temp on the main
/// thread. Idempotent for unknown ids.
pub(super) fn engine_cancel(transfer_id: &str) {
    let removed = CAPTURES.with(|captures| captures.borrow_mut().remove(transfer_id));
    if let Some(capture) = removed {
        CAPTURE_BY_DOWNLOAD.with(|map| {
            map.borrow_mut().remove(&capture.download_key);
        });
        INTAKE_ORIGINS.with(|origins| {
            origins.borrow_mut().remove(&capture.download_key);
        });
        if let Some(destination) = capture.destination {
            cancel_completion(&destination);
        }
        unsafe { capture.download.cancel(None) };
        let _ = std::fs::remove_file(&capture.temp_path);
    }
}

/// Abort every live capture (network block / teardown).
pub(super) fn engine_cancel_all() {
    let ids: Vec<String> = CAPTURES.with(|captures| captures.borrow().keys().cloned().collect());
    for id in ids {
        engine_cancel(&id);
    }
}
