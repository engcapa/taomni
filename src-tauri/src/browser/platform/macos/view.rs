//! WKWebView creation, frame/visibility (AppKit flipped coordinates), focus,
//! cross-window migration and teardown for the macOS adapter.
//!
//! Each tab owns an independent `WKWebView` with its own configuration and a
//! non-shared `WKWebsiteDataStore`; it is added as a subview of the Tauri
//! window's content view and never uses Wry/Tauri's shell WebView, user script
//! controllers, message handlers or custom scheme handlers.

use super::delegates::{DownloadDelegate, NavigationDelegate, UiDelegate, webview_url};
use super::navigation::{bind_issued_result, load_and_bind};
use super::state::{self, ViewEntry, ViewRuntime};
use super::{PlatformInner, not_found, proxy_failed};
use crate::browser::driver::ViewSpec;
use crate::browser::model::{BrowserError, ErrorCode};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::NSView;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSString, NSURL, NSURLRequest};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use std::sync::Arc;

fn parent_view(raw: usize) -> Option<&'static NSView> {
    if raw == 0 {
        return None;
    }
    Some(unsafe { &*(raw as *const NSView) })
}

fn crashed_error() -> BrowserError {
    BrowserError::new(ErrorCode::EngineCrashed, true).detail("crashed")
}

/// Compute the AppKit frame for a view from Core's shell CSS/logical layout.
/// CSS coordinates are top-left based; AppKit content views are bottom-left
/// based, so `y` is flipped against the parent's current height.
fn frame_for(inner: &PlatformInner, label: &str, parent: &NSView) -> Option<CGRect> {
    let layout = inner
        .layouts
        .lock()
        .ok()
        .and_then(|layouts| layouts.get(label).cloned())?;
    let suppressed = inner
        .windows
        .lock()
        .ok()
        .and_then(|windows| windows.get(label).map(|state| state.suppressed))
        .unwrap_or(false);
    if suppressed {
        return None;
    }
    let window = parent.window();
    let mapped = window.is_some();
    let iconified = window
        .map(|window| window.isMiniaturized())
        .unwrap_or(false);
    let (x, y, width, height) =
        super::super::decide::effective_layout(Some(&layout), mapped, iconified)?;
    let parent_height = parent.bounds().size.height;
    let top = y as f64;
    let bottom = parent_height - top - height as f64;
    Some(CGRect {
        origin: CGPoint {
            x: x as f64,
            y: bottom.max(0.0),
        },
        size: CGSize {
            width: width as f64,
            height: height as f64,
        },
    })
}

fn apply_frame(entry: &mut ViewEntry, frame: Option<CGRect>) {
    let frame = frame.filter(|_| !entry.runtime.document_guard.quarantined());
    match frame {
        Some(frame) => unsafe {
            entry.webview.setFrame(frame);
            entry.webview.setHidden(false);
        },
        None => unsafe {
            entry.webview.setHidden(true);
        },
    }
}

/// Apply active tab, suppression and layout for one window to all its views.
pub(super) fn apply_window_visibility(inner: &Arc<PlatformInner>, label: &str) {
    let (suppressed, active) = match inner.windows.lock() {
        Ok(windows) => match windows.get(label) {
            Some(state) => (state.suppressed, state.active_tab.clone()),
            None => return,
        },
        Err(_) => return,
    };
    let tabs = state::window_tabs(inner.id, label);
    for tab in tabs {
        let frame = state::with_view(inner.id, &tab, |entry| {
            if suppressed {
                return None;
            }
            let parent = parent_view(entry.parent)?;
            frame_for(inner, label, parent)
        })
        .flatten();
        let is_active = active.as_deref() == Some(tab.as_str());
        let frame = if is_active { frame } else { None };
        state::with_view(inner.id, &tab, |entry| apply_frame(entry, frame));
    }
}

