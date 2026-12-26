//! WKWebView delegates for the macOS browser adapter (R01).
//!
//! Delegate classes are Objective-C objects owned by `MainThreadOnly` and
//! retained by each `ViewEntry` (WKWebView delegates are weak). Every callback
//! re-validates the target and records the tab identity; no remote page can
//! open engine windows, receive permissions, trigger native writes or navigate
//! to reserved/unsupported targets.

use super::super::decide::{self, LoadFailureKind, WindowNavType};
use super::PlatformInner;
use super::state;
use crate::browser::driver::DriverEvent;
use crate::browser::model::BrowserError;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DeclaredClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{NSError, NSObjectProtocol, NSString, NSURLRequest};
use objc2_web_kit::{
    WKDownload, WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate,
    WKNavigationResponse, WKNavigationResponsePolicy, WKWebView,
};
use std::sync::Arc;

mod document;
mod intake;
mod policy;
mod ui;
pub(super) use document::quarantine_unadmitted;
use document::{emit_history, emit_title, refresh_page, reject_document};
pub(in crate::browser::platform::macos) use ui::{DownloadDelegate, UiDelegate};

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

pub(in crate::browser::platform::macos) fn webview_url(webview: &WKWebView) -> String {
    unsafe {
        webview
            .URL()
            .and_then(|url| url.absoluteString())
            .map(|value| value.to_string())
            .unwrap_or_default()
    }
}

pub(super) fn action_request(action: &WKNavigationAction) -> Retained<NSURLRequest> {
    unsafe { action.request() }
}

pub(super) fn request_url(request: &NSURLRequest) -> String {
    request
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|value| value.to_string())
        .unwrap_or_default()
}

/// Observed native request method; `None` when the engine did not expose it.
/// Callers must never substitute `GET` for a missing method.
/// An inherited/opaque/unknown frame is not the visible top page. Use the
/// native security origin (not the request URL or Referer) when available.
pub(super) fn source_origin(action: &WKNavigationAction) -> Option<String> {
    let frame = unsafe { action.sourceFrame() }?;
    let origin = unsafe { frame.securityOrigin() };
    let scheme = unsafe { origin.protocol() }.to_string();
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let mut url = url::Url::parse(&format!("{scheme}://placeholder.invalid/")).ok()?;
    let host = unsafe { origin.host() }.to_string();
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        url.set_ip_host(ip).ok()?;
    } else {
        url.set_host(Some(&host)).ok()?;
    }
    let port = u16::try_from(unsafe { origin.port() }).ok()?;
    url.set_port((port != 0).then_some(port)).ok()?;
    Some(url.origin().ascii_serialization())
}

pub(super) fn request_method_opt(request: &NSURLRequest) -> Option<String> {
    request
        .HTTPMethod()
        .map(|method| method.to_string().to_ascii_uppercase())
        .filter(|method| !method.is_empty())
}

/// Whether the native request carries credentials in exposed headers. Cookie
/// names/values are never retained; only their presence is observed.
pub(super) fn request_credentials(request: &NSURLRequest) -> bool {
    let Some(headers) = request.allHTTPHeaderFields() else {
        return false;
    };
    ["Cookie", "Authorization", "Proxy-Authorization"]
        .iter()
        .any(|name| headers.objectForKey(&NSString::from_str(name)).is_some())
}

pub(super) fn nav_type(action: &WKNavigationAction) -> objc2_web_kit::WKNavigationType {
    unsafe { action.navigationType() }
}

pub(super) fn is_gesture(nav: objc2_web_kit::WKNavigationType) -> bool {
    nav != objc2_web_kit::WKNavigationType::Other
}

pub(super) fn window_nav_type(nav: objc2_web_kit::WKNavigationType) -> WindowNavType {
    use objc2_web_kit::WKNavigationType;
    if nav == WKNavigationType::LinkActivated {
        WindowNavType::Link
    } else if nav == WKNavigationType::FormSubmitted || nav == WKNavigationType::FormResubmitted {
        WindowNavType::Form
    } else {
        WindowNavType::Other
    }
}

