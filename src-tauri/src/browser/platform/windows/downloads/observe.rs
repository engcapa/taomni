//! Origin-bound WebView2 resource observation recording for download identity.

use super::super::super::decide;
use super::super::PlatformInner;
use super::super::handlers::take_uri;
use super::super::view_guard::current_download_origin;
use super::{
    OBSERVATION_FRESHNESS, OBSERVATIONS, normalized_uri, now_ms, request_credentials,
    resolve_waiting, response_header, response_header_any,
};
use crate::browser::download::observation::{RequestObservation, ResponseObservation};
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{PCWSTR, PWSTR, w};

/// Record request method/credential presence from `WebResourceRequested`.
pub(crate) fn record_request(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &ICoreWebView2,
    request: &ICoreWebView2WebResourceRequest,
) {
    let Some(origin) = current_download_origin(inner, tab, webview) else {
        return;
    };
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
                origin,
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
pub(crate) fn record_response(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &ICoreWebView2,
    args: &ICoreWebView2WebResourceResponseReceivedEventArgs,
) {
    let Some(origin) = current_download_origin(inner, tab, webview) else {
        return;
    };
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
                origin: origin.clone(),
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
    resolve_waiting(inner, tab, &origin);
}
