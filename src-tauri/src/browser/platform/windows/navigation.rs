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
    match decide::classify_navigation_url(&uri) {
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
            let _ = unsafe { args.SetCancel(true) };
            let admitted = navigation_id.and_then(|id| {
                state::with_view(inner.id, tab, |entry| {
                    let epoch = entry.runtime.view_epoch;
                    if entry.webview.as_raw() != sender.as_raw()
                        || entry.runtime.crashed
                        || entry.runtime.document_guard.quarantined()
                        || !entry
                            .runtime
                            .navigation
                            .admit_start(epoch, id, Some(uri_key.clone()))
                    {
                        return None;
                    }
                    entry.runtime.pending_nav = None;
                    entry.runtime.blocked_nav = true;
                    Some(entry.runtime.view_epoch)
                })
                .flatten()
            });
            if let Some(epoch) = admitted {
                if !is_redirect && !(user_initiated && super::popup::external(&inner, tab, &uri)) {
                    inner.emit_view(
                        epoch,
                        DriverEvent::ExternalProtocol {
                            tab_id: tab.to_string(),
                            scheme,
                        },
                    );
                }
            }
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
