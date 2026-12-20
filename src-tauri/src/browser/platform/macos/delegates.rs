//! WKWebView delegates for the macOS browser adapter (R01).
//!
//! Delegate classes are Objective-C objects owned by `MainThreadOnly` and
//! retained by each `ViewEntry` (WKWebView delegates are weak). Every callback
//! re-validates the target and records the tab identity; no remote page can
//! open engine windows, receive permissions, trigger native writes or navigate
//! to reserved/unsupported targets.

use super::super::decide::{
    self, LoadFailureKind, NavigationVerdict, NewWindowAction, NewWindowVerdict, WindowNavType,
};
use super::PlatformInner;
use super::state::{self, PendingNav};
use crate::browser::driver::DriverEvent;
use crate::browser::model::BrowserError;
use crate::browser::policy;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, ProtocolObject};
use objc2::{DeclaredClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{
    NSArray, NSError, NSObjectProtocol, NSString, NSURL, NSURLRequest, NSURLResponse,
};
use objc2_web_kit::{
    WKDownload, WKDownloadDelegate, WKFrameInfo, WKMediaCaptureType, WKNavigation,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKOpenPanelParameters, WKPermissionDecision, WKSecurityOrigin,
    WKUIDelegate, WKWebView, WKWebViewConfiguration, WKWindowFeatures,
};
use std::ptr::null_mut;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn webview_url(webview: &WKWebView) -> String {
    unsafe {
        webview
            .URL()
            .and_then(|url| url.absoluteString())
            .map(|value| value.to_string())
            .unwrap_or_default()
    }
}

fn action_request(action: &WKNavigationAction) -> Retained<NSURLRequest> {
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

fn nav_type(action: &WKNavigationAction) -> objc2_web_kit::WKNavigationType {
    unsafe { action.navigationType() }
}

fn is_gesture(nav: objc2_web_kit::WKNavigationType) -> bool {
    nav != objc2_web_kit::WKNavigationType::Other
}

fn window_nav_type(nav: objc2_web_kit::WKNavigationType) -> WindowNavType {
    use objc2_web_kit::WKNavigationType;
    if nav == WKNavigationType::LinkActivated {
        WindowNavType::Link
    } else if nav == WKNavigationType::FormSubmitted || nav == WKNavigationType::FormResubmitted {
        WindowNavType::Form
    } else {
        WindowNavType::Other
    }
}

fn emit_history(inner: &Arc<PlatformInner>, tab: &str, webview: &WKWebView) {
    let (back, forward) = unsafe { (webview.canGoBack(), webview.canGoForward()) };
    inner.emit(DriverEvent::HistoryChanged {
        tab_id: tab.to_string(),
        can_go_back: back,
        can_go_forward: forward,
    });
}

fn emit_title(inner: &Arc<PlatformInner>, tab: &str, webview: &WKWebView) {
    let title = unsafe {
        webview
            .title()
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    let changed = state::with_view(inner.id, tab, |entry| {
        if entry.runtime.last_title == title {
            false
        } else {
            entry.runtime.last_title = title.clone();
            true
        }
    })
    .unwrap_or(false);
    if changed {
        inner.emit(DriverEvent::TitleChanged {
            tab_id: tab.to_string(),
            title,
        });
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
    } else if (-1206..=-1200).contains(&code) {
        LoadFailureKind::Tls
    } else if code == -1002 {
        LoadFailureKind::UnknownProtocol
    } else if code == -1003 && error.domain().to_string().contains("Proxy") {
        LoadFailureKind::Proxy
    } else {
        LoadFailureKind::Network
    };
    decide::map_load_failure(kind, route_is_proxy)
}

fn fail_event(inner: &Arc<PlatformInner>, tab: &str, webview: &WKWebView, error: &NSError) {
    let blocked = state::with_view(inner.id, tab, |entry| {
        entry.runtime.failed_load = true;
        std::mem::take(&mut entry.runtime.blocked_nav)
    })
    .unwrap_or(false);
    let mapped = map_ns_error(error, blocked, inner.route_is_proxy());
    // During provisional failures WKWebView.URL can be nil or refer to the
    // previous document. Preserve the validated failing target for Retry.
    let mut url = error
        .userInfo()
        .objectForKey(unsafe { objc2_foundation::NSURLErrorFailingURLStringErrorKey })
        .and_then(|value| {
            value
                .downcast_ref::<NSString>()
                .map(|text| text.to_string())
        })
        .and_then(|target| decide::validate_target_url(&target).ok())
        .unwrap_or_else(|| webview_url(webview));
    if decide::validate_target_url(&url).is_err() {
        url =
            state::with_view(inner.id, tab, |entry| entry.runtime.uri.clone()).unwrap_or_default();
    }
    inner.emit(DriverEvent::LoadFailed {
        tab_id: tab.to_string(),
        url,
        is_main_frame: true,
        error: mapped,
    });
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
                    (!entry.runtime.crashed && !entry.runtime.failed_load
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
            handle_navigation_policy(self, webview, action, handler);
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn navigation_response(
            &self,
            webview: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::Block<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            handle_navigation_response(self, webview, response, handler);
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let (url, method, gesture) = state::with_view(inner.id, &tab, |entry| {
                entry.runtime.find_request = None;
                let pending = entry.runtime.pending_nav.take();
                entry.runtime.failed_load = false;
                (
                    pending
                        .as_ref()
                        .map(|nav| nav.uri.clone())
                        .unwrap_or_else(|| webview_url(webview)),
                    pending
                        .as_ref()
                        .map(|nav| nav.method.clone())
                        .filter(|method| !method.is_empty()),
                    pending
                        .as_ref()
                        .map(|nav| nav.user_gesture)
                        .unwrap_or(false),
                )
            })
            .unwrap_or_else(|| (webview_url(webview), None, false));
            if let Ok(valid) = decide::validate_target_url(&url) {
                inner.emit(DriverEvent::LoadStarted {
                    tab_id: tab,
                    url: valid,
                    is_main_frame: true,
                    method,
                    user_gesture: gesture,
                    is_redirect: false,
                });
            }
        }

        #[unsafe(method(webView:didReceiveServerRedirectForProvisionalNavigation:))]
        fn did_redirect(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let url = webview_url(webview);
            if let Ok(valid) = decide::validate_target_url(&url) {
                inner.emit(DriverEvent::LoadStarted {
                    tab_id: tab,
                    url: valid,
                    is_main_frame: true,
                    method: None,
                    user_gesture: false,
                    is_redirect: true,
                });
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let url = webview_url(webview);
            if let Ok(valid) = decide::validate_target_url(&url) {
                state::with_view(inner.id, &tab, |entry| {
                    entry.runtime.uri = valid.clone();
                    entry.runtime.failed_load = false;
                });
                inner.emit(DriverEvent::UriChanged {
                    tab_id: tab.clone(),
                    url: valid.clone(),
                    is_main_frame: true,
                });
                inner.emit(DriverEvent::LoadCommitted {
                    tab_id: tab.clone(),
                    url: valid,
                });
                emit_history(&inner, &tab, webview);
                emit_title(&inner, &tab, webview);
            } else if decide::classify_navigation_url(&url) != NavigationVerdict::AllowBlank {
                inner.emit(DriverEvent::DocumentRejected { tab_id: tab });
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, webview: &WKWebView, _navigation: &WKNavigation) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            let url = webview_url(webview);
            if let Ok(valid) = decide::validate_target_url(&url) {
                inner.emit(DriverEvent::LoadFinished {
                    tab_id: tab.clone(),
                    url: valid,
                });
                emit_history(&inner, &tab, webview);
                emit_title(&inner, &tab, webview);
            } else if decide::classify_navigation_url(&url) != NavigationVerdict::AllowBlank {
                inner.emit(DriverEvent::DocumentRejected { tab_id: tab });
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            webview: &WKWebView,
            _navigation: &WKNavigation,
            error: &NSError,
        ) {
            fail_event(&self.ivars().inner, &self.ivars().tab_id, webview, error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, webview: &WKWebView, _navigation: &WKNavigation, error: &NSError) {
            fail_event(&self.ivars().inner, &self.ivars().tab_id, webview, error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_terminated(&self, _webview: &WKWebView) {
            let inner = self.ivars().inner.clone();
            let tab = self.ivars().tab_id.clone();
            state::with_view(inner.id, &tab, |entry| {
                entry.runtime.crashed = true;
            });
            inner.emit(DriverEvent::ProcessTerminated { tab_id: tab });
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(
            &self,
            _webview: &WKWebView,
            _action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            attach_download_delegate(self, download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(
            &self,
            _webview: &WKWebView,
            _response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            attach_download_delegate(self, download);
        }
    }
);

fn refresh_page(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView) {
    if unsafe { view.isLoading() } {
        return;
    }
    let Ok(url) = decide::validate_target_url(&webview_url(view)) else {
        return;
    };
    let changed = state::with_view(inner.id, tab, |entry| {
        if entry.runtime.uri == url || entry.runtime.pending_nav.is_some() {
            return false;
        }
        entry.runtime.uri = url.clone();
        true
    });
    if changed == Some(true) {
        inner.emit(DriverEvent::UriChanged {
            tab_id: tab.to_string(),
            url,
            is_main_frame: true,
        });
        emit_history(inner, tab, view);
    }
    emit_title(inner, tab, view);
}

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

fn attach_download_delegate(delegate: &NavigationDelegate, download: &WKDownload) {
    let download_delegate = delegate.ivars().download_delegate.clone();
    let proto = ProtocolObject::from_ref(&*download_delegate);
    unsafe { download.setDelegate(Some(proto)) };
}

fn handle_navigation_policy(
    delegate: &NavigationDelegate,
    _webview: &WKWebView,
    action: &WKNavigationAction,
    handler: &block2::Block<dyn Fn(WKNavigationActionPolicy)>,
) {
    let inner = delegate.ivars().inner.clone();
    let tab = delegate.ivars().tab_id.clone();
    let request = action_request(action);
    let uri = request_url(&request);
    let method = request_method_opt(&request).unwrap_or_default();
    let nav = nav_type(action);
    let gesture = is_gesture(nav);
    let should_download = action.respondsToSelector(sel!(shouldPerformDownload))
        && unsafe { action.shouldPerformDownload() };
    // A subframe must pass the same admission policy without overwriting the
    // top-level pending navigation or error state.
    let main_frame = unsafe { action.targetFrame() }
        .is_some_and(|frame| unsafe { frame.isMainFrame() });
    if !main_frame {
        let verdict = decide::classify_navigation_url(&uri);
        let policy = if !inner.is_blocked()
            && inner.route_configured()
            && matches!(verdict, NavigationVerdict::Allow | NavigationVerdict::AllowBlank)
        {
            if should_download {
                WKNavigationActionPolicy::Download
            } else {
                WKNavigationActionPolicy::Allow
            }
        } else {
            WKNavigationActionPolicy::Cancel
        };
        unsafe { (*handler).call((policy,)) };
        return;
    }
    if inner.is_blocked() || !inner.route_configured() {
        state::with_view(inner.id, &tab, |entry| {
            entry.runtime.blocked_nav = true;
            entry.runtime.pending_nav = None;
        });
        inner.emit(DriverEvent::PermissionDenied {
            tab_id: tab,
            kind: "network-blocked".to_string(),
        });
        unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        return;
    }
    match decide::classify_navigation_url(&uri) {
        NavigationVerdict::Allow => {
            state::with_view(inner.id, &tab, |entry| {
                entry.runtime.pending_nav = Some(PendingNav {
                    uri: uri.clone(),
                    method: method.clone(),
                    user_gesture: gesture,
                });
                entry.runtime.failed_load = false;
                entry.runtime.blocked_nav = false;
            });
            let policy = if should_download {
                WKNavigationActionPolicy::Download
            } else {
                WKNavigationActionPolicy::Allow
            };
            unsafe { (*handler).call((policy,)) };
        }
        NavigationVerdict::AllowBlank => {
            state::with_view(inner.id, &tab, |entry| {
                entry.runtime.pending_nav = None;
                entry.runtime.blocked_nav = false;
            });
            unsafe { (*handler).call((WKNavigationActionPolicy::Allow,)) };
        }
        NavigationVerdict::External { scheme } => {
            state::with_view(inner.id, &tab, |entry| {
                entry.runtime.pending_nav = None;
                entry.runtime.blocked_nav = true;
            });
            inner.emit(DriverEvent::ExternalProtocol {
                tab_id: tab,
                scheme,
            });
            unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        }
        NavigationVerdict::Blocked { reason: _, kind } => {
            state::with_view(inner.id, &tab, |entry| {
                entry.runtime.pending_nav = None;
                entry.runtime.blocked_nav = true;
            });
            inner.emit(DriverEvent::PermissionDenied {
                tab_id: tab,
                kind: kind.to_string(),
            });
            unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        }
    }
}

fn handle_navigation_response(
    delegate: &NavigationDelegate,
    _webview: &WKWebView,
    response: &WKNavigationResponse,
    handler: &block2::Block<dyn Fn(WKNavigationResponsePolicy)>,
) {
    let inner = delegate.ivars().inner.clone();
    let tab = delegate.ivars().tab_id.clone();
    let ns_response: Retained<NSURLResponse> = unsafe { response.response() };
    let uri = ns_response
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|value| value.to_string())
        .unwrap_or_default();
    if inner.is_blocked() || !inner.route_configured() {
        inner.emit(DriverEvent::PermissionDenied {
            tab_id: tab,
            kind: "network-blocked".to_string(),
        });
        unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
        return;
    }
    if let Ok(parsed) = url::Url::parse(&uri) {
        if matches!(parsed.scheme(), "http" | "https") && policy::is_reserved_address(&parsed) {
            inner.emit(DriverEvent::PermissionDenied {
                tab_id: tab,
                kind: "navigation-blocked".to_string(),
            });
            unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
            return;
        }
    }
    if !unsafe { response.canShowMIMEType() } {
        unsafe { (*handler).call((WKNavigationResponsePolicy::Download,)) };
    } else {
        unsafe { (*handler).call((WKNavigationResponsePolicy::Allow,)) };
    }
}

// ---------------------------------------------------------------------------
// Download delegate
// ---------------------------------------------------------------------------

pub(super) struct DownloadIvars {
    pub inner: Arc<PlatformInner>,
    pub tab_id: String,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DownloadIvars]
    pub(super) struct DownloadDelegate;

    unsafe impl NSObjectProtocol for DownloadDelegate {}

    unsafe impl WKDownloadDelegate for DownloadDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            download: &WKDownload,
            response: &NSURLResponse,
            suggested_filename: &NSString,
            completion_handler: &block2::Block<dyn Fn(*mut NSURL)>,
        ) {
            dispatch_download(
                self,
                download,
                response,
                suggested_filename,
                completion_handler,
            );
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_did_finish(&self, download: &WKDownload) {
            super::downloads::mark_finished(download);
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_did_fail(
            &self,
            download: &WKDownload,
            error: &NSError,
            _resume_data: &objc2_foundation::NSData,
        ) {
            super::downloads::mark_failed(download, error);
        }
    }
);

impl DownloadDelegate {
    pub(super) fn new(
        inner: Arc<PlatformInner>,
        tab_id: String,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let delegate = mtm
            .alloc::<Self>()
            .set_ivars(DownloadIvars { inner, tab_id });
        unsafe { msg_send![super(delegate), init] }
    }
}

fn dispatch_download(
    delegate: &DownloadDelegate,
    download: &WKDownload,
    response: &NSURLResponse,
    suggested_filename: &NSString,
    completion_handler: &block2::Block<dyn Fn(*mut NSURL)>,
) {
    let inner = &delegate.ivars().inner;
    let tab = &delegate.ivars().tab_id;
    let Some(request) = (unsafe { download.originalRequest() }) else {
        // Without the original request no method/identity evidence exists;
        // cancel the engine download rather than guessing a public GET.
        unsafe { (*completion_handler).call((null_mut(),)) };
        inner.emit(DriverEvent::PermissionDenied {
            tab_id: tab.clone(),
            kind: "download".to_string(),
        });
        return;
    };
    super::downloads::handle_download(
        inner,
        tab,
        download,
        &request,
        response,
        &suggested_filename.to_string(),
        completion_handler,
    );
}

// ---------------------------------------------------------------------------
// UI delegate: new windows, media capture, file chooser
// ---------------------------------------------------------------------------

pub(super) struct UiIvars {
    pub inner: Arc<PlatformInner>,
    pub tab_id: String,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = UiIvars]
    pub(super) struct UiDelegate;

    unsafe impl NSObjectProtocol for UiDelegate {}

    unsafe impl WKUIDelegate for UiDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            _webview: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            handle_new_window(self, action);
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media_capture_permission(
            &self,
            _webview: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            capture_type: WKMediaCaptureType,
            decision_handler: &block2::DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let kind = if capture_type == WKMediaCaptureType::Camera {
                "camera"
            } else if capture_type == WKMediaCaptureType::Microphone {
                "microphone"
            } else {
                "camera-microphone"
            };
            self.ivars().inner.emit(DriverEvent::PermissionDenied {
                tab_id: self.ivars().tab_id.clone(),
                kind: kind.to_string(),
            });
            unsafe { (*decision_handler).call((WKPermissionDecision::Deny,)) };
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn run_open_panel(
            &self,
            _webview: &WKWebView,
            _parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            completion_handler: &block2::DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            self.ivars().inner.emit(DriverEvent::PermissionDenied {
                tab_id: self.ivars().tab_id.clone(),
                kind: "file-chooser".to_string(),
            });
            unsafe { (*completion_handler).call((null_mut(),)) };
        }
    }
);

impl UiDelegate {
    pub(super) fn new(
        inner: Arc<PlatformInner>,
        tab_id: String,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let delegate = mtm.alloc::<Self>().set_ivars(UiIvars { inner, tab_id });
        unsafe { msg_send![super(delegate), init] }
    }
}

fn handle_new_window(delegate: &UiDelegate, action: &WKNavigationAction) {
    let inner = &delegate.ivars().inner;
    let tab = &delegate.ivars().tab_id;
    let request = action_request(action);
    let uri = request_url(&request);
    let method = request_method_opt(&request).unwrap_or_default();
    let nav = nav_type(action);
    if inner.is_blocked() || !inner.route_configured() {
        inner.emit(DriverEvent::NewWindowBlocked {
            tab_id: tab.clone(),
            url: uri,
            reason: "network-blocked".to_string(),
        });
        return;
    }
    let verdict = decide::classify_new_window(&NewWindowAction {
        uri,
        method,
        user_gesture: is_gesture(nav),
        is_redirect: false,
        nav_type: window_nav_type(nav),
    });
    match verdict {
        NewWindowVerdict::Request {
            url,
            method,
            user_gesture,
        } => inner.emit(DriverEvent::NewWindowRequest {
            tab_id: tab.clone(),
            url,
            method,
            user_gesture,
            // No engine window is created; opener-dependent navigation is not
            // available to separate tabs.
            opener: false,
        }),
        NewWindowVerdict::External { scheme } => inner.emit(DriverEvent::ExternalProtocol {
            tab_id: tab.clone(),
            scheme,
        }),
        NewWindowVerdict::Blocked { url, reason } => inner.emit(DriverEvent::NewWindowBlocked {
            tab_id: tab.clone(),
            url,
            reason: reason.to_string(),
        }),
    }
}
