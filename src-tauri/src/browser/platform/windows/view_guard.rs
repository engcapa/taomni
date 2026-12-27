//! Origin-view validation and epoch stamping helpers for Windows callbacks.

use super::super::decide;
use super::super::navigation::{NavigationGate, ViewOrigin};
use super::PlatformInner;
use super::state;
use crate::browser::driver::DriverEvent;
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::Interface;

/// Origin view validation: a retired, crashed or quarantined view can never
/// observe or mutate the successor tab. Returns the view's Core epoch.
pub(super) fn live_view_epoch(
    inner: &Arc<PlatformInner>,
    tab: &str,
    view: &ICoreWebView2,
) -> Option<u64> {
    state::with_view(inner.id, tab, |entry| {
        if entry.webview.as_raw() != view.as_raw()
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return None;
        }
        Some(entry.runtime.view_epoch)
    })
    .flatten()
}

/// Live origin view with an admitted current document/navigation identity.
pub(super) fn live_document_epoch(
    inner: &Arc<PlatformInner>,
    tab: &str,
    view: &ICoreWebView2,
) -> Option<u64> {
    state::with_view(inner.id, tab, |entry| {
        if entry.webview.as_raw() != view.as_raw()
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return None;
        }
        entry
            .runtime
            .navigation
            .document_epoch(entry.runtime.view_epoch)
    })
    .flatten()
}

/// Apply a verified Windows NavigationCompleted event through the same gate
/// transition used by the native handler. A successful completion commits the
/// admitted identity even when WebView2 emits no SourceChanged (reload/same
/// URL); a failed/cancelled terminal retires it.
pub(super) fn apply_navigation_completion(
    gate: &mut NavigationGate,
    epoch: u64,
    navigation_id: Option<u64>,
    completed_ok: bool,
) -> Option<u64> {
    gate.complete_navigation(epoch, navigation_id, completed_ok)
}

/// DownloadStarting identifies the actual sender but not a document.
pub(super) fn current_download_origin(
    inner: &Arc<PlatformInner>,
    tab: &str,
    view: &ICoreWebView2,
) -> Option<ViewOrigin> {
    if inner.is_blocked() {
        return None;
    }
    let route = inner.route_key().ok()?;
    state::with_view(inner.id, tab, |entry| {
        if entry.webview.as_raw() != view.as_raw()
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return None;
        }
        let binding = entry.runtime.document_guard.download_binding()?;
        binding
            .matches(inner.id, tab, &entry.window_label, &route)
            .then(|| ViewOrigin::download(binding))
    })
    .flatten()
}

pub(super) fn download_origin_valid(
    inner: &Arc<PlatformInner>,
    tab: &str,
    view: Option<&ICoreWebView2>,
    origin: &ViewOrigin,
) -> bool {
    if inner.is_blocked() {
        return false;
    }
    let Ok(route) = inner.route_key() else {
        return false;
    };
    state::with_view(inner.id, tab, |entry| {
        if view.is_some_and(|view| entry.webview.as_raw() != view.as_raw())
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
        {
            return false;
        }
        let binding = entry.runtime.document_guard.download_binding();
        binding
            .as_ref()
            .is_some_and(|binding| binding.matches(inner.id, tab, &entry.window_label, &route))
            && origin.matches_download(binding)
    })
    .unwrap_or(false)
}

/// Canonical comparison key for non-id-bearing SourceChanged/KVO gates.
pub(super) fn navigation_uri_key(raw: &str) -> String {
    decide::validate_target_url(raw).unwrap_or_else(|_| raw.trim().to_string())
}

pub(super) fn navigation_starting_id(
    args: &ICoreWebView2NavigationStartingEventArgs,
) -> Option<u64> {
    let mut id = 0u64;
    unsafe { args.NavigationId(&mut id) }.ok().map(|_| id)
}

pub(super) fn navigation_completed_id(
    args: &ICoreWebView2NavigationCompletedEventArgs,
) -> Option<u64> {
    let mut id = 0u64;
    unsafe { args.NavigationId(&mut id) }.ok().map(|_| id)
}

pub(super) fn reject_document(
    inner: &Arc<PlatformInner>,
    tab: &str,
    view: &ICoreWebView2,
    uri: &str,
) {
    let rejection = state::with_view(inner.id, tab, |entry| {
        if entry.webview.as_raw() != view.as_raw() {
            return None;
        }
        entry
            .runtime
            .document_guard
            .reject(uri)
            .map(|token| (token, entry.runtime.view_epoch, entry.controller.clone()))
    })
    .flatten();
    if let Some((token, view_epoch, controller)) = rejection {
        unsafe {
            let _ = controller.SetIsVisible(false);
        }
        inner.emit_view(
            view_epoch,
            DriverEvent::DocumentRejected {
                tab_id: tab.to_string(),
                token,
            },
        );
        unsafe {
            let _ = view.Stop();
        }
    }
}

pub(super) fn emit_history(inner: &Arc<PlatformInner>, tab: &str, webview: &ICoreWebView2) {
    let Some(view_epoch) = live_document_epoch(inner, tab, webview) else {
        return;
    };
    let mut back = windows::core::BOOL::default();
    let mut forward = windows::core::BOOL::default();
    let ok_back = unsafe { webview.CanGoBack(&mut back) }.is_ok();
    let ok_forward = unsafe { webview.CanGoForward(&mut forward) }.is_ok();
    if ok_back || ok_forward {
        inner.emit_view(
            view_epoch,
            DriverEvent::HistoryChanged {
                tab_id: tab.to_string(),
                can_go_back: back.as_bool(),
                can_go_forward: forward.as_bool(),
            },
        );
    }
}