fn build_webview(
    inner: &Arc<PlatformInner>,
    tab: &str,
    store: &objc2_web_kit::WKWebsiteDataStore,
) -> Result<
    (
        Retained<WKWebView>,
        Retained<NavigationDelegate>,
        Retained<UiDelegate>,
        Retained<DownloadDelegate>,
    ),
    BrowserError,
> {
    let mtm = MainThreadMarker::new().ok_or_else(|| BrowserError::unavailable("main-thread"))?;
    let config = unsafe { WKWebViewConfiguration::new(mtm) };
    unsafe {
        config.setWebsiteDataStore(store);
        if config.respondsToSelector(objc2::sel!(setMediaTypesRequiringUserActionForPlayback:)) {
            config.setMediaTypesRequiringUserActionForPlayback(
                objc2_web_kit::WKAudiovisualMediaTypes::All,
            );
        }
        let preferences = config.preferences();
        if preferences.respondsToSelector(objc2::sel!(setFraudulentWebsiteWarningEnabled:)) {
            preferences.setFraudulentWebsiteWarningEnabled(true);
        }
        preferences.setJavaScriptEnabled(true);
        // Let the UI delegate see every popup request; it always returns nil
        // and routes admitted link requests through Core as new tabs.
        preferences.setJavaScriptCanOpenWindowsAutomatically(true);
    }
    let frame = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: 1.0,
            height: 1.0,
        },
    };
    let webview =
        unsafe { WKWebView::initWithFrame_configuration(mtm.alloc::<WKWebView>(), frame, &config) };
    let download = DownloadDelegate::new(inner.clone(), tab.to_string(), mtm);
    let navigation = NavigationDelegate::new(inner.clone(), tab.to_string(), download.clone(), mtm);
    let ui = UiDelegate::new(inner.clone(), tab.to_string(), mtm);
    unsafe {
        webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*navigation)));
        webview.setUIDelegate(Some(ProtocolObject::from_ref(&*ui)));
        webview.setAllowsBackForwardNavigationGestures(true);
    }
    Ok((webview, navigation, ui, download))
}

fn set_zoom_factor(webview: &WKWebView, zoom: f64) {
    unsafe {
        if webview.respondsToSelector(objc2::sel!(setPageZoom:)) {
            webview.setPageZoom(zoom);
        } else {
            webview.setMagnification(zoom);
        }
    }
}

fn hide_entry(entry: &mut ViewEntry) {
    unsafe {
        entry.webview.setHidden(true);
    }
}

