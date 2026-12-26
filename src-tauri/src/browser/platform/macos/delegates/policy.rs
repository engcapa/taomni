//! macOS navigation policy admission, download intake evidence and response
//! policy decisions. Extracted from delegates.rs to keep modules bounded.

use super::super::super::decide::{self, LoadFailureKind, NavigationVerdict};
use super::super::super::navigation::{
    ViewOrigin, policy_rejection_preserves_provisional, response_requires_download_attribution,
};
use super::super::PlatformInner;
use super::super::state::{self, PendingNav};
use super::document::{live_document_epoch, live_epoch};
use super::intake;
use super::ui;
use super::{
    NavigationDelegate, action_request, is_gesture, nav_type, request_method_opt, request_url,
    webview_url,
};
use crate::browser::driver::DriverEvent;
use crate::browser::policy;
use objc2::rc::Retained;
use objc2::{DeclaredClass, sel};
use objc2_foundation::{NSHTTPURLResponse, NSObjectProtocol, NSURLResponse};
use objc2_web_kit::{
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationResponse, WKNavigationResponsePolicy,
    WKWebView,
};
use std::sync::Arc;

fn finish_policy_cancel(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    action_uri: &str,
) -> Option<u64> {
    finish_rejection(inner, tab, webview, action_uri, LoadFailureKind::Policy)
}

fn finish_rejection(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
    action_uri: &str,
    kind: LoadFailureKind,
) -> Option<u64> {
    let (view_epoch, fallback_url, cancel_terminal) = state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, webview)
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return None;
        }
        // A policy rejection cannot prove whether a late same-URL action
        // belongs to a provisional successor or an older navigation. Never
        // cancel/retire the successor from this frame-agnostic callback; let
        // its own native terminal decide, while still reporting the policy
        // event. If there is no provisional successor, emit the direct policy
        // terminal so an unstarted page navigation cannot stick Loading.
        let provisional = entry
            .runtime
            .navigation
            .active()
            .is_some_and(|active| !active.committed);
        if policy_rejection_preserves_provisional(provisional || entry.runtime.issuing) {
            return Some((entry.runtime.view_epoch, String::new(), false));
        }
        let fallback = entry
            .runtime
            .pending_nav
            .as_ref()
            .map(|pending| pending.uri.clone())
            .unwrap_or_else(|| webview_url(webview));
        entry.runtime.pending_nav = None;
        entry.runtime.blocked_nav = false;
        Some((entry.runtime.view_epoch, fallback, true))
    })
    .flatten()?;
    if !cancel_terminal {
        return None;
    }
    let url = decide::validate_target_url(action_uri)
        .ok()
        .or_else(|| decide::validate_target_url(&fallback_url).ok())
        .unwrap_or_default();
    inner.emit_view(
        view_epoch,
        DriverEvent::LoadFailed {
            tab_id: tab.to_string(),
            url,
            is_main_frame: true,
            error: decide::map_load_failure(kind, inner.route_is_proxy()),
        },
    );
    Some(view_epoch)
}

fn download_origin(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &WKWebView,
) -> Option<ViewOrigin> {
    super::super::downloads::current_origin(inner, tab, webview)
}

