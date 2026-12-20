//! WKWebView document identity, quarantine and observable state.

use super::super::super::decide;
use super::super::PlatformInner;
use super::super::state;
use super::webview_url;
use crate::browser::driver::DriverEvent;
use objc2_web_kit::WKWebView;
use std::sync::Arc;

pub(super) fn current_view(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView) -> bool {
    state::with_view(inner.id, tab, |entry| std::ptr::eq(&*entry.webview, view)).unwrap_or(false)
}

pub(super) fn reject_document(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView, uri: &str) {
    let token = state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, view) {
            return None;
        }
        entry.runtime.document_guard.reject(uri)
    })
    .flatten();
    if let Some(token) = token {
        unsafe {
            view.setHidden(true);
        }
        inner.emit(DriverEvent::DocumentRejected {
            tab_id: tab.to_string(),
            token,
        });
        unsafe {
            view.stopLoading();
        }
    }
}

pub(super) fn emit_history(inner: &Arc<PlatformInner>, tab: &str, webview: &WKWebView) {
    if !state::with_view(inner.id, tab, |entry| {
        std::ptr::eq(&*entry.webview, webview) && !entry.runtime.document_guard.quarantined()
    })
    .unwrap_or(false)
    {
        return;
    }
    let (back, forward) = unsafe { (webview.canGoBack(), webview.canGoForward()) };
    inner.emit(DriverEvent::HistoryChanged {
        tab_id: tab.to_string(),
        can_go_back: back,
        can_go_forward: forward,
    });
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
        inner.emit(DriverEvent::TitleChanged {
            tab_id: tab.to_string(),
            title,
        });
    }
}

pub(super) fn refresh_page(inner: &Arc<PlatformInner>, tab: &str, view: &WKWebView) {
    if unsafe { view.isLoading() } {
        return;
    }
    if !current_view(inner, tab, view) {
        return;
    }
    let raw = webview_url(view);
    // Before a native view has loaded anything, WKWebView may expose no URL.
    if raw.is_empty()
        && state::with_view(inner.id, tab, |entry| {
            entry.runtime.document_guard.initial_blank_allowed()
        })
        .unwrap_or(false)
    {
        return;
    }
    let Ok(url) = decide::validate_target_url(&raw) else {
        reject_document(inner, tab, view, &raw);
        return;
    };
    let changed = state::with_view(inner.id, tab, |entry| {
        if !std::ptr::eq(&*entry.webview, view) || entry.runtime.pending_nav.is_some() {
            return false;
        }
        entry.runtime.document_guard.accept_web_document();
        if entry.runtime.uri == url {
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
