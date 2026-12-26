//! Windows main-frame navigation admission bound to view/navigation epochs.

use super::super::decide::{self, NavigationVerdict};
use super::PlatformInner;
use super::handlers::{bool_arg, take_uri};
use super::state;
use super::view_guard::{live_view_epoch, navigation_starting_id, navigation_uri_key};
use crate::browser::driver::DriverEvent;
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::Interface;

pub(super) fn handle_navigation_starting(
    inner: &Arc<PlatformInner>,
    tab: &str,
    sender: Option<ICoreWebView2>,
    args: Option<ICoreWebView2NavigationStartingEventArgs>,
    protocol_guard: bool,
) {
    let (Some(sender), Some(args)) = (sender, args) else {
        return;
    };
    let Some(view_epoch) = live_view_epoch(&inner, tab, &sender) else {
        let _ = unsafe { args.SetCancel(true) };
        return;
    };
    let navigation_id = navigation_starting_id(&args);
    let uri = take_uri(|ptr| unsafe { args.Uri(ptr) });
    let uri_key = navigation_uri_key(&uri);
    let is_redirect = bool_arg(|ptr| unsafe { args.IsRedirected(ptr) });
    let user_initiated = bool_arg(|ptr| unsafe { args.IsUserInitiated(ptr) });
    let pending_mismatch = state::with_view(inner.id, tab, |entry| {
        entry.webview.as_raw() == sender.as_raw()
            && !is_redirect
            && entry
                .runtime
                .pending_nav
                .as_ref()
                .is_some_and(|pending| navigation_uri_key(&pending.uri) != uri_key)
    })
    .unwrap_or(false);
    if pending_mismatch {
        let _ = unsafe { args.SetCancel(true) };
        return;
    }
    if inner.is_blocked() || !inner.route_configured() {
        let _ = unsafe { args.SetCancel(true) };
        let admitted = navigation_id.and_then(|id| {
            state::with_view(inner.id, tab, |entry| {
                if entry.webview.as_raw() != sender.as_raw()
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return None;
                }
                let epoch = entry.runtime.view_epoch;
                let admitted = if is_redirect {
                    entry
                        .runtime
                        .navigation
                        .admit_redirect(epoch, id, Some(uri_key.clone()))
                } else {
                    entry
                        .runtime
                        .navigation
                        .admit_start(epoch, id, Some(uri_key.clone()))
                };
                if !admitted {
                    return None;
                }
                entry.runtime.blocked_nav = true;
                entry.runtime.pending_nav = None;
                Some(epoch)
            })
            .flatten()
        });
        if let Some(epoch) = admitted {
            inner.emit_view(
                epoch,
                DriverEvent::PermissionDenied {
                    tab_id: tab.to_string(),
                    kind: "network-blocked".to_string(),
                },
            );
        }
        return;
    }
    let same = super::handlers::fetch_same_origin(unsafe { args.RequestHeaders() });
    let verdict = state::with_view(inner.id, tab, |v| {
        let current = &v.runtime;
        let explicit = !is_redirect
            && current
                .pending_nav
                .as_ref()
                .is_some_and(|p| navigation_uri_key(&p.uri) == uri_key);
        decide::scoped_navigation(
            &uri,
            Some(&current.document_guard.development_origin),
            same.then_some(uri.as_str()),
            explicit,
        )
    })
    .unwrap_or_else(|| decide::scoped_navigation(&uri, None, None, false));
    match verdict {
        NavigationVerdict::Allow => {
            let Some(id) = navigation_id else {
                let _ = unsafe { args.SetCancel(true) };
                inner.emit_view(
                    view_epoch,
                    DriverEvent::PermissionDenied {
                        tab_id: tab.to_string(),
                        kind: "navigation-identity".to_string(),
                    },
                );
                return;
            };
            let current = state::with_view(inner.id, tab, |entry| {
                if entry.webview.as_raw() != sender.as_raw()
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return None;
                }
                let epoch = entry.runtime.view_epoch;
                if let Some(pending) = &entry.runtime.pending_nav
                    && !is_redirect
                    && navigation_uri_key(&pending.uri) != uri_key
                {
                    return None;
                }
                let admitted = if is_redirect {
                    entry
                        .runtime
                        .navigation
                        .admit_redirect(epoch, id, Some(uri_key.clone()))
                } else {
                    entry
                        .runtime
                        .navigation
                        .admit_start(epoch, id, Some(uri_key.clone()))
                };
                if !admitted {
                    return None;
                }
                entry.runtime.document_guard.begin_web();
                let pending = entry.runtime.pending_nav.take();
                let popup = pending.is_none() && entry.runtime.popup_document.is_some();
                if is_redirect || pending.is_some() {
                    entry.runtime.popup_document = None;
                }
                entry.runtime.pending_relay_failure = None;
                entry.runtime.failed_load = false;
                entry.runtime.blocked_nav = false;
                Some((
                    entry.runtime.view_epoch,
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
                ))
            })
            .flatten();
            let Some((view_epoch, method, gesture, redirect)) = current else {
                let _ = unsafe { args.SetCancel(true) };
                return;
            };
            super::popup::invalidate(&inner, tab);
            if let Ok(url) = decide::validate_target_url(&uri) {
                inner.emit_view(
                    view_epoch,
                    DriverEvent::LoadStarted {
                        tab_id: tab.to_string(),
                        url,
                        is_main_frame: true,
                        method,
                        user_gesture: gesture,
                        is_redirect: redirect,
                    },
                );
            }
        }
        NavigationVerdict::AllowBlank => {
            let initial = state::with_view(inner.id, tab, |entry| {
                if entry.webview.as_raw() != sender.as_raw()
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return false;
                }
                entry.runtime.document_guard.initial_blank_allowed()
            })
            .unwrap_or(false);
            if !initial {
                let _ = unsafe { args.SetCancel(true) };
                let admitted = navigation_id.and_then(|id| {
                    state::with_view(inner.id, tab, |entry| {
                        if entry.webview.as_raw() != sender.as_raw()
                            || entry.runtime.crashed
                            || entry.runtime.document_guard.quarantined()
                        {
                            return None;
                        }
                        let epoch = entry.runtime.view_epoch;
                        if !entry
                            .runtime
                            .navigation
                            .admit_start(epoch, id, Some(uri_key.clone()))
                        {
                            return None;
                        }
                        entry.runtime.pending_nav = None;
                        Some(epoch)
                    })
                    .flatten()
                });
                if let Some(epoch) = admitted {
                    inner.emit_view(
                        epoch,
                        DriverEvent::PermissionDenied {
                            tab_id: tab.to_string(),
                            kind: "navigation-blocked".into(),
                        },
                    );
                }
                return;
            }
            let Some(id) = navigation_id else {
                let _ = unsafe { args.SetCancel(true) };
                return;
            };
            let admitted = state::with_view(inner.id, tab, |entry| {
                if entry.webview.as_raw() != sender.as_raw()
                    || entry.runtime.crashed
                    || entry.runtime.document_guard.quarantined()
                {
                    return None;
                }
                let epoch = entry.runtime.view_epoch;
                if !entry
                    .runtime
                    .navigation
                    .admit_start(epoch, id, Some(uri_key.clone()))
                {
                    return None;
                }
                entry.runtime.pending_nav = None;
                entry.runtime.blocked_nav = false;
                Some(epoch)
            })
            .flatten();
            if admitted.is_none() {
                let _ = unsafe { args.SetCancel(true) };
                return;
            }
            super::popup::invalidate(&inner, tab);
        }
        NavigationVerdict::External { scheme } => {
            // NavigationStarting lacks the initiating document. Only hand this
            // request to a successfully installed, deny-first *original* OS
            // launch handler. Do not replace the committed web document.
            if protocol_guard
                && user_initiated
                && !is_redirect
                && navigation_id.is_some()
                && super::view_guard::live_document_epoch(inner, tab, &sender).is_some()
                && taomni_browser_routing::protocol::inspect(&uri, false).is_some()
            {
                return;
            }
            let _ = unsafe { args.SetCancel(true) };
            inner.emit_view(
                view_epoch,
                DriverEvent::ExternalProtocol {
                    tab_id: tab.into(),
                    scheme,
                },
            );
        }
        NavigationVerdict::Blocked { reason: _, kind } => {
            let _ = unsafe { args.SetCancel(true) };
            let admitted = navigation_id.and_then(|id| {
                state::with_view(inner.id, tab, |entry| {
                    if entry.webview.as_raw() != sender.as_raw()
                        || entry.runtime.crashed
                        || entry.runtime.document_guard.quarantined()
                    {
                        return None;
                    }
                    let epoch = entry.runtime.view_epoch;
                    if !entry
                        .runtime
                        .navigation
                        .admit_start(epoch, id, Some(uri_key.clone()))
                    {
                        return None;
                    }
                    entry.runtime.pending_nav = None;
                    entry.runtime.blocked_nav = true;
                    Some(epoch)
                })
                .flatten()
            });
            if let Some(epoch) = admitted {
                if !is_redirect {
                    inner.emit_view(
                        epoch,
                        DriverEvent::PermissionDenied {
                            tab_id: tab.to_string(),
                            kind: kind.to_string(),
                        },
                    );
                }
            }
        }
    }
}