pub(super) fn handle_navigation_policy(
    delegate: &NavigationDelegate,
    webview: &WKWebView,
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
    // top-level pending navigation or error state. A retired, crashed or
    // quarantined view cannot navigate or route new windows.
    let Some(view_epoch) = live_epoch(&inner, &tab, webview) else {
        unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        return;
    };
    let target_frame = unsafe { action.targetFrame() };
    if super::super::environment::verify_navigation_binding(&inner, webview, &uri).is_err() {
        if target_frame
            .as_ref()
            .is_none_or(|f| unsafe { f.isMainFrame() })
        {
            state::with_view(inner.id, &tab, |entry| {
                if std::ptr::eq(&*entry.webview, webview) {
                    entry.runtime.history.clear_selection();
                }
            });
        }
        if target_frame
            .as_ref()
            .is_some_and(|f| unsafe { f.isMainFrame() })
        {
            let _ = finish_rejection(&inner, &tab, webview, &uri, LoadFailureKind::Proxy);
        }
        unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        return;
    }
    let Some(frame) = target_frame else {
        state::with_view(inner.id, &tab, |entry| {
            if std::ptr::eq(&*entry.webview, webview) {
                entry.runtime.history.clear_selection();
            }
        });
        // No target frame means a new window, not a subframe. Route the
        // request once through the existing managed-window policy; never
        // let WebKit create an unmanaged view or change the opener state.
        if let Some(document_epoch) = live_document_epoch(&inner, &tab, webview) {
            ui::route_new_window(&inner, &tab, action, document_epoch);
        }
        unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        return;
    };
    let main_frame = unsafe { frame.isMainFrame() };
    let source = super::source_origin(action);
    let verdict = state::with_view(inner.id, &tab, |entry| {
        let explicit = main_frame
            && !should_download
            && entry.runtime.pending_nav.as_ref().is_some_and(|p| {
                state::navigation_uri_key(&p.uri) == state::navigation_uri_key(&uri)
            });
        let live = &entry.runtime.document_guard.development_origin;
        let history = main_frame
            .then(|| {
                entry.runtime.history.take_scope(
                    live,
                    view_epoch,
                    &uri,
                    !should_download
                        && nav == objc2_web_kit::WKNavigationType::BackForward
                        && method == "GET",
                )
            })
            .flatten();
        decide::scoped_navigation(
            &uri,
            Some(history.as_ref().unwrap_or(live)),
            source.as_deref(),
            explicit || history.is_some(),
        )
    })
    .unwrap_or_else(|| decide::scoped_navigation(&uri, None, None, false));
    if !main_frame {
        let policy = if !inner.is_blocked()
            && inner.route_configured()
            && matches!(
                verdict,
                NavigationVerdict::Allow | NavigationVerdict::AllowBlank
            ) {
            if should_download {
                if download_origin(&inner, &tab, webview).is_some_and(|origin| {
                    intake::remember_action_origin(&inner, &tab, webview, action, origin)
                }) {
                    WKNavigationActionPolicy::Download
                } else {
                    WKNavigationActionPolicy::Cancel
                }
            } else {
                WKNavigationActionPolicy::Allow
            }
        } else {
            WKNavigationActionPolicy::Cancel
        };
        unsafe { (*handler).call((policy,)) };
        return;
    }
    let saturated = state::with_view(inner.id, &tab, |entry| {
        entry.runtime.navigation.is_saturated()
            || (!entry.can_issue_navigation()
                && !entry.runtime.issuing
                && !entry
                    .runtime
                    .navigation
                    .active()
                    .is_some_and(|active| !active.committed))
    })
    .unwrap_or(true);
    if saturated && !should_download {
        inner.emit_view(
            view_epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab,
                kind: "navigation-saturated".to_string(),
            },
        );
        unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        return;
    }
    let pending_mismatch = state::with_view(inner.id, &tab, |entry| {
        entry.runtime.pending_nav.as_ref().is_some_and(|pending| {
            state::navigation_uri_key(&pending.uri) != state::navigation_uri_key(&uri)
        })
    })
    .unwrap_or(false);
    if pending_mismatch && !should_download {
        unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        return;
    }
    if inner.is_blocked() || !inner.route_configured() {
        let _ = finish_policy_cancel(&inner, &tab, webview, &uri);
        inner.emit_view(
            view_epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab,
                kind: "network-blocked".to_string(),
            },
        );
        unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        return;
    }
    match verdict {
        NavigationVerdict::Allow => {
            if should_download {
                // A Download policy never starts a document. Bind the exact
                // action object to its physical view/owner/route, not the
                // current document or pending successor.
                if download_origin(&inner, &tab, webview).is_some_and(|origin| {
                    intake::remember_action_origin(&inner, &tab, webview, action, origin)
                }) {
                    unsafe { (*handler).call((WKNavigationActionPolicy::Download,)) };
                } else {
                    unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
                }
                return;
            }
            state::with_view(inner.id, &tab, |entry| {
                // A page-initiated main-frame navigation supersedes the prior
                // committed document identity before the new navigation gets a
                // WKNavigation object. A Core-issued load already has its
                // provisional admitted identity and must keep it.
                if entry
                    .runtime
                    .navigation
                    .active()
                    .is_some_and(|active| active.committed)
                {
                    entry.retire_active_navigation();
                }
                entry.runtime.document_guard.prepare_web();
                entry.runtime.pending_nav = Some(PendingNav {
                    uri: uri.clone(),
                    method: method.clone(),
                    user_gesture: gesture,
                });
                entry.runtime.failed_load = false;
                entry.runtime.blocked_nav = false;
            });
            unsafe { (*handler).call((WKNavigationActionPolicy::Allow,)) };
        }
        NavigationVerdict::AllowBlank => {
            let initial = state::with_view(inner.id, &tab, |entry| {
                entry.runtime.document_guard.initial_blank_allowed()
            })
            .unwrap_or(false);
            if !initial {
                let _ = finish_policy_cancel(&inner, &tab, webview, &uri);
                inner.emit_view(
                    view_epoch,
                    DriverEvent::PermissionDenied {
                        tab_id: tab,
                        kind: "navigation-blocked".into(),
                    },
                );
                unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
                return;
            }
            state::with_view(inner.id, &tab, |entry| {
                entry.runtime.pending_nav = None;
                entry.runtime.blocked_nav = false;
            });
            unsafe { (*handler).call((WKNavigationActionPolicy::Allow,)) };
        }
        NavigationVerdict::External { scheme } => {
            let _ = finish_policy_cancel(&inner, &tab, webview, &uri);
            inner.emit_view(
                view_epoch,
                DriverEvent::ExternalProtocol {
                    tab_id: tab,
                    scheme,
                },
            );
            unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        }
        NavigationVerdict::Blocked { reason: _, kind } => {
            let _ = finish_policy_cancel(&inner, &tab, webview, &uri);
            inner.emit_view(
                view_epoch,
                DriverEvent::PermissionDenied {
                    tab_id: tab,
                    kind: kind.to_string(),
                },
            );
            unsafe { (*handler).call((WKNavigationActionPolicy::Cancel,)) };
        }
    }
}

