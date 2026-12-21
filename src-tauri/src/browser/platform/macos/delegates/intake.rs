//! Policy-time download intake evidence bound to the originating native
//! action/response object and current admitted document identity.

use super::super::{PlatformInner, downloads};
use super::{NavigationDelegate, action_request, request_method_opt, request_url};
use objc2::DeclaredClass;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSURLResponse;
use objc2_web_kit::{WKDownload, WKNavigationAction, WKNavigationResponse, WKWebView};

pub(super) fn action_intake_key(action: &WKNavigationAction) -> String {
    let request = action_request(action);
    let method = request_method_opt(&request)
        .unwrap_or_default()
        .to_ascii_uppercase();
    let uri = request_url(&request);
    format!("{method} {uri}")
}

pub(super) fn response_intake_key(response: &WKNavigationResponse) -> String {
    let ns_response: Retained<NSURLResponse> = unsafe { response.response() };
    ns_response
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|value| value.to_string())
        .unwrap_or_default()
}

pub(super) fn remember_action_origin(
    inner: &std::sync::Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    action: &WKNavigationAction,
    origin: crate::browser::platform::navigation::ViewOrigin,
) -> bool {
    let key = action as *const WKNavigationAction as usize;
    let request_key = action_intake_key(action);
    downloads::remember_action_intent(inner, tab, webview, key, &request_key, origin, action)
}

pub(super) fn remember_response_origin(
    inner: &std::sync::Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    response: &WKNavigationResponse,
    origin: crate::browser::platform::navigation::ViewOrigin,
) -> bool {
    let key = response as *const WKNavigationResponse as usize;
    let response_key = response_intake_key(response);
    downloads::remember_response_intent(inner, tab, webview, key, &response_key, origin, response)
}

pub(super) fn attach_action(
    delegate: &NavigationDelegate,
    webview: &WKWebView,
    action: &WKNavigationAction,
    download: &WKDownload,
) {
    let key = action as *const WKNavigationAction as usize;
    let request_key = action_intake_key(action);
    if !downloads::bind_action_origin(
        &delegate.ivars().inner,
        &delegate.ivars().tab_id,
        webview,
        key,
        &request_key,
        download,
    ) {
        unsafe { download.cancel(None) };
        return;
    }
    let download_delegate = delegate.ivars().download_delegate.clone();
    let proto = ProtocolObject::from_ref(&*download_delegate);
    unsafe { download.setDelegate(Some(proto)) };
}

pub(super) fn attach_response(
    delegate: &NavigationDelegate,
    webview: &WKWebView,
    response: &WKNavigationResponse,
    download: &WKDownload,
) {
    let key = response as *const WKNavigationResponse as usize;
    let response_key = response_intake_key(response);
    if !downloads::bind_response_origin(
        &delegate.ivars().inner,
        &delegate.ivars().tab_id,
        webview,
        key,
        &response_key,
        download,
    ) {
        unsafe { download.cancel(None) };
        return;
    }
    let download_delegate = delegate.ivars().download_delegate.clone();
    let proto = ProtocolObject::from_ref(&*download_delegate);
    unsafe { download.setDelegate(Some(proto)) };
}
