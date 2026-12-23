//! WebView2 event wiring for one tab view.
//!
//! Every handler re-validates its input before emitting a `DriverEvent` and
//! records the tab identity directly; no event trusts a stale tab id. The
//! engine cannot open an unmanaged window. Approved navigation is handed off
//! to a managed view with the original request intact.

use super::super::decide::{self, NavigationVerdict};
use super::super::navigation::{SourceDecision, is_invalid_top_level_document};
use super::super::windows_observation::{Observations, Stage};
use super::admission;
use super::downloads;
use super::state::{self};
use super::view_guard::{
    apply_navigation_completion, emit_history, live_document_epoch, live_view_epoch,
    navigation_completed_id, navigation_starting_id, navigation_uri_key, reject_document,
};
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

pub(super) fn fetch_same_origin(
    headers: windows::core::Result<ICoreWebView2HttpRequestHeaders>,
) -> bool {
    headers.ok().is_some_and(|h| {
        take_uri(|p| unsafe { h.GetHeader(w!("Sec-Fetch-Site"), p) }) == "same-origin"
    })
}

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

pub(super) fn record_stage(observations: &Observations, stage: Stage) {
    if let Some(ordinal) = observations.next(stage) {
        log::info!(target: "taomni::qa::browser_events", "original native event: {stage:?} {ordinal}");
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
    let events = Observations::for_qa(
        inner
            .app()
            .is_some_and(|app| app.config().identifier == crate::QA_APP_ID),
    );
    let mut token: i64 = 0;
    super::authentication::attach(webview, inner, tab)?;
    let protocol_guard = super::protocol::attach(webview, inner, tab);

    // --- Main-frame navigation admission ---------------------------------
    {
        let events = events.clone();
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            webview
                .add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(move |sender, args| {
                        super::navigation::handle_navigation_starting(
                            &inner,
                            &tab,
                            sender,
                            args,
                            protocol_guard,
                        );
                        record_stage(&events, Stage::TopLevelCallback);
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
                    &NavigationStartingEventHandler::create(Box::new(move |sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let Some(view_epoch) = sender
                            .as_ref()
                            .and_then(|sender| live_document_epoch(&inner, &tab, sender))
                        else {
                            let _ = args.SetCancel(true);
                            return Ok(());
                        };
                        let uri = take_uri(|ptr| args.Uri(ptr));
                        if inner.is_blocked() || !inner.route_configured() {
                            let _ = args.SetCancel(true);
                            inner.emit_view(
                                view_epoch,
                                DriverEvent::PermissionDenied {
                                    tab_id: tab.clone(),
                                    kind: "network-blocked".to_string(),
                                },
                            );
                            return Ok(());
                        }
                        let same = fetch_same_origin(args.RequestHeaders());
                        let verdict = state::with_view(inner.id, &tab, |entry| {
                            decide::scoped_navigation(
                                &uri,
                                Some(&entry.runtime.document_guard.development_origin),
                                same.then_some(uri.as_str()),
                                false,
                            )
                        })
                        .unwrap_or_else(|| decide::scoped_navigation(&uri, None, None, false));
                        match verdict {
                            NavigationVerdict::Allow | NavigationVerdict::AllowBlank => {}
                            NavigationVerdict::External { scheme } => {
                                let _ = args.SetCancel(true);
                                inner.emit_view(
                                    view_epoch,
                                    DriverEvent::ExternalProtocol {
                                        tab_id: tab.clone(),
                                        scheme,
                                    },
                                );
                            }
                            NavigationVerdict::Blocked { reason: _, kind } => {
                                let _ = args.SetCancel(true);
                                inner.emit_view(
                                    view_epoch,
                                    DriverEvent::PermissionDenied {
                                        tab_id: tab.clone(),
                                        kind: kind.to_string(),
                                    },
                                );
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
                    &SourceChangedEventHandler::create(Box::new(move |webview, args| {
                        let Some(webview) = webview else {
                            return Ok(());
                        };
                        let uri = webview_source(&webview);
                        let uri_key = navigation_uri_key(&uri);
                        let is_new_document = args
                            .as_ref()
                            .and_then(|args| {
                                let mut value = windows::core::BOOL::default();
                                unsafe { args.IsNewDocument(&mut value) }
                                    .ok()
                                    .map(|_| value.as_bool())
                            })
                            .unwrap_or(true);
                        enum SourceOutcome {
                            Ignore,
                            Invalid,
                            Committed(u64, String),
                        }
                        let decision = state::with_view(source_inner.id, &source_tab, |entry| {
                            if entry.webview.as_raw() != webview.as_raw()
                                || entry.runtime.crashed
                                || entry.runtime.document_guard.quarantined()
                            {
                                return SourceOutcome::Ignore;
                            }
                            let valid = decide::validate_target_url(&uri).ok();
                            let Some(url) = valid else {
                                // Actual top-level source of the current view is
                                // invalid: reject independently of business-event
                                // identity/status gates. Initial blank is exempt.
                                if is_invalid_top_level_document(
                                    &uri,
                                    entry.runtime.document_guard.initial_blank_allowed(),
                                ) {
                                    return SourceOutcome::Invalid;
                                }
                                return SourceOutcome::Ignore;
                            };
                            let epoch = entry.runtime.view_epoch;
                            let SourceDecision::Accept { epoch, .. } = entry
                                .runtime
                                .navigation
                                .accept_source_change(epoch, is_new_document, &uri_key)
                            else {
                                return SourceOutcome::Ignore;
                            };
                            entry.runtime.popup_document = None;
                            entry
                                .runtime
                                .document_guard
                                .development_origin
                                .committed(&url);
                            entry.runtime.document_guard.accept_web_document();
                            entry.runtime.uri = url.clone();
                            entry.runtime.failed_load = false;
                            SourceOutcome::Committed(epoch, url)
                        })
                        .unwrap_or(SourceOutcome::Ignore);
                        match decision {
                            SourceOutcome::Committed(view_epoch, url) => {
                                source_inner.emit_view(
                                    view_epoch,
                                    DriverEvent::UriChanged {
                                        tab_id: source_tab.clone(),
                                        url: url.clone(),
                                        is_main_frame: true,
                                    },
                                );
                                source_inner.emit_view(
                                    view_epoch,
                                    DriverEvent::LoadCommitted {
                                        tab_id: source_tab.clone(),
                                        url,
                                    },
                                );
                                emit_history(&source_inner, &source_tab, &webview);
                            }
                            SourceOutcome::Invalid => {
                                reject_document(&source_inner, &source_tab, &webview, &uri);
                            }
                            SourceOutcome::Ignore => {}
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
                                || entry.runtime.crashed
                                || entry.runtime.document_guard.quarantined()
                                || entry.runtime.last_title == title
                            {
                                return None;
                            }
                            let epoch = entry
                                .runtime
                                .navigation
                                .document_epoch(entry.runtime.view_epoch)?;
                            entry.runtime.last_title = title.clone();
                            Some(epoch)
                        })
                        .flatten();
                        if let Some(view_epoch) = changed {
                            title_inner.emit_view(
                                view_epoch,
                                DriverEvent::TitleChanged {
                                    tab_id: title_tab.clone(),
                                    title,
                                },
                            );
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
                        let navigation_id = navigation_completed_id(&args);
                        let Some((_, blocked_nav, initial_blank_allowed)) =
                            state::with_view(inner.id, &tab, |entry| {
                                if entry.webview.as_raw() != webview.as_raw()
                                    || entry.runtime.crashed
                                    || entry.runtime.document_guard.quarantined()
                                {
                                    return None;
                                }
                                Some((
                                    entry.runtime.view_epoch,
                                    entry.runtime.blocked_nav,
                                    entry.runtime.document_guard.initial_blank_allowed(),
                                ))
                            })
                            .flatten()
                        else {
                            return Ok(());
                        };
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
                            && !blocked_nav;
                        let completed_ok = success || http_document;
                        if completed_ok
                            && is_invalid_top_level_document(&uri, initial_blank_allowed)
                        {
                            // The actual current top-level document is invalid;
                            // reject even if the completion id does not match the
                            // admitted identity (late/unknown callback).
                            reject_document(&inner, &tab, &webview, &uri);
                            return Ok(());
                        }
                        let current = state::with_view(inner.id, &tab, |entry| {
                            if entry.webview.as_raw() != webview.as_raw()
                                || entry.runtime.crashed
                                || entry.runtime.document_guard.quarantined()
                            {
                                return None;
                            }
                            let epoch = entry.runtime.view_epoch;
                            let original =
                                entry
                                    .runtime
                                    .navigation
                                    .failing_target(epoch, navigation_id, None);
                            apply_navigation_completion(
                                &mut entry.runtime.navigation,
                                epoch,
                                navigation_id,
                                completed_ok,
                            )
                            .map(|epoch| (epoch, original))
                        })
                        .flatten();
                        let Some((view_epoch, failed_target)) = current else {
                            return Ok(());
                        };
                        if completed_ok {
                            if let Ok(url) = decide::validate_target_url(&uri) {
                                state::with_view(inner.id, &tab, |entry| {
                                    entry
                                        .runtime
                                        .document_guard
                                        .development_origin
                                        .committed(&url);
                                    entry.runtime.document_guard.accept_web_document()
                                });
                                inner.emit_view(
                                    view_epoch,
                                    DriverEvent::LoadFinished {
                                        tab_id: tab.clone(),
                                        url,
                                    },
                                );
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
                                let error = decide::map_load_failure(
                                    admission::map_web_error_status(status),
                                    inner.route_is_proxy(),
                                );
                                match admission::certificate_detail(status) {
                                    Some(tag) => error.detail(tag),
                                    None => error,
                                }
                            };
                            let url = failed_target.unwrap_or_default();
                            inner.emit_view(
                                view_epoch,
                                DriverEvent::LoadFailed {
                                    tab_id: tab.clone(),
                                    url,
                                    is_main_frame: true,
                                    error: mapped,
                                },
                            );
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
                        let Some(webview) = webview else {
                            return Ok(());
                        };
                        if live_view_epoch(&inner, &tab, &webview).is_none() {
                            return Ok(());
                        }
                        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
                        let _ = args.ProcessFailedKind(&mut kind);
                        if !admission::is_page_crash(kind) {
                            return Ok(());
                        }
                        let marked = state::with_view(inner.id, &tab, |entry| {
                            if entry.webview.as_raw() != webview.as_raw()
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
                        let Some(view_epoch) = marked else {
                            return Ok(());
                        };
                        super::popup::invalidate(&inner, &tab);
                        let _ = unsafe { webview.Stop() };
                        inner.emit_view(
                            view_epoch,
                            DriverEvent::ProcessTerminated {
                                tab_id: tab.clone(),
                            },
                        );
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("process"))?;
        }
    }

    // --- Permission requests: original deferral or explicit, fail-closed denial ---
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            webview
                .add_PermissionRequested(
                    &PermissionRequestedEventHandler::create(Box::new(move |sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut permission = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                        let _ = args.PermissionKind(&mut permission);
                        let kind = admission::permission_kind(permission);
                        // Default to denial before any fallible work. An admitted
                        // current original may later update this before Complete.
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                        if sender.as_ref().is_some_and(|s| {
                            super::site_permissions::request(&inner, &tab, s, &args)
                        }) {
                            return Ok(());
                        }

                        if let Some(view_epoch) = sender
                            .as_ref()
                            .and_then(|sender| live_document_epoch(&inner, &tab, sender))
                        {
                            inner.emit_view(
                                view_epoch,
                                DriverEvent::PermissionDenied {
                                    tab_id: tab.clone(),
                                    kind: kind.to_string(),
                                },
                            );
                        }
                        Ok(())
                    })),
                    &mut token,
                )
                .map_err(|_| BrowserError::unavailable("permission"))?;
        }
    }

    super::popup::attach(webview, inner, tab)?;

    // DownloadStarting carries no request/response correlation ID. Do not
    // collect URL/time-matched resource facts as download identity evidence.

    // --- Original native download; never replay an engine response.
    {
        let events = events.clone();
        let inner = inner.clone();
        let tab = tab.to_string();
        let webview4: ICoreWebView2_4 = webview
            .cast()
            .map_err(|_| BrowserError::unavailable("download"))?;
        unsafe {
            webview4
                .add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(move |sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let Some(sender) = sender else {
                            let _ = args.SetHandled(true);
                            let _ = args.SetCancel(true);
                            if let Ok(operation) = args.DownloadOperation() {
                                let _ = operation.Cancel();
                            }
                            return Ok(());
                        };
                        downloads::handle_download_starting(&inner, &tab, &sender, &args, &events);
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
                    &WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let Ok(request) = args.Request() else {
                            return Ok(());
                        };
                        let view_epoch = sender
                            .as_ref()
                            .and_then(|sender| live_document_epoch(&inner, &tab, sender));
                        if view_epoch.is_some() {
                            super::popup::observe_first_document(&inner, &tab, &args, &request);
                        }
                        let uri = take_uri(|ptr| request.Uri(ptr));
                        let Ok(parsed) = url::Url::parse(&uri) else {
                            return Ok(());
                        };
                        if !matches!(parsed.scheme(), "http" | "https") {
                            return Ok(());
                        }
                        let reserved = policy::is_reserved_address(&parsed);
                        let protected = taomni_browser_routing::address_space::protected(&parsed);
                        if !reserved && !protected {
                            return Ok(());
                        }
                        let same = fetch_same_origin(request.Headers());
                        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                        let doc = args.ResourceContext(&mut context).is_ok()
                            && context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                            && take_uri(|p| request.Method(p)) == "GET";
                        let admit = sender.as_ref().is_some_and(|sender| {
                            state::with_view(inner.id, &tab, |v| {
                                v.webview.as_raw() == sender.as_raw()
                                    && !v.runtime.crashed
                                    && !v.runtime.document_guard.quarantined()
                                    && v.runtime.document_guard.development_origin.admits(
                                        &parsed,
                                        same.then_some(uri.as_str()),
                                        doc,
                                    )
                            })
                            .unwrap_or(false)
                        });
                        if !reserved && admit {
                            return Ok(());
                        }
                        let stream: Option<IStream> = None;
                        if env
                            .CreateWebResourceResponse(
                                stream.as_ref(),
                                403,
                                w!("Forbidden"),
                                w!("Content-Type: text/plain\r\n"),
                            )
                            .and_then(|r| args.SetResponse(&r))
                            .is_err()
                        {
                            // No silent success if the runtime failed to install our denial.
                            if let Some(sender) = sender.as_ref() {
                                let _ = sender.Stop();
                            }
                        } else {
                            record_stage(&events, Stage::ResourceDenialApplied);
                        }
                        if let Some(view_epoch) = view_epoch {
                            inner.emit_view(
                                view_epoch,
                                DriverEvent::PermissionDenied {
                                    tab_id: tab.clone(),
                                    kind: if reserved {
                                        "reserved-address"
                                    } else {
                                        "local-address-scope"
                                    }
                                    .to_string(),
                                },
                            );
                        }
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