pub(super) fn handle_navigation_response(
    delegate: &NavigationDelegate,
    webview: &WKWebView,
    response: &WKNavigationResponse,
    handler: &block2::Block<dyn Fn(WKNavigationResponsePolicy)>,
) {
    let inner = delegate.ivars().inner.clone();
    let tab = delegate.ivars().tab_id.clone();
    let Some(view_epoch) = live_epoch(&inner, &tab, webview) else {
        unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
        return;
    };
    if super::super::environment::verify_view_binding(&inner, webview).is_err() {
        unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
        return;
    }
    let is_main = unsafe { response.isForMainFrame() };
    let ns_response: Retained<NSURLResponse> = unsafe { response.response() };
    let uri = ns_response
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|value| value.to_string())
        .unwrap_or_default();
    let status = ns_response
        .downcast_ref::<NSHTTPURLResponse>()
        .map(|http| http.statusCode())
        .unwrap_or(0);
    let is_redirect = (300..=399).contains(&status);
    if inner.is_blocked() || !inner.route_configured() {
        inner.emit_view(
            view_epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab,
                kind: "network-blocked".to_string(),
            },
        );
        unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
        return;
    }
    if let Ok(parsed) = url::Url::parse(&uri) {
        if matches!(parsed.scheme(), "http" | "https") && policy::is_reserved_address(&parsed) {
            inner.emit_view(
                view_epoch,
                DriverEvent::PermissionDenied {
                    tab_id: tab,
                    kind: "navigation-blocked".to_string(),
                },
            );
            unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
            return;
        }
    }
    let can_show_mime = unsafe { response.canShowMIMEType() };
    if is_main && is_redirect {
        // Every redirect hop passed the blocked/reserved checks above. The
        // response attribution expectation is only for download proof and is
        // neither consumed nor required for ordinary displayable navigation.
        unsafe { (*handler).call((WKNavigationResponsePolicy::Allow,)) };
        return;
    }
    if response_requires_download_attribution(is_main, is_redirect, can_show_mime) {
        let origin = download_origin(&inner, &tab, webview);
        let Some(origin) = origin else {
            unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
            return;
        };
        if intake::remember_response_origin(&inner, &tab, webview, response, origin) {
            unsafe { (*handler).call((WKNavigationResponsePolicy::Download,)) };
        } else {
            unsafe { (*handler).call((WKNavigationResponsePolicy::Cancel,)) };
        }
        return;
    }
    // Ordinary displayable content is admitted by the live-view and URL/route
    // checks above. Download attribution ambiguity must not cancel it and must
    // not consume a successor's response expectation.
    unsafe { (*handler).call((WKNavigationResponsePolicy::Allow,)) };
}
