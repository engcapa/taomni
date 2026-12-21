//! WKDownload interception classification and native single-response capture.
//!
//! WKWebView exposes the original request (URL, method, headers) and the final
//! response (URL, status, headers) to the download delegate. Missing method or
//! response facts are never inferred as a public GET; they stay engine-owned
//! (single native response into a private temp file) or are rejected with a
//! stable reason. Cookies are probed from the isolated data store before an
//! anonymous replay is allowed; credential/one-time/POST/redirect downloads
//! never issue a second request. Cookie names/values and header values are
//! never logged or exposed to the renderer.

use super::super::super::download::classify::{
    self, CookieScope, DownloadMetadata, DownloadPlan, InterceptionFacts,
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
    NSArray, NSHTTPCookie, NSHTTPURLResponse, NSProgressReporting, NSString, NSURL, NSURLRequest,
    NSURLResponse,
};
use objc2_web_kit::{WKDownload, WKNavigationAction, WKNavigationResponse, WKWebView};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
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
}

const POLICY_INTENT_TTL_MS: u64 = 30_000;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}

fn current_origin(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
) -> Option<ViewOrigin> {
    state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, webview)
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return None;
        }
        let epoch = entry.runtime.view_epoch;
        let navigation_id = entry.runtime.navigation.document_navigation_id(epoch)?;
        Some(ViewOrigin::new(
            entry.runtime.view_id,
            epoch,
            Some(navigation_id),
        ))
    })
    .flatten()
}

fn insert_intake(download: &WKDownload, tab: &str, origin: ViewOrigin) {
    INTAKE_ORIGINS.with(|origins| {
        origins.borrow_mut().insert(
            download_key(download),
            DownloadIntake {
                tab_id: tab.to_string(),
                origin,
            },
        );
    });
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
    state::with_view(inner.id, tab, |entry| {
        if webview.is_some_and(|webview| !std::ptr::eq(&*entry.webview, webview)) {
            return false;
        }
        let live = !entry.runtime.crashed && !entry.runtime.document_guard.quarantined();
        let identity = entry
            .runtime
            .navigation
            .document_identity(entry.runtime.view_epoch);
        origin.matches(
            Some(entry.runtime.view_id),
            live,
            Some(entry.runtime.view_epoch),
            identity,
        )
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
    insert_intake(download, tab, origin);
    true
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
    insert_intake(download, tab, origin);
    true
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

/// Re-check origin view instance, live/quarantine state, view epoch and
/// admitted document navigation identity before any offer, rejection notice
/// or engine capture is bound to the tab.
pub(super) fn origin_valid(inner: &Arc<PlatformInner>, tab: &str, origin: &ViewOrigin) -> bool {
    origin_valid_on(inner, tab, None, origin)
}

struct EngineCapture {
    download: Retained<WKDownload>,
    download_key: usize,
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
            inner.emit_view(
                origin.epoch,
                DriverEvent::DownloadRejected {
                    tab_id: tab.to_string(),
                    url: request_url.to_string(),
                    reason: reason.to_string(),
                },
            );
        }
        DownloadPlan::ManagedGet(facts) => {
            cancel_completion(&completion);
            inner.emit_view(
                origin.epoch,
                DriverEvent::DownloadRequested {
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
                },
            );
        }
        DownloadPlan::EngineManaged { facts, .. } => {
            let transfer_id = uuid::Uuid::new_v4().to_string();
            let temp_path = match engine::prepare_engine_temp(&inner.paths, &transfer_id) {
                Ok(path) => path,
                Err(_) => {
                    cancel_completion(&completion);
                    inner.emit_view(
                        origin.epoch,
                        DriverEvent::DownloadRejected {
                            tab_id: tab.to_string(),
                            url: facts.url,
                            reason: "engine-unavailable".into(),
                        },
                    );
                    return;
                }
            };
            let retained = download.retain();
            let key = download_key(download);
            CAPTURES.with(|captures| {
                captures.borrow_mut().insert(
                    transfer_id.clone(),
                    EngineCapture {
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
            // Let WebKit write only into the app-private engine temp; Core
            // imports and publishes the file after verification.
            let file_url =
                NSURL::fileURLWithPath(&NSString::from_str(&temp_path.to_string_lossy()));
            completion.call((Retained::as_ptr(&file_url) as *mut NSURL,));
            inner.emit_view(
                origin.epoch,
                DriverEvent::DownloadRequested {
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
                },
            );
        }
    }
}

fn probe_cookies_and_resolve(
    inner: Arc<PlatformInner>,
    tab: String,
    download: Retained<WKDownload>,
    suggested_name: String,
    facts: InterceptionFacts,
    metadata: DownloadMetadata,
    origin: ViewOrigin,
    completion: RcBlock<dyn Fn(*mut NSURL)>,
) {
    let Some(info) = state::store_get(inner.id) else {
        // Identity could not be proven anonymous: never ManagedGet.
        let plan = classify::plan_interception(&facts, None, &metadata, true);
        apply_plan(
            &inner,
            &tab,
            &download,
            &facts.request_url,
            &suggested_name,
            plan,
            &origin,
            completion,
        );
        return;
    };
    let cookie_store = unsafe { info.store.httpCookieStore() };
    let probe_url = facts.request_url.clone();
    let pending = Rc::new(RefCell::new(Some((
        inner,
        tab,
        download,
        suggested_name,
        facts,
        metadata,
        origin,
        completion,
    ))));
    let pending_for_block = Rc::clone(&pending);
    let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let list = unsafe { cookies.as_ref() };
        let has_cookie = list.to_vec().iter().any(|cookie| {
            let scope = CookieScope {
                domain: cookie.domain().to_string(),
                path: cookie.path().to_string(),
                secure: cookie.isSecure(),
            };
            classify::cookie_applies_to_url(&scope, &probe_url)
        });
        let Some((inner, tab, download, suggested_name, facts, metadata, origin, completion)) =
            pending_for_block.borrow_mut().take()
        else {
            return;
        };
        if !origin_valid(&inner, &tab, &origin) {
            cancel_completion(&completion);
            return;
        }
        let plan = classify::plan_interception(&facts, Some(has_cookie), &metadata, true);
        apply_plan(
            &inner,
            &tab,
            &download,
            &facts.request_url,
            &suggested_name,
            plan,
            &origin,
            completion,
        );
    });
    unsafe { cookie_store.getAllCookies(&block) };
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
        inner.emit_view(
            origin.epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab.to_string(),
                kind: "download".to_string(),
            },
        );
        return;
    };
    let suggested_name = decide::download_file_name(Some(suggested_filename), &url);
    let (mut facts, metadata) = observe_download(request, response);
    facts.request_url = url;
    // Cheap pre-classification: rejections and non-anonymous requests need no
    // cookie probe. Only a would-be anonymous public GET is probed.
    match classify::plan_interception(&facts, Some(false), &metadata, true) {
        DownloadPlan::ManagedGet(_) => {
            let retained = download.retain();
            probe_cookies_and_resolve(
                Arc::clone(inner),
                tab.to_string(),
                retained,
                suggested_name,
                facts,
                metadata,
                origin,
                completion,
            );
        }
        plan => apply_plan(
            inner,
            tab,
            download,
            &facts.request_url,
            &suggested_name,
            plan,
            &origin,
            completion,
        ),
    }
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
