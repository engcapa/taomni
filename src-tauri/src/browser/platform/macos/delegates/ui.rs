//! WKDownload and WKUIDelegate callbacks for the macOS browser adapter.

use super::super::super::decide::{self, NewWindowAction, NewWindowVerdict};
use super::super::{PlatformInner, downloads};
use super::document::live_document_epoch;
use super::{
    action_request, is_gesture, nav_type, request_method_opt, request_url, window_nav_type,
};
use crate::browser::driver::DriverEvent;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{DeclaredClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSError, NSObjectProtocol, NSString, NSURL, NSURLResponse};
use objc2_web_kit::{
    WKDownload, WKDownloadDelegate, WKFrameInfo, WKMediaCaptureType, WKNavigationAction,
    WKOpenPanelParameters, WKPermissionDecision, WKSecurityOrigin, WKUIDelegate, WKWebView,
    WKWebViewConfiguration, WKWindowFeatures,
};
use std::ptr::null_mut;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Download delegate
// ---------------------------------------------------------------------------

pub(in crate::browser::platform::macos) struct DownloadIvars {
    pub inner: Arc<PlatformInner>,
    pub tab_id: String,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DownloadIvars]
    pub(in crate::browser::platform::macos) struct DownloadDelegate;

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
            downloads::mark_finished(download);
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_did_fail(
            &self,
            download: &WKDownload,
            error: &NSError,
            _resume_data: &objc2_foundation::NSData,
        ) {
            downloads::mark_failed(download, error);
        }
    }
);

impl DownloadDelegate {
    pub(in crate::browser::platform::macos) fn new(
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
    let Some(intake) = downloads::take_origin(download) else {
        // No validated origin view: fail closed without an offer.
        unsafe { (*completion_handler).call((null_mut(),)) };
        return;
    };
    if intake.tab_id.as_str() != tab.as_str()
        || !downloads::origin_valid(inner, tab, &intake.origin)
    {
        unsafe { (*completion_handler).call((null_mut(),)) };
        return;
    }
    let Some(request) = (unsafe { download.originalRequest() }) else {
        // Without the original request no method/identity evidence exists;
        // cancel the engine download rather than guessing a public GET.
        unsafe { (*completion_handler).call((null_mut(),)) };
        inner.emit(intake.origin.wrap_download(DriverEvent::DownloadRejected {
            tab_id: tab.clone(),
            url: String::new(),
            reason: "unsupported-response".into(),
        }));
        return;
    };
    downloads::handle_download(
        inner,
        tab,
        download,
        &request,
        response,
        &suggested_filename.to_string(),
        intake.origin,
        completion_handler,
    );
}

// ---------------------------------------------------------------------------
// UI delegate: new windows, media capture, file chooser
// ---------------------------------------------------------------------------

pub(in crate::browser::platform::macos) struct UiIvars {
    pub inner: Arc<PlatformInner>,
    pub tab_id: String,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = UiIvars]
    pub(in crate::browser::platform::macos) struct UiDelegate;

    unsafe impl NSObjectProtocol for UiDelegate {}

    unsafe impl WKUIDelegate for UiDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            webview: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            handle_new_window(self, webview, action);
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media_capture_permission(
            &self,
            webview: &WKWebView,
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
            let inner = &self.ivars().inner;
            let tab = &self.ivars().tab_id;
            if let Some(view_epoch) = live_document_epoch(inner, tab, webview) {
                inner.emit_view(
                    view_epoch,
                    DriverEvent::PermissionDenied {
                        tab_id: tab.clone(),
                        kind: kind.to_string(),
                    },
                );
            }
            unsafe { (*decision_handler).call((WKPermissionDecision::Deny,)) };
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn run_open_panel(
            &self,
            webview: &WKWebView,
            _parameters: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            completion_handler: &block2::DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let inner = &self.ivars().inner;
            let tab = &self.ivars().tab_id;
            if let Some(view_epoch) = live_document_epoch(inner, tab, webview) {
                inner.emit_view(
                    view_epoch,
                    DriverEvent::PermissionDenied {
                        tab_id: tab.clone(),
                        kind: "file-chooser".to_string(),
                    },
                );
            }
            unsafe { (*completion_handler).call((null_mut(),)) };
        }
    }
);

impl UiDelegate {
    pub(in crate::browser::platform::macos) fn new(
        inner: Arc<PlatformInner>,
        tab_id: String,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let delegate = mtm.alloc::<Self>().set_ivars(UiIvars { inner, tab_id });
        unsafe { msg_send![super(delegate), init] }
    }
}

fn handle_new_window(delegate: &UiDelegate, webview: &WKWebView, action: &WKNavigationAction) {
    let inner = &delegate.ivars().inner;
    let tab = &delegate.ivars().tab_id;
    if let Some(view_epoch) = live_document_epoch(inner, tab, webview) {
        route_new_window(inner, tab, action, view_epoch);
    }
}

pub(super) fn route_new_window(
    inner: &Arc<PlatformInner>,
    tab: &String,
    action: &WKNavigationAction,
    view_epoch: u64,
) {
    let request = action_request(action);
    let uri = request_url(&request);
    let method = request_method_opt(&request).unwrap_or_default();
    let nav = nav_type(action);
    if inner.is_blocked() || !inner.route_configured() {
        inner.emit_view(
            view_epoch,
            DriverEvent::NewWindowBlocked {
                tab_id: tab.clone(),
                url: uri,
                reason: "network-blocked".to_string(),
            },
        );
        return;
    }
    let source = super::source_origin(action);
    let blocked = super::super::state::with_view(inner.id, tab, |v| {
        matches!(
            decide::scoped_navigation(
                &uri,
                Some(&v.runtime.document_guard.development_origin),
                source.as_deref(),
                false
            ),
            decide::NavigationVerdict::Blocked {
                kind: "local-address-scope",
                ..
            }
        )
    })
    .unwrap_or(true);
    if blocked {
        inner.emit_view(
            view_epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab.clone(),
                kind: "local-address-scope".into(),
            },
        );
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
        } => inner.emit_view(
            view_epoch,
            DriverEvent::NewWindowRequest {
                tab_id: tab.clone(),
                url,
                method,
                user_gesture,
                // No engine window is created; opener-dependent navigation is
                // not available to separate tabs.
                opener: false,
            },
        ),
        NewWindowVerdict::External { scheme } => inner.emit_view(
            view_epoch,
            DriverEvent::ExternalProtocol {
                tab_id: tab.clone(),
                scheme,
            },
        ),
        NewWindowVerdict::Blocked { url, reason } => inner.emit_view(
            view_epoch,
            DriverEvent::NewWindowBlocked {
                tab_id: tab.clone(),
                url,
                reason: reason.to_string(),
            },
        ),
    }
}
