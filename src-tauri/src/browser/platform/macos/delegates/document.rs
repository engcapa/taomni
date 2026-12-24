//! WKWebView document identity, quarantine and observable state.

use super::super::super::decide;
use super::super::super::navigation::is_invalid_top_level_document;
use super::super::PlatformInner;
use super::super::state;
use super::webview_url;
use crate::browser::driver::DriverEvent;
use objc2_web_kit::WKWebView;
use std::sync::Arc;

pub(super) fn current_view(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView) -> bool {
    state::with_view(inner.id, tab, |entry| std::ptr::eq(&*entry.webview, view)).unwrap_or(false)
}

/// Origin-view validation for callbacks: retired (different view), crashed or
/// quarantined views never mutate or emit for the successor tab. Returns the
/// current Core-issued view epoch.
pub(super) fn live_epoch(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView) -> Option<u64> {
    state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, view)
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
    view: &WKWebView,
) -> Option<u64> {
    state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, view)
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

pub(super) fn reject_document(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView, uri: &str) {
    quarantine_with(inner, tab, view, Some(uri));
}

/// An unadmitted actual native document must not be shown even if its URL is HTTP.
pub(in crate::browser::platform::macos) fn quarantine_unadmitted(
    inner: &Arc<PlatformInner>,
    tab: &str,
    view: &WKWebView,
) {
    quarantine_with(inner, tab, view, None);
}

fn quarantine_with(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView, uri: Option<&str>) {
    let rejected = state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, view) {
            return None;
        }
        let token = match uri {
            Some(uri) => entry.runtime.document_guard.reject(uri),
            None => entry.runtime.document_guard.quarantine(),
        }?;
        Some((token, entry.runtime.view_epoch))
    })
    .flatten();
    if let Some((token, view_epoch)) = rejected {
        unsafe {
            view.setHidden(true);
        }
        inner.emit_view(
            view_epoch,
            DriverEvent::DocumentRejected {
                tab_id: tab.to_string(),
                token,
            },
        );
        unsafe {
            view.stopLoading();
        }
    }
}

pub(super) fn emit_history(inner: &Arc<PlatformInner>, tab: &str, webview: &WKWebView) {
    let Some(view_epoch) = live_document_epoch(inner, tab, webview) else {
        return;
    };
    let (back, forward) = unsafe { (webview.canGoBack(), webview.canGoForward()) };
    inner.emit_view(
        view_epoch,
        DriverEvent::HistoryChanged {
            tab_id: tab.to_string(),
            can_go_back: back,
            can_go_forward: forward,
        },
    );
}

pub(super) fn emit_title(inner: &Arc<PlatformInner>, tab: &str, webview: &WKWebView) {
    let title = unsafe {
        webview
            .title()
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    let changed = state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, webview)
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
        inner.emit_view(
            view_epoch,
            DriverEvent::TitleChanged {
                tab_id: tab.to_string(),
                title,
            },
        );
    }
}

pub(super) fn refresh_page(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView) {
    if unsafe { view.isLoading() } {
        return;
    }
    if live_epoch(inner, tab, view).is_none() {
        return;
    }
    let raw = webview_url(view);
    // Before a native view has loaded anything, WKWebView may expose no URL.
    if raw.is_empty()
        && state::with_view(inner.id, tab, |entry| {
            std::ptr::eq(&*entry.webview, view)
                && !entry.runtime.document_guard.quarantined()
                && entry.runtime.document_guard.initial_blank_allowed()
        })
        .unwrap_or(false)
    {
        return;
    }
    // The actual current live top-level document must be validated before
    // business-event identity/pending gates: an invalid/unsupported document
    // that WebKit has made current must be quarantined even if KVO/URI identity
    // does not match an admitted navigation. DocumentGuard preserves the real
    // initial-blank exemption.
    let initial_blank_allowed = state::with_view(inner.id, tab, |entry| {
        std::ptr::eq(&*entry.webview, view)
            && !entry.runtime.document_guard.quarantined()
            && entry.runtime.document_guard.initial_blank_allowed()
    })
    .unwrap_or(false);
    if is_invalid_top_level_document(&raw, initial_blank_allowed) {
        reject_document(inner, tab, view, &raw);
        return;
    }
    let uri_key = state::navigation_uri_key(&raw);
    let decision = state::with_view(inner.id, tab, |entry| -> Option<(u64, String, bool)> {
        if !std::ptr::eq(&*entry.webview, view)
            || entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
            || entry.runtime.failed_load
        {
            return None;
        }
        let epoch = entry.runtime.view_epoch;
        if let Some(pending) = entry.runtime.pending_nav.as_ref() {
            // WK can issue a second policy action for a server redirect
            // without a second didStart. After commit a late KVO title may
            // still belong to that same destination. Never consume an action,
            // change the URL, or update document grants on this path.
            if entry.runtime.issuing
                || !entry.runtime.navigation.pending_title_matches(
                    epoch,
                    &uri_key,
                    &entry.runtime.uri,
                    &state::navigation_uri_key(&pending.uri),
                )
            {
                return None;
            }
            return Some((epoch, uri_key.clone(), false));
        }
        let epoch = entry.runtime.navigation.allow_page_uri(epoch, &uri_key)?;
        let url = decide::validate_target_url(&raw).ok()?;
        entry
            .runtime
            .document_guard
            .development_origin
            .committed(&url);
        entry.runtime.document_guard.accept_web_document();
        if entry.runtime.uri == url {
            return Some((epoch, url, false));
        }
        entry.runtime.uri = url.clone();
        Some((epoch, url, true))
    })
    .flatten();
    if let Some((view_epoch, url, changed)) = decision {
        if changed {
            inner.emit_view(
                view_epoch,
                DriverEvent::UriChanged {
                    tab_id: tab.to_string(),
                    url,
                    is_main_frame: true,
                },
            );
            emit_history(inner, tab, view);
        }
        emit_title(inner, tab, view);
    }
}