/// Main-thread body of `ensure_view`.
pub(super) fn ensure_view_main(
    inner: &Arc<PlatformInner>,
    parent_raw: usize,
    spec: ViewSpec,
) -> Result<(), BrowserError> {
    if inner.is_blocked() {
        return Err(proxy_failed("network-blocked"));
    }
    if !inner.route_configured() {
        return Err(proxy_failed("route-unset"));
    }
    let label = spec.window_label.clone();
    let tab = spec.tab_id.clone();
    let zoom = super::super::decide::clamp_zoom(spec.zoom)?;
    let url = spec.url.clone();
    if parent_view(parent_raw).is_none() {
        return Err(not_found("window"));
    }

    if let Some((crashed, quarantined, saturated, window_label, current_epoch)) =
        state::with_view(inner.id, &tab, |entry| {
            (
                entry.runtime.crashed,
                entry.runtime.document_guard.quarantined(),
                !entry.can_issue_navigation(),
                entry.window_label.clone(),
                entry.runtime.view_epoch,
            )
        })
    {
        if spec.view_epoch < current_epoch {
            return Err(BrowserError::stale_owner("view-epoch"));
        }
        if window_label != label {
            return Err(BrowserError::stale_owner("tab-window"));
        }
        if !crashed && !quarantined && !saturated {
            let target = state::with_view(inner.id, &tab, |entry| {
                let epoch_changed = entry.runtime.view_epoch != spec.view_epoch;
                if epoch_changed {
                    entry.supersede_view_epoch(spec.view_epoch);
                    entry.runtime.pending_nav = None;
                    entry.runtime.failed_load = false;
                    entry.runtime.blocked_nav = false;
                }
                entry.runtime.zoom = zoom;
                let same = !epoch_changed
                    && (entry.runtime.uri == url
                        || entry
                            .runtime
                            .pending_nav
                            .as_ref()
                            .is_some_and(|pending| pending.uri == url));
                let navigate = if !url.trim().is_empty() && !same {
                    entry.runtime.document_guard.prepare_web();
                    entry.runtime.document_guard.development_origin.issue(&url);
                    entry.runtime.pending_nav = Some(state::PendingNav {
                        uri: url.clone(),
                        method: "GET".to_string(),
                        user_gesture: false,
                    });
                    entry.runtime.failed_load = false;
                    entry.runtime.blocked_nav = false;
                    true
                } else {
                    false
                };
                (entry.webview.clone(), navigate)
            });
            let Some((webview, navigate)) = target else {
                return Err(not_found("tab"));
            };
            set_zoom_factor(&webview, zoom);
            if navigate {
                load_and_bind(inner, &tab, &webview, &url)?;
            }
            return Ok(());
        }
        // Crashed or quarantined views are never reused in place. Remove the
        // entry before native teardown so callbacks observe it as retired.
        if let Some(entry) = state::remove_view(inner.id, &tab) {
            destroy_entry(entry);
            inner
                .view_count
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    let store_info = super::environment::ensure_store(inner)?;
    let route_key = store_info.route_key.clone();
    inner.set_store_key(route_key.clone());
    let (webview, navigation, ui, download) = build_webview(inner, &tab, &store_info.store)?;
    super::environment::verify_view_binding(inner, &webview)?;
    if let Some(parent) = parent_view(parent_raw) {
        parent.addSubview(&webview);
    } else {
        return Err(not_found("window"));
    }
    set_zoom_factor(&webview, zoom);
    let frame = {
        let parent = parent_view(parent_raw).ok_or_else(|| not_found("window"))?;
        frame_for(inner, &label, parent)
    };
    if let Some(frame) = frame {
        unsafe {
            webview.setFrame(frame);
        }
    }
    unsafe {
        webview.setHidden(true);
    }
    let mut runtime = ViewRuntime::new(zoom, spec.view_epoch);
    runtime
        .document_guard
        .bind_download(inner.id, runtime.view_id, &tab, &label, route_key);
    let entry = ViewEntry {
        tab_id: tab.clone(),
        window_label: label.clone(),
        parent: parent_raw,
        webview: webview.clone(),
        navigation_delegate: navigation,
        ui_delegate: ui,
        download_delegate: download,
        runtime,
    };
    entry.observe_page();
    state::insert_view(inner.id, entry);
    inner
        .view_count
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut windows) = inner.windows.lock() {
        let window = windows.entry(label.clone()).or_default();
        if !window.tabs.contains(&tab) {
            window.tabs.push(tab.clone());
        }
    }
    if let Ok(mut map) = inner.tab_windows.lock() {
        map.insert(tab.clone(), label);
    }
    if !url.trim().is_empty() {
        state::with_view(inner.id, &tab, |entry| {
            entry.runtime.document_guard.development_origin.issue(&url);
            entry.runtime.pending_nav = Some(state::PendingNav {
                uri: url.clone(),
                method: "GET".to_string(),
                user_gesture: false,
            });
        });
        load_and_bind(inner, &tab, &webview, &url)?;
    }
    Ok(())
}

fn destroy_entry(mut entry: ViewEntry) {
    entry.runtime.document_guard.invalidate_download();
    unsafe {
        entry.webview.stopLoading();
        entry.webview.removeFromSuperview();
    }
    drop(entry);
}

pub(super) fn navigate_main(
    inner: &Arc<PlatformInner>,
    tab: &str,
    url: &str,
    view_epoch: u64,
) -> Result<(), BrowserError> {
    enum Target {
        View(Retained<WKWebView>),
        Rebuild {
            parent: usize,
            label: String,
            zoom: f64,
        },
    }
    let target = state::with_view(inner.id, tab, |entry| -> Result<Target, BrowserError> {
        if view_epoch < entry.runtime.view_epoch {
            return Err(BrowserError::stale_owner("view-epoch"));
        }
        if entry.runtime.crashed {
            return Err(crashed_error());
        }
        if entry.runtime.document_guard.quarantined() || !entry.can_issue_navigation() {
            return Ok(Target::Rebuild {
                parent: entry.parent,
                label: entry.window_label.clone(),
                zoom: entry.runtime.zoom,
            });
        }
        if entry.runtime.view_epoch != view_epoch {
            entry.supersede_view_epoch(view_epoch);
        }
        // Superseding request retires the old admitted navigation before the
        // native load call; the state borrow drops before that call.
        entry.retire_active_navigation();
        entry.runtime.document_guard.prepare_web();
        entry.runtime.document_guard.development_origin.issue(&url);
        entry.runtime.pending_nav = Some(state::PendingNav {
            uri: url.to_string(),
            method: "GET".to_string(),
            user_gesture: false,
        });
        entry.runtime.failed_load = false;
        entry.runtime.blocked_nav = false;
        Ok(Target::View(entry.webview.clone()))
    });
    let target = target.ok_or_else(|| not_found("tab"))??;
    match target {
        Target::View(webview) => load_and_bind(inner, tab, &webview, url),
        Target::Rebuild {
            parent,
            label,
            zoom,
        } => ensure_view_main(
            inner,
            parent,
            ViewSpec {
                tab_id: tab.to_string(),
                window_label: label,
                url: url.to_string(),
                zoom,
                view_epoch,
            },
        ),
    }
}

pub(super) fn navigation_action_main(
    inner: &Arc<PlatformInner>,
    tab: &str,
    action: &'static str,
) -> Result<(), BrowserError> {
    let setup = state::with_view(inner.id, tab, |entry| {
        super::environment::verify_view_binding(inner, &entry.webview)?;
        if entry.runtime.crashed {
            return Err(crashed_error());
        }
        if entry.runtime.document_guard.quarantined() {
            return Err(BrowserError::new(ErrorCode::Unavailable, true).detail("view-quarantined"));
        }
        if !entry.can_issue_navigation() {
            return Err(
                BrowserError::new(ErrorCode::Unavailable, true).detail("view-identity-saturated")
            );
        }
        entry.runtime.document_guard.prepare_web();
        let epoch = entry.runtime.view_epoch;
        let previous = entry
            .begin_navigation_issue(epoch)
            .map_err(|_| BrowserError::unavailable("view-identity-saturated"))?;
        Ok((entry.webview.clone(), previous))
    });
    let (webview, previous) = setup.ok_or_else(|| not_found("tab"))??;
    let returned = unsafe {
        match action {
            "back" => webview.goBack(),
            "forward" => webview.goForward(),
            "reload" => webview.reload(),
            _ => None,
        }
    };
    let uri_key = Some(state::navigation_uri_key(&webview_url(&webview)));
    let missing = returned.is_none();
    bind_issued_result(inner, tab, &webview, returned, previous, uri_key)?;
    if missing {
        // WebKit returns nil when it did not provide a navigation; the
        // binding above has already rolled back the unissued identity.
        return Err(BrowserError::unavailable(if action == "reload" {
            "navigation-not-started"
        } else {
            "history-not-submitted"
        }));
    }
    Ok(())
}

pub(super) fn stop_main(inner: &Arc<PlatformInner>, tab: &str) -> Result<(), BrowserError> {
    let webview = state::with_view(inner.id, tab, |entry| {
        if entry.runtime.crashed {
            None
        } else {
            Some(entry.webview.clone())
        }
    })
    .ok_or_else(|| not_found("tab"))?;
    if let Some(webview) = webview {
        unsafe {
            webview.stopLoading();
        }
    }
    Ok(())
}

pub(super) fn set_zoom_main(
    inner: &Arc<PlatformInner>,
    tab: &str,
    zoom: f64,
) -> Result<(), BrowserError> {
    state::with_view(inner.id, tab, |entry| {
        set_zoom_factor(&entry.webview, zoom);
        entry.runtime.zoom = zoom;
        Ok(())
    })
    .unwrap_or_else(|| Err(not_found("tab")))
}

pub(super) fn focus_tab_main(
    inner: &Arc<PlatformInner>,
    label: &str,
    tab: &str,
) -> Result<(), BrowserError> {
    state::with_view(inner.id, tab, |entry| {
        if entry.window_label != label {
            return Err(BrowserError::stale_owner("tab-window"));
        }
        if let Some(window) = entry.webview.window() {
            unsafe {
                window.makeFirstResponder(Some(&entry.webview));
            }
        }
        Ok(())
    })
    .unwrap_or_else(|| Err(not_found("tab")))
}

pub(super) fn focus_shell_main(
    inner: &Arc<PlatformInner>,
    label: &str,
) -> Result<(), BrowserError> {
    let Some(tab) = state::window_tabs(inner.id, label).into_iter().next() else {
        return Ok(());
    };
    let Some(parent_raw) = state::with_view(inner.id, &tab, |entry| entry.parent) else {
        return Ok(());
    };
    let Some(parent) = parent_view(parent_raw) else {
        return Ok(());
    };
    let Some(window) = parent.window() else {
        return Ok(());
    };
    let ours: Vec<usize> = state::window_tabs(inner.id, label)
        .iter()
        .filter_map(|tab| {
            state::with_view(inner.id, tab, |entry| {
                Retained::as_ptr(&entry.webview) as usize
            })
        })
        .collect();
    let subviews = parent.subviews();
    for index in 0..subviews.count() {
        let view = subviews.objectAtIndex(index);
        let pointer = Retained::as_ptr(&view) as usize;
        if ours.contains(&pointer) {
            continue;
        }
        window.makeFirstResponder(Some(&*view));
        return Ok(());
    }
    let _ = window.makeFirstResponder(None);
    Ok(())
}

pub(super) fn show_tab_main(
    inner: &Arc<PlatformInner>,
    label: &str,
    tab: &str,
) -> Result<(), BrowserError> {
    let belongs = state::with_view(inner.id, tab, |entry| {
        entry.window_label == label
            && !entry.runtime.crashed
            && !entry.runtime.document_guard.quarantined()
    })
    .unwrap_or(false);
    if !belongs {
        return Err(not_found("tab"));
    }
    {
        let mut windows = inner.windows.lock().map_err(|_| proxy_failed("window"))?;
        let Some(window) = windows.get_mut(label) else {
            return Err(not_found("window"));
        };
        window.suppressed = false;
        window.active_tab = Some(tab.to_string());
    }
    apply_window_visibility(inner, label);
    Ok(())
}

pub(super) fn hide_window_views_main(inner: &Arc<PlatformInner>, label: &str) {
    let tabs = {
        let Ok(mut windows) = inner.windows.lock() else {
            return;
        };
        let Some(window) = windows.get_mut(label) else {
            return;
        };
        window.suppressed = true;
        window.tabs.clone()
    };
    for tab in tabs {
        state::with_view(inner.id, &tab, |entry| hide_entry(entry));
    }
}

pub(super) fn set_window_layout_main(inner: &Arc<PlatformInner>, label: &str) {
    apply_window_visibility(inner, label);
}

pub(super) fn move_views_main(
    inner: &Arc<PlatformInner>,
    target_label: &str,
    target_parent_raw: usize,
    tabs: &[String],
) -> Result<(), BrowserError> {
    let target_exists = inner
        .windows
        .lock()
        .map(|windows| windows.contains_key(target_label))
        .unwrap_or(false);
    if !target_exists {
        return Err(not_found("window"));
    }
    let Some(target_parent) = parent_view(target_parent_raw) else {
        return Err(not_found("window"));
    };
    let mut previous: Vec<(String, String)> = Vec::with_capacity(tabs.len());
    for tab in tabs {
        let found = state::with_view(inner.id, tab, |entry| {
            if entry.runtime.crashed {
                None
            } else {
                Some(entry.window_label.clone())
            }
        });
        let Some(window_label) = found else {
            return Err(not_found("tab"));
        };
        let Some(window_label) = window_label else {
            return Err(crashed_error());
        };
        previous.push((tab.clone(), window_label));
    }
    for (tab, old_label) in previous {
        let webview = state::with_view(inner.id, &tab, |entry| {
            entry
                .runtime
                .document_guard
                .transfer_download_owner(target_label);
            entry.window_label = target_label.to_string();
            entry.parent = target_parent_raw;
            entry.webview.clone()
        });
        let Some(webview) = webview else {
            return Err(not_found("tab"));
        };
        // Reparent outside the registry borrow: AppKit may synchronously emit
        // callbacks while views are detached/attached.
        unsafe {
            webview.removeFromSuperview();
            target_parent.addSubview(&webview);
            webview.setHidden(true);
        }
        if let Ok(mut windows) = inner.windows.lock() {
            if let Some(old) = windows.get_mut(&old_label) {
                old.tabs.retain(|id| id != &tab);
                if old.active_tab.as_deref() == Some(tab.as_str()) {
                    old.active_tab = None;
                }
            }
            let target = windows.entry(target_label.to_string()).or_default();
            if !target.tabs.contains(&tab) {
                target.tabs.push(tab.clone());
            }
            target.suppressed = true;
        }
        if let Ok(mut map) = inner.tab_windows.lock() {
            map.insert(tab.clone(), target_label.to_string());
        }
    }
    for tab in tabs {
        let frame = state::with_view(inner.id, tab, |entry| {
            let parent = parent_view(entry.parent)?;
            let frame = frame_for(inner, target_label, parent);
            if let Some(frame) = frame {
                unsafe {
                    entry.webview.setFrame(frame);
                }
            }
            Some(())
        })
        .flatten();
        let _ = frame;
    }
    Ok(())
}

pub(super) fn destroy_view_main(inner: &Arc<PlatformInner>, tab: &str) {
    let Some(entry) = state::remove_view(inner.id, tab) else {
        return;
    };
    let label = entry.window_label.clone();
    destroy_entry(entry);
    inner
        .view_count
        .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut windows) = inner.windows.lock() {
        if let Some(window) = windows.get_mut(&label) {
            window.tabs.retain(|id| id != tab);
            if window.active_tab.as_deref() == Some(tab) {
                window.active_tab = None;
            }
        }
    }
    if let Ok(mut map) = inner.tab_windows.lock() {
        map.remove(tab);
    }
}

