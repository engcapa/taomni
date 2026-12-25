//! WebView2 download interception: evidence capture, shared classification and
//! native single-response capture.
//!
//! WebView2 exposes the request method/headers through `WebResourceRequested`,
//! the response status/headers through `WebResourceResponseReceived`, and the
//! download metadata/state through `DownloadStarting`/`DownloadOperation`.
//! Missing facts are never guessed into an anonymous `ManagedGet`: the request
//! stays engine-owned (single native response into the private temp file) or
//! is rejected with a stable reason. Cookies are probed through the isolated
//! WebView2 cookie manager before any replay; credential/one-time/POST/
//! redirect downloads never issue a second request. Header values and cookies
//! are never logged or exposed to the renderer.

mod attachment;

use super::super::super::download::classify::{
    self, DownloadMetadata, DownloadPlan, InterceptionFacts,
};
use super::super::super::download::engine;
use super::super::decide;
use super::PlatformInner;
use super::handlers::take_uri;
use crate::browser::download::observation::{
    ClaimStatus, ObservationQueues, RequestObservation, ResponseObservation,
};
use crate::browser::driver::DriverEvent;
use crate::browser::model::{DownloadTransport, EngineDownloadState, EngineDownloadStatus};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use webview2_com::{GetCookiesCompletedHandler, Microsoft::Web::WebView2::Win32::*};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

const RESPONSE_WAIT_STEPS: u8 = 2;
/// A request/response observation is tied to the download only when it was
/// recorded around the `DownloadStarting` callback. Stale entries for the same
/// URL from earlier fetches are ignored instead of misclassifying a new POST.
const OBSERVATION_FRESHNESS: Duration = Duration::from_secs(2);

thread_local! {
    static OBSERVATIONS: RefCell<ObservationQueues> = RefCell::new(ObservationQueues::default());
    static PENDING: RefCell<HashMap<String, PendingDownload>> = RefCell::new(HashMap::new());
    static ENGINES: RefCell<HashMap<String, WinEngine>> = RefCell::new(HashMap::new());
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}

struct PendingDownload {
    args: ICoreWebView2DownloadStartingEventArgs,
    operation: ICoreWebView2DownloadOperation,
    deferral: Option<ICoreWebView2Deferral>,
    tab: String,
    operation_uri: String,
    operation_key: String,
    operation_mime: Option<String>,
    operation_content_disposition: bool,
    operation_size: Option<u64>,
    suggested_name: String,
    request_fact: Option<RequestObservation>,
    request_unknown: bool,
    cookies: Option<Option<bool>>,
    started_at_ms: u64,
}

