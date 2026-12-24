//! Verify the actual WKWebView store and the exact per-installation proxy
//! object. WKWebsiteDataStore copies the NSArray, not its members. If a
//! runtime cannot return the installed member, refuse; don't accept any
//! single proxy merely because the array length happens to be one.
use super::super::{PlatformInner, proxy_failed, state};
use crate::browser::model::BrowserError;
use objc2::{
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol},
};
use objc2_foundation::NSArray;
use objc2_web_kit::{WKWebView, WKWebsiteDataStore};

pub(super) fn verify_proxy(
    store: &WKWebsiteDataStore,
    expected: Option<&NSObject>,
) -> Result<(), BrowserError> {
    if !store.respondsToSelector(objc2::sel!(proxyConfigurations)) {
        return Err(proxy_failed("proxy-routes-unavailable"));
    }
    let installed: Option<Retained<NSArray<NSObject>>> =
        unsafe { objc2::msg_send![store, proxyConfigurations] };
    let actual = installed.as_ref().and_then(|a| a.firstObject());
    let equal = expected
        .zip(actual.as_deref())
        .is_some_and(|(a, b)| std::ptr::eq(a, b));
    if super::super::route_proof::configuration_matches(
        expected.is_some(),
        installed.as_ref().map(|a| a.count()),
        equal,
    ) {
        Ok(())
    } else {
        Err(proxy_failed("proxy-configuration"))
    }
}

pub(in crate::browser::platform::macos) fn verify_view_binding(
    inner: &PlatformInner,
    webview: &WKWebView,
) -> Result<(), BrowserError> {
    let info = state::store_get(inner.id).ok_or_else(|| proxy_failed("proxy-store-unavailable"))?;
    let actual = unsafe { webview.configuration().websiteDataStore() };
    if !std::ptr::eq(&*actual, &*info.store) || !inner.owns_route_installation(&info.route_key) {
        return Err(proxy_failed("proxy-view-binding"));
    }
    verify_proxy(&actual, info.proxy_object.as_deref())
}

/// Object identity proves installation, not transport. In particular, an
/// HTTP CONNECT configuration was observed delivering a plain loopback
/// document directly. Refuse that destination before handing it to WebKit.
pub(in crate::browser::platform::macos) fn verify_navigation_binding(
    inner: &PlatformInner,
    webview: &WKWebView,
    uri: &str,
) -> Result<(), BrowserError> {
    verify_view_binding(inner, webview)?;
    let route = inner.route.lock().map_err(|_| proxy_failed("route"))?;
    let lease = route
        .lease
        .as_ref()
        .ok_or_else(|| proxy_failed("route-unset"))?;
    let kind = lease.endpoint.as_ref().map(|endpoint| endpoint.kind);
    if taomni_browser_routing::address_space::wk_requires_loopback_proof(uri, kind) {
        return Err(proxy_failed("proxy-loopback-unverified"));
    }
    Ok(())
}
