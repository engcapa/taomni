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
use objc2_web_kit::WKDownload;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

thread_local! {
    /// Engine-managed captures keyed by opaque transfer id (main thread only).
    static CAPTURES: RefCell<HashMap<String, EngineCapture>> = RefCell::new(HashMap::new());
    /// Reverse lookup from `WKDownload` object address to transfer id.
    static CAPTURE_BY_DOWNLOAD: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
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
    completion: RcBlock<dyn Fn(*mut NSURL)>,
) {
    match plan {
        DownloadPlan::Reject { reason } => {
            cancel_completion(&completion);
            inner.emit(DriverEvent::DownloadRejected {
                tab_id: tab.to_string(),
                url: request_url.to_string(),
                reason: reason.to_string(),
            });
        }
        DownloadPlan::ManagedGet(facts) => {
            cancel_completion(&completion);
            inner.emit(DriverEvent::DownloadRequested {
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
            });
        }
        DownloadPlan::EngineManaged { facts, .. } => {
            let transfer_id = uuid::Uuid::new_v4().to_string();
            let temp_path = match engine::prepare_engine_temp(&inner.paths, &transfer_id) {
                Ok(path) => path,
                Err(_) => {
                    cancel_completion(&completion);
                    inner.emit(DriverEvent::DownloadRejected {
                        tab_id: tab.to_string(),
                        url: facts.url,
                        reason: "engine-unavailable".into(),
                    });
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
            inner.emit(DriverEvent::DownloadRequested {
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
            });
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
        let Some((inner, tab, download, suggested_name, facts, metadata, completion)) =
            pending_for_block.borrow_mut().take()
        else {
            return;
        };
        let plan = classify::plan_interception(&facts, Some(has_cookie), &metadata, true);
        apply_plan(
            &inner,
            &tab,
            &download,
            &facts.request_url,
            &suggested_name,
            plan,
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
    completion_handler: &block2::Block<dyn Fn(*mut NSURL)>,
) {
    let completion = completion_handler.copy();
    let uri = request_url(request);
    let Ok(url) = decide::validate_target_url(&uri) else {
        cancel_completion(&completion);
        inner.emit(DriverEvent::PermissionDenied {
            tab_id: tab.to_string(),
            kind: "download".to_string(),
        });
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
            completion,
        ),
    }
}

/// `downloadDidFinish:` — the single native response is complete on disk.
pub(super) fn mark_finished(download: &WKDownload) {
    let key = download_key(download);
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
    let key = download_key(download);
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
