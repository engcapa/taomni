//! WebView2 event wiring for one tab view.
//!
//! Every handler re-validates its input before emitting a `DriverEvent` and
//! records the tab identity directly; no event trusts a stale tab id. The
//! engine cannot open an unmanaged window. Approved navigation is handed off
//! to a managed view with the original request intact.

use super::super::decide::{self, NavigationVerdict};
use super::admission;
use super::downloads;
use super::state::{self};
use super::{PlatformInner, proxy_failed};
use crate::browser::driver::DriverEvent;
use crate::browser::model::BrowserError;
use crate::browser::policy;
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, HistoryChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, SourceChangedEventHandler,
    WebResourceRequestedEventHandler, WebResourceResponseReceivedEventHandler,
};
use windows::Win32::System::Com::IStream;
use windows::core::{Interface, PWSTR, w};

pub(super) fn take_uri(getter: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut ptr = PWSTR::null();
    if getter(&mut ptr).is_ok() {
        webview2_com::take_pwstr(ptr)
    } else {
        String::new()
    }
}

fn webview_source(webview: &ICoreWebView2) -> String {
    take_uri(|ptr| unsafe { webview.Source(ptr) })
}

pub(super) fn bool_arg(
    getter: impl FnOnce(*mut windows::core::BOOL) -> windows::core::Result<()>,
) -> bool {
    let mut value = windows::core::BOOL::default();
    if getter(&mut value).is_ok() {
        value.as_bool()
    } else {
        false
    }
}

fn current_view(inner: &Arc<PlatformInner>, tab: &str, view: &ICoreWebView2) -> bool {
    state::with_view(inner.id, tab, |entry| {
        entry.webview.as_raw() == view.as_raw()
    })
    .unwrap_or(false)
}

fn reject_document(inner: &Arc<PlatformInner>, tab: &str, view: &ICoreWebView2, uri: &str) {
    let rejection = state::with_view(inner.id, tab, |entry| {
        if entry.webview.as_raw() != view.as_raw() {
            return None;
        }
        entry
            .runtime
            .document_guard
            .reject(uri)
            .map(|token| (token, entry.controller.clone()))
    })
    .flatten();
    if let Some((token, controller)) = rejection {
        unsafe {
            let _ = controller.SetIsVisible(false);
        }
        inner.emit(DriverEvent::DocumentRejected {
            tab_id: tab.to_string(),
            token,
        });
        unsafe {
            let _ = view.Stop();
        }
    }
}

fn emit_history(inner: &Arc<PlatformInner>, tab: &str, webview: &ICoreWebView2) {
    if !state::with_view(inner.id, tab, |entry| {
        entry.webview.as_raw() == webview.as_raw() && !entry.runtime.document_guard.quarantined()
    })
    .unwrap_or(false)
    {
        return;
    }
    let mut back = windows::core::BOOL::default();
    let mut forward = windows::core::BOOL::default();
    let ok_back = unsafe { webview.CanGoBack(&mut back) }.is_ok();
    let ok_forward = unsafe { webview.CanGoForward(&mut forward) }.is_ok();
    if ok_back || ok_forward {
        inner.emit(DriverEvent::HistoryChanged {
            tab_id: tab.to_string(),
            can_go_back: back.as_bool(),
            can_go_forward: forward.as_bool(),
        });
    }
}