fn map_ns_error(error: &NSError, blocked: bool, route_is_proxy: bool) -> BrowserError {
    if blocked {
        return decide::map_load_failure(LoadFailureKind::Policy, route_is_proxy);
    }
    let code = error.code() as i64;
    let kind = if code == -999 {
        LoadFailureKind::Cancelled
    } else if code == -1001 {
        LoadFailureKind::Timeout
    } else if error.domain().to_string() == "NSURLErrorDomain" && (-1206..=-1200).contains(&code) {
        LoadFailureKind::Tls
    } else if code == -1002 {
        LoadFailureKind::UnknownProtocol
    } else if code == -1003 && error.domain().to_string().contains("Proxy") {
        LoadFailureKind::Proxy
    } else {
        LoadFailureKind::Network
    };
    let mapped = decide::map_load_failure(kind, route_is_proxy);
    if mapped.code != crate::browser::model::ErrorCode::TlsFailed {
        return mapped;
    }
    match code {
        -1201 => mapped.detail("cert-date"),
        -1202 | -1203 => mapped.detail("cert-untrusted"),
        -1204 => mapped.detail("cert-not-yet-valid"),
        -1205 | -1206 => mapped.detail("cert-client"),
        _ => mapped,
    }
}

fn fail_event(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    navigation: &WKNavigation,
    error: &NSError,
) {
    let deferred = state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, webview)
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return None;
        }
        if entry.runtime.issuing {
            // Synchronous failure before loadRequest returns its WKNavigation:
            // bind the object to a logical id and defer until the returned
            // object matches this exact identity.
            let navigation_id = entry.resolve_or_register_failure(navigation)?;
            if entry.runtime.deferred_failures.len() >= 8 {
                entry.runtime.navigation.saturate();
                return None;
            }
            entry
                .runtime
                .deferred_failures
                .push((navigation_id, error.retain()));
            return Some((true, 0));
        }
        // Unknown/never-admitted navigation objects are ignored (fail closed);
        // no logical id or URL equality is invented for them.
        let navigation_id = entry.navigation_object_id(navigation)?;
        Some((false, navigation_id))
    })
    .flatten();
    let Some((deferred, navigation_id)) = deferred else {
        return;
    };
    if deferred {
        return;
    }
    fail_event_with_id(inner, tab, webview, navigation_id, error);
}

pub(super) fn fail_event_with_id(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    navigation_id: u64,
    error: &NSError,
) {
    let reported = error
        .userInfo()
        .objectForKey(unsafe { objc2_foundation::NSURLErrorFailingURLStringErrorKey })
        .and_then(|value| {
            value
                .downcast_ref::<NSString>()
                .map(|text| text.to_string())
        });
    let Some((view_epoch, blocked, url)) =
        state::with_view(inner.id, tab, |entry| -> Option<(u64, bool, String)> {
            if !std::ptr::eq(&*entry.webview, webview)
                || entry.runtime.crashed
                || entry.runtime.document_guard.quarantined()
            {
                return None;
            }
            let current = entry.runtime.view_epoch;
            let target = entry
                .runtime
                .navigation
                .failing_target(current, Some(navigation_id), reported.as_deref())
                .unwrap_or_default();
            entry
                .runtime
                .response_expectations
                .finish_navigation(navigation_id);
            entry.runtime.navigation_ids.retire(navigation_id);
            let view_epoch = entry
                .runtime
                .navigation
                .accept_failure(current, Some(navigation_id))?;
            entry.runtime.active_navigation = None;
            entry.runtime.history.clear_selection();
            entry.runtime.failed_load = true;
            Some((
                view_epoch,
                std::mem::take(&mut entry.runtime.blocked_nav),
                target,
            ))
        })
        .flatten()
    else {
        return;
    };
    let mapped = map_ns_error(error, blocked, inner.route_is_proxy());
    // During provisional failures WKWebView.URL can be nil or refer to the
    // previous document. Preserve the validated failing target for Retry.
    inner.emit_view(
        view_epoch,
        DriverEvent::LoadFailed {
            tab_id: tab.to_string(),
            url,
            is_main_frame: true,
            error: mapped,
        },
    );
}

// ---------------------------------------------------------------------------
// Navigation delegate
// ---------------------------------------------------------------------------