pub(super) fn destroy_window_main(inner: &Arc<PlatformInner>, label: &str) {
    for entry in state::take_window_views(inner.id, label) {
        let tab = entry.tab_id.clone();
        destroy_entry(entry);
        inner
            .view_count
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut map) = inner.tab_windows.lock() {
            map.remove(&tab);
        }
    }
    if let Ok(mut windows) = inner.windows.lock() {
        windows.remove(label);
    }
    if let Ok(mut layouts) = inner.layouts.lock() {
        layouts.remove(label);
    }
}

pub(super) fn block_network_main(inner: &Arc<PlatformInner>) -> Result<(), BrowserError> {
    super::downloads::engine_cancel_all();
    for entry in state::drain_driver(inner.id) {
        destroy_entry(entry);
    }
    inner
        .view_count
        .store(0, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut windows) = inner.windows.lock() {
        for window in windows.values_mut() {
            window.tabs.clear();
            window.active_tab = None;
        }
    }
    if let Ok(mut map) = inner.tab_windows.lock() {
        map.clear();
    }
    Ok(())
}

pub(super) fn held_views_main(inner: &Arc<PlatformInner>, tabs: &[String]) -> Vec<String> {
    let live = state::view_tabs(inner.id);
    tabs.iter()
        .filter(|tab| live.iter().any(|live| live == *tab))
        .cloned()
        .collect()
}