struct WinEngine {
    operation: ICoreWebView2DownloadOperation,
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

/// Tri-state presence check: `None` means the query itself failed and the
/// field must be treated as unknown, never as absent.
fn header_present(headers: &ICoreWebView2HttpRequestHeaders, name: PCWSTR) -> Result<bool, ()> {
    let mut present = windows::core::BOOL::default();
    if unsafe { headers.Contains(name, &mut present) }.is_ok() {
        Ok(present.as_bool())
    } else {
        Err(())
    }
}

fn request_credentials(headers: &ICoreWebView2HttpRequestHeaders) -> Result<bool, ()> {
    let mut present = false;
    for name in ["Cookie", "Authorization", "Proxy-Authorization"] {
        let result = header_present(
            headers,
            match name {
                "Cookie" => w!("Cookie"),
                "Authorization" => w!("Authorization"),
                _ => w!("Proxy-Authorization"),
            },
        )?;
        present = present || result;
    }
    Ok(present)
}

fn response_header(
    headers: &ICoreWebView2HttpResponseHeaders,
    name: PCWSTR,
) -> Result<Option<String>, ()> {
    // WebView2 returns a failing HRESULT for GetHeader on an absent
    // optional header. Only a successful Contains(false) proves absence.
    let mut present = windows::core::BOOL::default();
    unsafe { headers.Contains(name, &mut present) }.map_err(|_| ())?;
    if !present.as_bool() {
        return Ok(None);
    }
    let mut ptr = PWSTR::null();
    if unsafe { headers.GetHeader(name, &mut ptr) }.is_ok() {
        let value = webview2_com::take_pwstr(ptr);
        let value = value.trim().to_string();
        if !value.is_empty() {
            return Ok(Some(value));
        }
        Ok(None)
    } else {
        Err(())
    }
}

fn response_header_any(
    headers: &ICoreWebView2HttpResponseHeaders,
    names: &[PCWSTR],
) -> Result<Option<String>, ()> {
    for name in names {
        if let Some(value) = response_header(headers, *name)? {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

fn normalized_uri(raw: &str) -> Option<String> {
    classify::normalized_url_key(raw)
}

/// Record request method/credential presence from `WebResourceRequested`.
pub(super) fn record_request(tab: &str, request: &ICoreWebView2WebResourceRequest) {
    let raw = take_uri(|ptr| unsafe { request.Uri(ptr) });
    let Some(key) = normalized_uri(&raw) else {
        return;
    };
    let raw_method = take_uri(|ptr| unsafe { request.Method(ptr) });
    let raw_method = raw_method.trim().to_ascii_uppercase();
    let headers = unsafe { request.Headers() };
    let (headers_known, has_credentials) = match headers {
        Ok(headers) => match request_credentials(&headers) {
            Ok(value) => (true, value),
            Err(()) => (false, true),
        },
        Err(_) => (false, true),
    };
    let method = if headers_known {
        (!raw_method.is_empty()).then_some(raw_method)
    } else {
        None
    };
    OBSERVATIONS.with(|observations| {
        observations.borrow_mut().record_request(
            tab,
            RequestObservation {
                key,
                method,
                has_credentials,
                headers_known,
                recorded_at_ms: now_ms(),
                used: false,
            },
        );
    });
}

/// Record response status/headers and redirect targets from
/// `WebResourceResponseReceived`.
pub(super) fn record_response(
    inner: &Arc<PlatformInner>,
    tab: &str,
    args: &ICoreWebView2WebResourceResponseReceivedEventArgs,
) {
    let Ok(request) = (unsafe { args.Request() }) else {
        return;
    };
    let raw_request = take_uri(|ptr| unsafe { request.Uri(ptr) });
    let Ok(request_uri) = decide::validate_target_url(&raw_request) else {
        return;
    };
    let Some(request_key) = normalized_uri(&request_uri) else {
        return;
    };
    let Ok(response) = (unsafe { args.Response() }) else {
        return;
    };
    let mut status_code = 0i32;
    let _ = unsafe { response.StatusCode(&mut status_code) };
    let status = u16::try_from(status_code)
        .ok()
        .filter(|value| (100..=599).contains(value));
    let headers = unsafe { response.Headers() };
    let response_headers_known = headers.is_ok();
    let headers = headers.ok();
    let mut response_headers_valid = response_headers_known;
    let read_header = |name: PCWSTR, valid: &mut bool| match headers.as_ref() {
        Some(headers) => match response_header(headers, name) {
            Ok(value) => value,
            Err(()) => {
                *valid = false;
                None
            }
        },
        None => None,
    };
    let content_type = read_header(w!("Content-Type"), &mut response_headers_valid);
    let has_content_disposition =
        read_header(w!("Content-Disposition"), &mut response_headers_valid).is_some();
    let response_sets_cookie = read_header(w!("Set-Cookie"), &mut response_headers_valid).is_some();
    let etag = read_header(w!("ETag"), &mut response_headers_valid);
    let last_modified = read_header(w!("Last-Modified"), &mut response_headers_valid);
    let digest_sha256 = match headers.as_ref() {
        Some(headers) => match response_header_any(
            headers,
            &[w!("Digest"), w!("Content-Digest"), w!("Repr-Digest")],
        ) {
            Ok(value) => value.and_then(|value| decide::parse_digest_sha256(&value)),
            Err(()) => {
                response_headers_valid = false;
                None
            }
        },
        None => None,
    };
    let size = read_header(w!("Content-Length"), &mut response_headers_valid)
        .and_then(|value| decide::parse_content_length(Some(&value)));
    let redirect_target = if status.is_some_and(|value| (300..=399).contains(&value)) {
        read_header(w!("Location"), &mut response_headers_valid).and_then(|location| {
            let base = url::Url::parse(&request_uri).ok()?;
            let joined = base.join(&location).ok()?;
            normalized_uri(joined.as_str())
        })
    } else {
        None
    };
    let request_headers = unsafe { request.Headers() };
    let request_headers_known = request_headers.is_ok();
    let (request_values_known, has_credentials) = match request_headers {
        Ok(headers) => match request_credentials(&headers) {
            Ok(value) => (true, value),
            Err(()) => (false, true),
        },
        Err(_) => (false, true),
    };
    let headers_known = request_headers_known && request_values_known && response_headers_valid;
    let method = if headers_known {
        let raw = take_uri(|ptr| unsafe { request.Method(ptr) });
        let raw = raw.trim().to_ascii_uppercase();
        (!raw.is_empty()).then_some(raw)
    } else {
        None
    };
    OBSERVATIONS.with(|observations| {
        observations.borrow_mut().record_response(
            tab,
            ResponseObservation {
                request_key,
                request_uri,
                method,
                request_has_credentials: has_credentials,
                headers_known,
                status,
                content_type,
                has_content_disposition,
                response_sets_cookie,
                etag,
                last_modified,
                digest_sha256,
                size,
                redirect_target,
                recorded_at_ms: now_ms(),
                used: false,
            },
        );
    });
    resolve_waiting(inner, tab);
}

fn response_chain_ready(tab: &str, key: &str, started_at_ms: u64) -> bool {
    OBSERVATIONS.with(|observations| {
        observations.borrow_mut().response_chain_ready(
            tab,
            key,
            started_at_ms,
            OBSERVATION_FRESHNESS,
        )
    })
}

/// Begin one download interception. Called from `DownloadStarting` on the UI
/// thread; the deferral keeps `args` mutable while the cookie probe and response
/// evidence settle.
pub(super) fn handle_download_starting(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &ICoreWebView2,
    args: &ICoreWebView2DownloadStartingEventArgs,
) {
    let _ = unsafe { args.SetHandled(true) };
    let _ = unsafe { args.SetCancel(true) };
    let Ok(operation) = (unsafe { args.DownloadOperation() }) else {
        return;
    };
    let raw_uri = take_uri(|ptr| unsafe { operation.Uri(ptr) });
    let Ok(operation_uri) = decide::validate_target_url(&raw_uri) else {
        inner.emit(DriverEvent::PermissionDenied {
            tab_id: tab.to_string(),
            kind: "download".to_string(),
        });
        return;
    };
    let Some(operation_key) = normalized_uri(&operation_uri) else {
        return;
    };
    let raw_path = take_uri(|ptr| unsafe { args.ResultFilePath(ptr) });
    let suggested = std::path::Path::new(&raw_path)
        .file_name()
        .and_then(|name| name.to_str());
    let suggested_name = decide::download_file_name(suggested, &operation_uri);
    let operation_mime = {
        let raw = take_uri(|ptr| unsafe { operation.MimeType(ptr) });
        let raw = raw.trim().to_string();
        (!raw.is_empty()).then_some(raw)
    };
    let operation_content_disposition = {
        let raw = take_uri(|ptr| unsafe { operation.ContentDisposition(ptr) });
        raw.split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"))
    };
    let mut total = 0i64;
    let _ = unsafe { operation.TotalBytesToReceive(&mut total) };
    let operation_size = (total > 0).then_some(total as u64);
    let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
        // Without a deferral the asynchronous identity probe cannot finish;
        // fail closed instead of guessing a public GET.
        inner.emit(DriverEvent::DownloadRejected {
            tab_id: tab.to_string(),
            url: operation_uri,
            reason: "unsupported-response".into(),
        });
        return;
    };
    let started_at_ms = now_ms();
    let claimed = OBSERVATIONS.with(|observations| {
        observations.borrow_mut().claim_request(
            tab,
            &operation_key,
            started_at_ms,
            OBSERVATION_FRESHNESS,
        )
    });
    let (request_fact, request_unknown) = match claimed.status {
        ClaimStatus::Ready => (claimed.observation, false),
        _ => (None, true),
    };
    let transfer_id = uuid::Uuid::new_v4().to_string();
    PENDING.with(|pending| {
        pending.borrow_mut().insert(
            transfer_id.clone(),
            PendingDownload {
                args: args.clone(),
                operation: operation.clone(),
                deferral: Some(deferral),
                tab: tab.to_string(),
                operation_uri: operation_uri.clone(),
                operation_key: operation_key.clone(),
                operation_mime,
                operation_content_disposition,
                operation_size,
                suggested_name,
                request_fact,
                request_unknown,
                cookies: None,
                started_at_ms,
            },
        );
    });
    start_cookie_probe(inner, webview, &transfer_id, &operation_uri);
    if !try_resolve(inner, &transfer_id) {
        schedule_retry(inner, &transfer_id, 0);
    }
}

fn start_cookie_probe(
    inner: &Arc<PlatformInner>,
    webview: &ICoreWebView2,
    transfer_id: &str,
    uri: &str,
) {
    let fallback = |inner: &Arc<PlatformInner>, transfer_id: &str| {
        set_cookies(inner, transfer_id, true);
    };
    let Ok(webview2) = webview.cast::<ICoreWebView2_2>() else {
        fallback(inner, transfer_id);
        return;
    };
    let Ok(manager) = (unsafe { webview2.CookieManager() }) else {
        fallback(inner, transfer_id);
        return;
    };
    let callback_inner = Arc::clone(inner);
    let callback_id = transfer_id.to_string();
    let handler = GetCookiesCompletedHandler::create(Box::new(
        move |result: windows::core::Result<()>,
              cookies: Option<ICoreWebView2CookieList>|
              -> windows::core::Result<()> {
            let has_cookie = match result {
                Ok(()) => cookies
                    .map(|list| {
                        let mut count = 0u32;
                        unsafe {
                            let _ = list.Count(&mut count);
                        }
                        count > 0
                    })
                    .unwrap_or(false),
                Err(_) => true,
            };
            set_cookies(&callback_inner, &callback_id, has_cookie);
            Ok(())
        },
    ));
    let wide = HSTRING::from(uri);
    if unsafe { manager.GetCookies(&wide, &handler) }.is_err() {
        fallback(inner, transfer_id);
    }
}

fn set_cookies(inner: &Arc<PlatformInner>, transfer_id: &str, has_cookie: bool) {
    let exists = PENDING.with(|pending| {
        let mut pending = pending.borrow_mut();
        match pending.get_mut(transfer_id) {
            Some(entry) => {
                entry.cookies = Some(Some(has_cookie));
                true
            }
            None => false,
        }
    });
    if exists {
        let _ = try_resolve(inner, transfer_id);
    }
}

fn resolve_waiting(inner: &Arc<PlatformInner>, tab: &str) {
    let ids: Vec<String> = PENDING.with(|pending| {
        pending
            .borrow()
            .iter()
            .filter(|(_, entry)| entry.tab == tab)
            .map(|(id, _)| id.clone())
            .collect()
    });
    for id in ids {
        let _ = try_resolve(inner, &id);
    }
}

fn try_resolve(inner: &Arc<PlatformInner>, transfer_id: &str) -> bool {
    let ready = PENDING.with(|pending| {
        pending.borrow().get(transfer_id).is_some_and(|entry| {
            entry.cookies.is_some()
                && response_chain_ready(&entry.tab, &entry.operation_key, entry.started_at_ms)
        })
    });
    if !ready {
        return false;
    }
    let entry = PENDING.with(|pending| pending.borrow_mut().remove(transfer_id));
    if let Some(entry) = entry {
        complete_pending(inner, entry);
    }
    true
}

fn schedule_retry(inner: &Arc<PlatformInner>, transfer_id: &str, step: u8) {
    let Some(app) = inner.app() else {
        return;
    };
    let inner = Arc::clone(inner);
    let id = transfer_id.to_string();
    let delay = Duration::from_millis(if step == 0 { 80 } else { 220 });
    let _ = std::thread::Builder::new()
        .name("taomni-win-download".into())
        .spawn(move || {
            std::thread::sleep(delay);
            let retry_inner = Arc::clone(&inner);
            let retry_id = id.clone();
            let _ = app.run_on_main_thread(move || on_retry(&retry_inner, &retry_id, step));
        });
}

fn on_retry(inner: &Arc<PlatformInner>, transfer_id: &str, step: u8) {
    let present = PENDING.with(|pending| pending.borrow().contains_key(transfer_id));
    if !present {
        return;
    }
    if try_resolve(inner, transfer_id) {
        return;
    }
    if step < RESPONSE_WAIT_STEPS {
        schedule_retry(inner, transfer_id, step + 1);
        return;
    }
    let entry = PENDING.with(|pending| pending.borrow_mut().remove(transfer_id));
    let Some(mut entry) = entry else {
        return;
    };
    // Cookies remained unproven at the deadline: keep the native response
    // engine-owned instead of risking an anonymous replay.
    if entry.cookies.is_none() {
        entry.cookies = Some(Some(true));
    }
    complete_pending(inner, entry);
}

fn release_deferral(entry: &mut PendingDownload) {
    if let Some(deferral) = entry.deferral.take() {
        let _ = unsafe { deferral.Complete() };
    }
}

fn reject_pending(inner: &Arc<PlatformInner>, mut entry: PendingDownload, reason: &str) {
    let _ = unsafe { entry.args.SetCancel(true) };
    release_deferral(&mut entry);
    inner.emit(DriverEvent::DownloadRejected {
        tab_id: entry.tab.clone(),
        url: entry.operation_uri.clone(),
        reason: reason.to_string(),
    });
}

fn observe(entry: &PendingDownload) -> Option<(InterceptionFacts, DownloadMetadata)> {
    let claimed = OBSERVATIONS.with(|observations| {
        observations.borrow_mut().claim_response_chain(
            &entry.tab,
            &entry.operation_key,
            entry.started_at_ms,
            OBSERVATION_FRESHNESS,
        )
    });
    let (response, redirected_chain) = claimed?;
    let request_fact = entry.request_fact.as_ref();
    // Without a unique readable request observation the method and
    // credentials stay unknown; never borrow the response's GET.
    let request_method = if entry.request_unknown {
        None
    } else {
        request_fact.and_then(|fact| fact.method.clone())
    };
    let methods_conflict = match (&request_method, &response.method) {
        (Some(left), Some(right)) => !left.eq_ignore_ascii_case(right),
        (None, _) => entry.request_unknown,
        (Some(_), None) => true,
    };
    let method = if methods_conflict {
        None
    } else {
        request_method
    };
    let request_has_credentials = entry.request_unknown
        || methods_conflict
        || request_fact.is_some_and(|fact| fact.has_credentials)
        || response.request_has_credentials
        || response.method.is_none();
    let was_redirect_target = OBSERVATIONS.with(|observations| {
        observations
            .borrow()
            .was_redirect_target(&entry.tab, &entry.operation_key)
    });
    let final_url = if was_redirect_target && !redirected_chain {
        // The download URL itself was reached via a redirect we cannot map
        // back to its origin; keep the final URI unknown so it stays
        // engine-owned rather than being guessed as a replay-safe GET.
        None
    } else {
        Some(response.request_uri.clone())
    };
    let content_type = response
        .content_type
        .clone()
        .or_else(|| entry.operation_mime.clone());
    let facts = InterceptionFacts {
        method,
        request_url: entry.operation_uri.clone(),
        final_url,
        status: response.status,
        content_type,
        request_has_credentials,
        response_sets_cookie: response.response_sets_cookie,
        has_content_disposition: response.has_content_disposition
            || entry.operation_content_disposition,
    };
    let metadata = DownloadMetadata {
        etag: response.etag,
        last_modified: response.last_modified,
        digest_sha256: response.digest_sha256,
        size: response.size.or(entry.operation_size),
    };
    Some((facts, metadata))
}

fn complete_pending(inner: &Arc<PlatformInner>, mut entry: PendingDownload) {
    let Some((facts, metadata)) = observe(&entry).or_else(|| attachment::capture(&entry)) else {
        reject_pending(inner, entry, "unsupported-response");
        return;
    };
    let site_cookies = match entry.cookies {
        Some(value) => value,
        None => None,
    };
    let plan = classify::plan_interception(&facts, site_cookies, &metadata, true);
    match plan {
        DownloadPlan::Reject { reason } => {
            reject_pending(inner, entry, reason);
        }
        DownloadPlan::ManagedGet(facts) => {
            let _ = unsafe { entry.args.SetCancel(true) };
            release_deferral(&mut entry);
            inner.emit(DriverEvent::DownloadRequested {
                tab_id: entry.tab.clone(),
                method: facts.method,
                suggested_name: entry.suggested_name.clone(),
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
                    reject_pending(inner, entry, "engine-unavailable");
                    return;
                }
            };
            let wide = HSTRING::from(temp_path.to_string_lossy().to_string());
            if unsafe { entry.args.SetResultFilePath(&wide) }.is_err() {
                let _ = std::fs::remove_file(&temp_path);
                reject_pending(inner, entry, "engine-unavailable");
                return;
            }
            let _ = unsafe { entry.args.SetCancel(false) };
            ENGINES.with(|engines| {
                engines.borrow_mut().insert(
                    transfer_id.clone(),
                    WinEngine {
                        operation: entry.operation.clone(),
                        temp_path,
                    },
                );
            });
            release_deferral(&mut entry);
            inner.emit(DriverEvent::DownloadRequested {
                tab_id: entry.tab.clone(),
                method: facts.method,
                suggested_name: entry.suggested_name.clone(),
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

fn interrupt_failure(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> Option<&'static str> {
    if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN
    {
        None
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN
    {
        Some("auth-expired")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE
    {
        Some("storage")
    } else {
        Some("network")
    }
}

/// Snapshot one engine-managed capture on the UI thread.
pub(super) fn engine_status(transfer_id: &str) -> EngineDownloadStatus {
    ENGINES.with(|engines| {
        let engines = engines.borrow();
        let Some(entry) = engines.get(transfer_id) else {
            return unknown_status();
        };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let mut received = 0i64;
        let mut total = 0i64;
        unsafe {
            let _ = entry.operation.State(&mut state);
            let _ = entry.operation.BytesReceived(&mut received);
            let _ = entry.operation.TotalBytesToReceive(&mut total);
        }
        let mut failure = None;
        let mapped = if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
            EngineDownloadState::Finished
        } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
            unsafe {
                let _ = entry.operation.InterruptReason(&mut reason);
            }
            if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
                || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN
            {
                EngineDownloadState::Cancelled
            } else {
                failure = interrupt_failure(reason).map(str::to_string);
                EngineDownloadState::Failed
            }
        } else if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            EngineDownloadState::Running
        } else {
            EngineDownloadState::Unknown
        };
        EngineDownloadStatus {
            state: mapped,
            received_bytes: received.max(0) as u64,
            total_bytes: (total > 0).then_some(total as u64),
            failure,
        }
    })
}

/// Abort one engine-managed capture and remove its private temp on the UI
/// thread. Idempotent for unknown ids.
pub(super) fn engine_cancel(transfer_id: &str) {
    let removed = ENGINES.with(|engines| engines.borrow_mut().remove(transfer_id));
    if let Some(entry) = removed {
        let _ = unsafe { entry.operation.Cancel() };
        let _ = std::fs::remove_file(&entry.temp_path);
    }
}

/// Abort every live capture (network block / teardown).
pub(super) fn engine_cancel_all() {
    let ids: Vec<String> = ENGINES.with(|engines| engines.borrow().keys().cloned().collect());
    for id in ids {
        engine_cancel(&id);
    }
}

/// Drop cached request/response observations for a closed tab.
pub(super) fn prune_tab(tab: &str) {
    OBSERVATIONS.with(|observations| observations.borrow_mut().prune_tab(tab));
}