/// Wire navigation, title, history, process, permission, new-window, download
/// and reserved-subresource handlers onto a freshly created WebView2.
pub(super) fn attach_handlers(
    env: &ICoreWebView2Environment,
    webview: &ICoreWebView2,
    inner: &Arc<PlatformInner>,
    tab: &str,
) -> Result<(), BrowserError> {
    let mut token: i64 = 0;

    // --- Main-frame navigation admission ---------------------------------
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            webview
                .add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(move |sender, args| {
                        let (Some(sender), Some(args)) = (sender, args) else {
                            return Ok(());
                        };
                        if !current_view(&inner, &tab, &sender) {
                            let _ = args.SetCancel(true);
                            return Ok(());
                        }
                        let uri = take_uri(|ptr| args.Uri(ptr));
                        let is_redirect = bool_arg(|ptr| args.IsRedirected(ptr));
                        let user_initiated = bool_arg(|ptr| args.IsUserInitiated(ptr));
                        if inner.is_blocked() || !inner.route_configured() {
                            let _ = args.SetCancel(true);
                            if let Some(entry) = state::with_view(inner.id, &tab, |entry| {
                                entry.runtime.blocked_nav = true;
                                entry.runtime.pending_nav = None;
                            }) {
                                let _ = entry;
                            }
                            inner.emit(DriverEvent::PermissionDenied {
                                tab_id: tab.clone(),
                                kind: "network-blocked".to_string(),
                            });
                            return Ok(());
                        }
                        match decide::classify_navigation_url(&uri) {
                            NavigationVerdict::Allow => {
                                super::popup::invalidate(&inner, &tab);
                                let (method, gesture, redirect) =
                                    state::with_view(inner.id, &tab, |entry| {
                                        entry.runtime.document_guard.begin_web();
                                        let pending = entry.runtime.pending_nav.take();
                                        let popup = pending.is_none()
                                            && entry.runtime.popup_document.is_some();
                                        if is_redirect || pending.is_some() {
                                            entry.runtime.popup_document = None;
                                        }
                                        entry.runtime.failed_load = false;
                                        entry.runtime.blocked_nav = false;
                                        (
                                            pending
                                                .as_ref()
                                                .and_then(|p| p.method.clone())
                                                .or_else(|| popup.then(|| "UNKNOWN".into())),
                                            pending
                                                .as_ref()
                                                .map(|p| p.user_gesture)
                                                .unwrap_or(user_initiated),
                                            pending
                                                .as_ref()
                                                .map(|p| p.is_redirect)
                                                .unwrap_or(is_redirect),
                                        )
                                    })
                                    .unwrap_or((
                                        None,
                                        user_initiated,
                                        is_redirect,
                                    ));
                                if let Ok(url) = decide::validate_target_url(&uri) {
                                    inner.emit(DriverEvent::LoadStarted {
                                        tab_id: tab.clone(),
                                        url,
                                        is_main_frame: true,
                                        method,
                                        user_gesture: gesture,
                                        is_redirect: redirect,
                                    });
                                }
                            }
                            NavigationVerdict::AllowBlank => {
                                let initial = state::with_view(inner.id, &tab, |entry| {
                                    entry.runtime.document_guard.initial_blank_allowed()
                                })
                                .unwrap_or(false);
                                if !initial {
                                    let _ = args.SetCancel(true);
                                    inner.emit(DriverEvent::PermissionDenied {
                                        tab_id: tab.clone(),
                                        kind: "navigation-blocked".into(),
                                    });
                                    return Ok(());
                                }
                                super::popup::invalidate(&inner, &tab);
                                if let Some(entry) = state::with_view(inner.id, &tab, |entry| {
                                    entry.runtime.pending_nav = None;
                                    entry.runtime.blocked_nav = false;
                                }) {
                                    let _ = entry;
                                }
                            }
                            NavigationVerdict::External { scheme } => {
                                let _ = args.SetCancel(true);
                                if let Some(entry) = state::with_view(inner.id, &tab, |entry| {
                                    entry.runtime.pending_nav = None;
                                    entry.runtime.blocked_nav = true;
                                }) {
                                    let _ = entry;
                                }
                                if !is_redirect
                                    && !(user_initiated
                                        && super::popup::external(&inner, &tab, &uri))
                                {
                                    inner.emit(DriverEvent::ExternalProtocol {
                                        tab_id: tab.clone(),
                                        scheme,
                                    });
                                }
                            }
                            NavigationVerdict::Blocked { reason: _, kind } => {
                                let _ = args.SetCancel(true);
                                if let Some(entry) = state::with_view(inner.id, &tab, |entry| {
                                    entry.runtime.pending_nav = None;
                                    entry.runtime.blocked_nav = true;
                                }) {
                                    let _ = entry;
                                }
                                if !is_redirect {
                                    inner.emit(DriverEvent::PermissionDenied {
                                        tab_id: tab.clone(),
                                        kind: kind.to_string(),
                                    });
                                }
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("navigation"))?;
        }
    }

    // --- Subframe navigation admission -----------------------------------
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            webview
                .add_FrameNavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let uri = take_uri(|ptr| args.Uri(ptr));
                        if inner.is_blocked() || !inner.route_configured() {
                            let _ = args.SetCancel(true);
                            inner.emit(DriverEvent::PermissionDenied {
                                tab_id: tab.clone(),
                                kind: "network-blocked".to_string(),
                            });
                            return Ok(());
                        }
                        match decide::classify_navigation_url(&uri) {
                            NavigationVerdict::Allow | NavigationVerdict::AllowBlank => {}
                            NavigationVerdict::External { scheme } => {
                                let _ = args.SetCancel(true);
                                inner.emit(DriverEvent::ExternalProtocol {
                                    tab_id: tab.clone(),
                                    scheme,
                                });
                            }
                            NavigationVerdict::Blocked { reason: _, kind } => {
                                let _ = args.SetCancel(true);
                                inner.emit(DriverEvent::PermissionDenied {
                                    tab_id: tab.clone(),
                                    kind: kind.to_string(),
                                });
                            }
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("frame-navigation"))?;
        }
    }

    // --- Source / URI / history / title ----------------------------------
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            let source_inner = inner.clone();
            let source_tab = tab.clone();
            webview
                .add_SourceChanged(
                    &SourceChangedEventHandler::create(Box::new(move |webview, _| {
                        let Some(webview) = webview else {
                            return Ok(());
                        };
                        if !current_view(&source_inner, &source_tab, &webview) {
                            return Ok(());
                        }
                        let uri = webview_source(&webview);
                        state::with_view(source_inner.id, &source_tab, |v| {
                            v.runtime.popup_document = None
                        });
                        if let Ok(url) = decide::validate_target_url(&uri) {
                            state::with_view(source_inner.id, &source_tab, |entry| {
                                entry.runtime.document_guard.accept_web_document();
                                entry.runtime.uri = url.clone();
                                entry.runtime.failed_load = false;
                            });
                            source_inner.emit(DriverEvent::UriChanged {
                                tab_id: source_tab.clone(),
                                url: url.clone(),
                                is_main_frame: true,
                            });
                            source_inner.emit(DriverEvent::LoadCommitted {
                                tab_id: source_tab.clone(),
                                url,
                            });
                            emit_history(&source_inner, &source_tab, &webview);
                        } else {
                            reject_document(&source_inner, &source_tab, &webview, &uri);
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("source"))?;
            let history_inner = inner.clone();
            let history_tab = tab.clone();
            webview
                .add_HistoryChanged(
                    &HistoryChangedEventHandler::create(Box::new(move |webview, _| {
                        if let Some(webview) = webview {
                            emit_history(&history_inner, &history_tab, &webview);
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("history"))?;
            let title_inner = inner.clone();
            let title_tab = tab.clone();
            webview
                .add_DocumentTitleChanged(
                    &DocumentTitleChangedEventHandler::create(Box::new(move |webview, _| {
                        let Some(webview) = webview else {
                            return Ok(());
                        };
                        let title = take_uri(|ptr| unsafe { webview.DocumentTitle(ptr) });
                        let changed = state::with_view(title_inner.id, &title_tab, |entry| {
                            if entry.webview.as_raw() != webview.as_raw()
                                || entry.runtime.document_guard.quarantined()
                                || entry.runtime.last_title == title
                            {
                                false
                            } else {
                                entry.runtime.last_title = title.clone();
                                true
                            }
                        })
                        .unwrap_or(false);
                        if changed {
                            title_inner.emit(DriverEvent::TitleChanged {
                                tab_id: title_tab.clone(),
                                title,
                            });
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("title"))?;
        }
    }

    // --- Navigation completion / failure --------------------------------
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            webview
                .add_NavigationCompleted(
                    &NavigationCompletedEventHandler::create(Box::new(move |webview, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let Some(webview) = webview else {
                            return Ok(());
                        };
                        if !current_view(&inner, &tab, &webview) {
                            return Ok(());
                        }
                        let success = bool_arg(|ptr| args.IsSuccess(ptr));
                        let uri = webview_source(&webview);
                        let mut status = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                        let mut code = 0;
                        let http_document = !success
                            && args.WebErrorStatus(&mut status).is_ok()
                            && args
                                .cast::<ICoreWebView2NavigationCompletedEventArgs2>()
                                .and_then(|args| args.HttpStatusCode(&mut code))
                                .is_ok()
                            && admission::is_http_document(status, code)
                            && state::with_view(inner.id, &tab, |entry| !entry.runtime.blocked_nav)
                                .unwrap_or(false);
                        if success || http_document {
                            if let Ok(url) = decide::validate_target_url(&uri) {
                                state::with_view(inner.id, &tab, |entry| {
                                    entry.runtime.document_guard.accept_web_document()
                                });
                                inner.emit(DriverEvent::LoadFinished {
                                    tab_id: tab.clone(),
                                    url,
                                });
                            } else {
                                reject_document(&inner, &tab, &webview, &uri);
                            }
                            emit_history(&inner, &tab, &webview);
                        } else {
                            let blocked = state::with_view(inner.id, &tab, |entry| {
                                entry.runtime.failed_load = true;
                                std::mem::take(&mut entry.runtime.blocked_nav)
                            })
                            .unwrap_or(false);
                            let mapped = if blocked {
                                decide::map_load_failure(
                                    decide::LoadFailureKind::Policy,
                                    inner.route_is_proxy(),
                                )
                            } else {
                                decide::map_load_failure(
                                    admission::map_web_error_status(status),
                                    inner.route_is_proxy(),
                                )
                            };
                            let url = decide::validate_target_url(&uri).unwrap_or_default();
                            inner.emit(DriverEvent::LoadFailed {
                                tab_id: tab.clone(),
                                url,
                                is_main_frame: true,
                                error: mapped,
                            });
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("navigation-completed"))?;
        }
    }

    // --- Process failure --------------------------------------------------
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            webview
                .add_ProcessFailed(
                    &ProcessFailedEventHandler::create(Box::new(move |webview, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
                        let _ = args.ProcessFailedKind(&mut kind);
                        if !admission::is_page_crash(kind) {
                            return Ok(());
                        }
                        state::with_view(inner.id, &tab, |entry| {
                            entry.runtime.crashed = true;
                        });
                        super::popup::invalidate(&inner, &tab);
                        if let Some(webview) = webview {
                            let _ = unsafe { webview.Stop() };
                        }
                        inner.emit(DriverEvent::ProcessTerminated {
                            tab_id: tab.clone(),
                        });
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("process"))?;
        }
    }

    // --- Permission requests: deny every prompt and report the category ---
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            webview
                .add_PermissionRequested(
                    &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut permission = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                        let _ = args.PermissionKind(&mut permission);
                        let kind = admission::permission_kind(permission);
                        let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                        inner.emit(DriverEvent::PermissionDenied {
                            tab_id: tab.clone(),
                            kind: kind.to_string(),
                        });
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("permission"))?;
        }
    }

    super::popup::attach(webview, inner, tab)?;

    // --- Resource observations for download identity evidence ---------------
    //
    // WebView2 does not expose method/status/headers directly on the download
    // operation; WebResourceRequested (request method/credentials) and
    // WebResourceResponseReceived (final response status/headers/redirects)
    // provide the evidence the shared classifier requires. Values are reduced
    // to allowlisted metadata immediately; cookies/headers are never logged.
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        let webview2: ICoreWebView2_2 = webview
            .cast()
            .map_err(|_| BrowserError::unavailable("web-resource-response"))?;
        unsafe {
            webview2
                .add_WebResourceResponseReceived(
                    &WebResourceResponseReceivedEventHandler::create(Box::new(
                        move |_webview, args| {
                            if let Some(args) = args {
                                downloads::record_response(&inner, &tab, &args);
                            }
                            Ok(())
                        },
                    )),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("web-resource-response"))?;
        }
    }

    // --- Download interception: classify evidence, capture natively or replay
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        let webview_for_download = webview.clone();
        let webview4: ICoreWebView2_4 = webview
            .cast()
            .map_err(|_| BrowserError::unavailable("download"))?;
        unsafe {
            webview4
                .add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        downloads::handle_download_starting(
                            &inner,
                            &tab,
                            &webview_for_download,
                            &args,
                        );
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("download"))?;
        }
    }

    // --- Reserved-address guard for subresources --------------------------
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        let env = env.clone();
        unsafe {
            webview
                .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                .map_err(|_| BrowserError::unavailable("web-resource"))?;
            webview
                .add_WebResourceRequested(
                    &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let Ok(request) = args.Request() else {
                            return Ok(());
                        };
                        downloads::record_request(&tab, &request);
                        super::popup::observe_first_document(&inner, &tab, &args, &request);
                        let uri = take_uri(|ptr| request.Uri(ptr));
                        let Ok(parsed) = url::Url::parse(&uri) else {
                            return Ok(());
                        };
                        if !matches!(parsed.scheme(), "http" | "https")
                            || !policy::is_reserved_address(&parsed)
                        {
                            return Ok(());
                        }
                        let stream: Option<IStream> = None;
                        if let Ok(response) = env.CreateWebResourceResponse(
                            stream.as_ref(),
                            403,
                            w!("Forbidden"),
                            w!("Content-Type: text/plain\r\n"),
                        ) {
                            let _ = args.SetResponse(&response);
                        }
                        inner.emit(DriverEvent::PermissionDenied {
                            tab_id: tab.clone(),
                            kind: "reserved-address".to_string(),
                        });
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("web-resource"))?;
        }
    }

    Ok(())
}

/// Reject building a view when the egress route is unset/blocked.
pub(super) fn require_route(inner: &PlatformInner) -> Result<(), BrowserError> {
    if inner.is_blocked() {
        return Err(proxy_failed("network-blocked"));
    }
    if !inner.route_configured() {
        return Err(proxy_failed("route-unset"));
    }
    Ok(())
}