pub(super) struct NavigationIvars {
    pub inner: Arc<PlatformInner>,
    pub tab_id: String,
    pub download_delegate: Retained<DownloadDelegate>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = NavigationIvars]
    pub(super) struct NavigationDelegate;

    unsafe impl NSObjectProtocol for NavigationDelegate {}

    impl NavigationDelegate {
        // WKWebView publishes title and same-document URL changes separately
        // from navigation callbacks, including after didFinishNavigation.
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_page(
            &self,
            _key: &NSString,
            view: &WKWebView,
            _change: &NSObject,
            _context: *mut std::ffi::c_void,
        ) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let identity = view as *const WKWebView as usize;
            // KVO may fire inside a view mutation. Read current properties
            // after it returns, provided this is still the registered view.
            dispatch2::DispatchQueue::main().exec_async(move || {
                let current = state::with_view(inner.id, &tab, |entry| {
                    (!entry.runtime.crashed
                        && !entry.runtime.failed_load
                        && !entry.runtime.document_guard.quarantined()
                        && Retained::as_ptr(&entry.webview) as usize == identity)
                        .then(|| entry.webview.clone())
                }).flatten();
                if let Some(view) = current {
                    refresh_page(&inner, &tab, &view);
                }
            });
        }
    }

    unsafe impl WKNavigationDelegate for NavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn navigation_policy(
            &self,
            webview: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            policy::handle_navigation_policy(self, webview, action, handler);
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn navigation_response(
            &self,
            webview: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::Block<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            policy::handle_navigation_response(self, webview, response, handler);
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, webview: &WKWebView, navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let fallback = webview_url(webview);
            let started = state::with_view(inner.id, &tab, |entry| {
                if !std::ptr::eq(&*entry.webview, webview)
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return None;
                }
                if entry.runtime.issuing {
                    let id = entry.register_navigation(navigation)?;
                    if entry.runtime.deferred_starts.len() >= 8 {
                        entry.runtime.navigation.saturate();
                        return None;
                    }
                    entry.runtime.deferred_starts.push((id, fallback.clone()));
                    return None;
                }
                entry.admit_started_navigation(navigation, &fallback)
            })
            .flatten();
            if started.is_none() && state::with_view(inner.id, &tab, |entry| {
                std::ptr::eq(&*entry.webview, webview) && entry.runtime.navigation.is_saturated()
                    && entry.navigation_object_id(navigation).is_none()
            }).unwrap_or(false) {
                quarantine_unadmitted(&inner, &tab, webview);
                return;
            }
            if let Some(start) = started {
                inner.emit_view(
                    start.epoch,
                    DriverEvent::LoadStarted {
                        tab_id: tab,
                        url: start.url,
                        is_main_frame: true,
                        method: start.method,
                        user_gesture: start.user_gesture,
                        is_redirect: false,
                    },
                );
            }
        }

        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn did_redirect(&self, webview: &WKWebView, navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let url = webview_url(webview);
            let uri_key = state::navigation_uri_key(&url);
            let epoch = state::with_view(inner.id, &tab, |entry| {
                if !std::ptr::eq(&*entry.webview, webview)
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return None;
                }
                let id = entry.navigation_object_id(navigation)?;
                let epoch = entry.runtime.view_epoch;
                if !entry
                    .runtime
                    .navigation
                    .admit_redirect(epoch, id, Some(uri_key))
                {
                    return None;
                }
                entry.retain_active_navigation(navigation);
                entry.runtime.history.redirected(id);
                Some(epoch)
            })
            .flatten();
            let Some(view_epoch) = epoch else {
                return;
            };
            if let Ok(valid) = decide::validate_target_url(&url) {
                inner.emit_view(
                    view_epoch,
                    DriverEvent::LoadStarted {
                        tab_id: tab,
                        url: valid,
                        is_main_frame: true,
                        method: None,
                        user_gesture: false,
                        is_redirect: true,
                    },
                );
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, webview: &WKWebView, navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let url = webview_url(webview);
            enum CommitOutcome {
                Ignore,
                Invalid,
                Unadmitted,
                Committed(u64, String),
            }
            let committed = state::with_view(inner.id, &tab, |entry| {
                if !std::ptr::eq(&*entry.webview, webview)
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return CommitOutcome::Ignore;
                }
                let Ok(valid) = decide::validate_target_url(&url) else {
                    // Actual current top-level document is invalid: quarantine
                    // independently of navigation-id/commit identity gates.
                    return CommitOutcome::Invalid;
                };
                let Some(id) = entry.navigation_object_id(navigation) else {
                    return if entry.runtime.navigation.is_saturated() { CommitOutcome::Unadmitted } else { CommitOutcome::Ignore };
                };
                let epoch = entry.runtime.view_epoch;
                let Some(epoch) = entry.runtime.navigation.accept_commit(epoch, Some(id)) else {
                    return CommitOutcome::Ignore;
                };
                entry.runtime.response_expectations.finish_navigation(id);
                entry.retain_active_navigation(navigation);
                entry.runtime.document_guard.development_origin.committed(&valid);
                entry.runtime.document_guard.accept_web_document();
                entry.runtime.uri = valid.clone();
                entry.runtime.history.committed(webview, id, &valid);
                entry.runtime.failed_load = false;
                CommitOutcome::Committed(epoch, valid)
            })
            .unwrap_or(CommitOutcome::Ignore);
            let (view_epoch, valid) = match committed {
                CommitOutcome::Committed(epoch, valid) => (epoch, valid),
                CommitOutcome::Invalid => {
                    reject_document(&inner, &tab, webview, &url);
                    return;
                }
                CommitOutcome::Unadmitted => { quarantine_unadmitted(&inner, &tab, webview); return; }
                CommitOutcome::Ignore => return,
            };
            inner.emit_view(
                view_epoch,
                DriverEvent::UriChanged {
                    tab_id: tab.clone(),
                    url: valid.clone(),
                    is_main_frame: true,
                },
            );
            inner.emit_view(
                view_epoch,
                DriverEvent::LoadCommitted {
                    tab_id: tab.clone(),
                    url: valid,
                },
            );
            emit_history(&inner, &tab, webview);
            emit_title(&inner, &tab, webview);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, webview: &WKWebView, navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let url = webview_url(webview);
            enum FinishOutcome {
                Ignore,
                Invalid,
                Finished(u64, String),
            }
            let finished = state::with_view(inner.id, &tab, |entry| {
                if !std::ptr::eq(&*entry.webview, webview)
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return FinishOutcome::Ignore;
                }
                let Ok(valid) = decide::validate_target_url(&url) else {
                    return FinishOutcome::Invalid;
                };
                let Some(id) = entry.navigation_object_id(navigation) else {
                    return FinishOutcome::Ignore;
                };
                let epoch = entry.runtime.view_epoch;
                let Some(epoch) = entry.runtime.navigation.accept_finish(epoch, Some(id)) else {
                    return FinishOutcome::Ignore;
                };
                entry.runtime.response_expectations.finish_navigation(id);
                entry.retain_active_navigation(navigation);
                entry.runtime.document_guard.development_origin.committed(&valid);
                entry.runtime.document_guard.accept_web_document();
                entry.runtime.history.committed(webview, id, &valid);
                FinishOutcome::Finished(epoch, valid)
            })
            .unwrap_or(FinishOutcome::Ignore);
            let (view_epoch, valid) = match finished {
                FinishOutcome::Finished(epoch, valid) => (epoch, valid),
                FinishOutcome::Invalid => {
                    reject_document(&inner, &tab, webview, &url);
                    return;
                }
                FinishOutcome::Ignore => return,
            };
            inner.emit_view(
                view_epoch,
                DriverEvent::LoadFinished {
                    tab_id: tab.clone(),
                    url: valid,
                },
            );
            emit_history(&inner, &tab, webview);
            emit_title(&inner, &tab, webview);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            webview: &WKWebView,
            navigation: &WKNavigation,
            error: &NSError,
        ) {
            fail_event(
                &self.ivars().inner,
                &self.ivars().tab_id,
                webview,
                navigation,
                error,
            );
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, webview: &WKWebView, navigation: &WKNavigation, error: &NSError) {
            fail_event(
                &self.ivars().inner,
                &self.ivars().tab_id,
                webview,
                navigation,
                error,
            );
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_terminated(&self, webview: &WKWebView) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let crashed = state::with_view(inner.id, &tab, |entry| {
                if !std::ptr::eq(&*entry.webview, webview)
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return None;
                }
                entry.runtime.document_guard.invalidate_download();
                entry.runtime.crashed = true;
                Some(entry.runtime.view_epoch)
            })
            .flatten();
            if let Some(view_epoch) = crashed {
                inner.emit_view(view_epoch, DriverEvent::ProcessTerminated { tab_id: tab });
            }
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(
            &self,
            webview: &WKWebView,
            action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            intake::attach_action(self, webview, action, download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(
            &self,
            webview: &WKWebView,
            response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            intake::attach_response(self, webview, response, download);
        }
    }
);

impl NavigationDelegate {
    pub(super) fn new(
        inner: Arc<PlatformInner>,
        tab_id: String,
        download_delegate: Retained<DownloadDelegate>,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let delegate = mtm.alloc::<Self>().set_ivars(NavigationIvars {
            inner,
            tab_id,
            download_delegate,
        });
        unsafe { msg_send![super(delegate), init] }
    }
}
