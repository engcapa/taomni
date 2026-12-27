//! Window, tab, focus, find and teardown operations (UI-thread bodies).

use super::state::{self, FindState};
use super::{PlatformInner, not_found, proxy_failed};
use crate::browser::driver::DriverEvent;
use crate::browser::model::{BrowserError, ErrorCode};
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
    FindStartCompletedHandler,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    GW_CHILD, GW_HWNDNEXT, GetWindow, SWP_NOACTIVATE, SWP_NOZORDER, SetParent, SetWindowPos,
};
use windows::core::{HSTRING, Interface};

impl super::PlatformDriver {
    pub(crate) fn destroy_rejected_view(
        &self,
        tab_id: &str,
        token: u64,
    ) -> Result<bool, BrowserError> {
        let app = self.attached_app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        super::dispatch_app(&app, inner.clone(), move || {
            let matches = state::with_view(inner.id, &tab, |entry| {
                entry.runtime.document_guard.matches(token)
            })
            .unwrap_or(false);
            if matches {
                destroy_view_main(&inner, &tab);
            }
            Ok(matches)
        })
    }
}

fn find_unavailable() -> BrowserError {
    BrowserError::new(ErrorCode::Unsupported, false).detail("find")
}

fn emit_find_counts(inner: &Arc<PlatformInner>, tab: &str, failed: bool) {
    let counts = state::with_view(inner.id, tab, |entry| {
        let find = entry.find.as_ref()?;
        let mut matches = 0i32;
        let mut active = -1i32;
        unsafe {
            let _ = find.find.MatchCount(&mut matches);
            let _ = find.find.ActiveMatchIndex(&mut active);
        }
        Some((
            matches.max(0),
            if active >= 0 { active + 1 } else { 0 },
            find.query.clone(),
        ))
    })
    .flatten();
    let Some((matches, current, query)) = counts else {
        return;
    };
    inner.emit(DriverEvent::FindResult {
        tab_id: tab.to_string(),
        query,
        matches: if failed { 0 } else { matches },
        current: if failed { 0 } else { current },
        failed,
    });
}

fn ensure_find_state(
    inner: &Arc<PlatformInner>,
    tab: &str,
    webview: &ICoreWebView2,
) -> Result<(), BrowserError> {
    let has_find = state::with_view(inner.id, tab, |entry| entry.find.is_some()).unwrap_or(false);
    if has_find {
        return Ok(());
    }
    let find = unsafe {
        webview
            .cast::<ICoreWebView2_28>()
            .map_err(|_| find_unavailable())?
            .Find()
            .map_err(|_| find_unavailable())?
    };
    let mut token: i64 = 0;
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            find.add_MatchCountChanged(
                &FindMatchCountChangedEventHandler::create(Box::new(move |_, _| {
                    emit_find_counts(&inner, &tab, false);
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|_| find_unavailable())?;
        }
    }
    {
        let inner = inner.clone();
        let tab = tab.to_string();
        unsafe {
            find.add_ActiveMatchIndexChanged(
                &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |_, _| {
                    emit_find_counts(&inner, &tab, false);
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|_| find_unavailable())?;
        }
    }
    let stored = state::with_view(inner.id, tab, |entry| {
        entry.find = Some(FindState {
            find,
            query: String::new(),
        });
    })
    .ok_or_else(|| not_found("tab"))?;
    let _ = stored;
    Ok(())
}

pub(super) fn find_main(
    inner: &Arc<PlatformInner>,
    tab: &str,
    text: &str,
    forward: bool,
) -> Result<(), BrowserError> {
    if text.is_empty() {
        return clear_find_main(inner, tab);
    }
    let (webview, env) = state::with_view(inner.id, tab, |entry| {
        (entry.webview.clone(), state::env_get(inner.id))
    })
    .ok_or_else(|| not_found("tab"))?;
    let Some((env, _)) = env else {
        return Err(find_unavailable());
    };
    ensure_find_state(inner, tab, &webview)?;
    let fresh = state::with_view(inner.id, tab, |entry| {
        let Some(state) = entry.find.as_mut() else {
            return false;
        };
        if state.query != text {
            state.query = text.to_string();
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    let find = state::with_view(inner.id, tab, |entry| {
        entry.find.as_ref().map(|state| state.find.clone())
    })
    .flatten()
    .ok_or_else(find_unavailable)?;
    if fresh {
        let env15 = env
            .cast::<ICoreWebView2Environment15>()
            .map_err(|_| find_unavailable())?;
        let options = unsafe { env15.CreateFindOptions() }.map_err(|_| find_unavailable())?;
        unsafe {
            options
                .SetFindTerm(&HSTRING::from(text))
                .map_err(|_| find_unavailable())?;
            let _ = options.SetIsCaseSensitive(false);
            let _ = options.SetShouldHighlightAllMatches(true);
            let _ = options.SetShouldMatchWord(false);
            let _ = options.SetSuppressDefaultFindDialog(true);
        }
        let inner_c = inner.clone();
        let tab_c = tab.to_string();
        let handler = FindStartCompletedHandler::create(Box::new(move |result| {
            emit_find_counts(&inner_c, &tab_c, result.is_err());
            Ok(())
        }));
        unsafe {
            find.Start(&options, &handler)
                .map_err(|_| find_unavailable())?;
        }
    } else {
        unsafe {
            if forward {
                let _ = find.FindNext();
            } else {
                let _ = find.FindPrevious();
            }
        }
        emit_find_counts(inner, tab, false);
    }
    Ok(())
}

pub(super) fn clear_find_main(inner: &Arc<PlatformInner>, tab: &str) -> Result<(), BrowserError> {
    let find = state::with_view(inner.id, tab, |entry| {
        entry.find.take().map(|state| state.find)
    })
    .flatten();
    match find {
        Some(find) => {
            let _ = unsafe { find.Stop() };
        }
        None => return Err(not_found("tab")),
    }
    inner.emit(DriverEvent::FindResult {
        tab_id: tab.to_string(),
        query: String::new(),
        matches: 0,
        current: 0,
        failed: false,
    });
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
    inner.set_active_tab(tab);
    super::view::apply_window_visibility(inner, label);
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
        let handles = state::with_view(inner.id, &tab, |entry| {
            (entry.controller.clone(), entry.container)
        });
        if let Some((controller, container)) = handles {
            super::view::hide_handles(&controller, container);
        }
    }
}

pub(super) fn set_window_layout_main(inner: &Arc<PlatformInner>, label: &str) {
    super::view::apply_window_visibility(inner, label);
}

fn parent_for_window(inner: &Arc<PlatformInner>, label: &str) -> Option<HWND> {
    for tab in state::window_tabs(inner.id, label) {
        if let Some(parent) = state::with_view(inner.id, &tab, |entry| entry.parent) {
            return Some(parent);
        }
    }
    None
}

pub(super) fn focus_main(
    inner: &Arc<PlatformInner>,
    label: &str,
    tab: Option<&str>,
) -> Result<(), BrowserError> {
    match tab {
        Some(tab) => {
            let found = state::with_view(inner.id, tab, |entry| {
                if entry.window_label != label {
                    return Err(BrowserError::stale_owner("tab-window"));
                }
                inner.set_active_tab(tab);
                let visible = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(entry.container)
                        .as_bool()
                };
                let remote = label == crate::browser::service::REMOTE_HOST_LABEL;
                if remote
                    && (!visible
                        || unsafe {
                            windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow()
                                != entry.parent
                        })
                {
                    return Err(BrowserError::unavailable("remote-window-not-active"));
                }
                if visible {
                    unsafe {
                        let _ = SetFocus(Some(entry.container));
                        let moved = entry
                            .controller
                            .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                        if remote && moved.is_err() {
                            return Err(BrowserError::unavailable("remote-focus"));
                        }
                    }
                }
                Ok(())
            });
            match found {
                Some(result) => result,
                None => Err(not_found("tab")),
            }
        }
        None => {
            if let Some(parent) = parent_for_window(inner, label) {
                focus_shell(parent);
            }
            Ok(())
        }
    }
}

/// Move OS keyboard focus to the trusted shell WebView (the first child window
/// of the Tauri window that is not one of our browser containers).
fn focus_shell(parent: HWND) {
    let mut child = unsafe { GetWindow(parent, GW_CHILD) }.ok();
    while let Some(hwnd) = child {
        if !state::is_our_container(hwnd) {
            let _ = unsafe { SetFocus(Some(hwnd)) };
            return;
        }
        child = unsafe { GetWindow(hwnd, GW_HWNDNEXT) }.ok();
    }
}

pub(super) fn move_views_main(
    inner: &Arc<PlatformInner>,
    target_label: &str,
    target_parent: HWND,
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
            return Err(BrowserError::new(ErrorCode::EngineCrashed, true).detail("crashed"));
        };
        super::popup::invalidate(inner, tab);
        previous.push((tab.clone(), window_label));
    }
    for (tab, old_label) in previous {
        let handles = state::with_view(inner.id, &tab, |entry| {
            (entry.container, entry.controller.clone())
        });
        let Some((container, controller)) = handles else {
            return Err(not_found("tab"));
        };
        // Native reparent/visibility calls happen outside the registry borrow
        // so any synchronous callback cannot re-enter the state RefCell.
        unsafe { SetParent(container, Some(target_parent)) }
            .map_err(|_| BrowserError::unavailable("move"))?;
        let updated = state::with_view(inner.id, &tab, |entry| {
            entry
                .runtime
                .document_guard
                .transfer_download_owner(target_label);
            entry.window_label = target_label.to_string();
            entry.parent = target_parent;
        });
        if updated.is_none() {
            return Err(not_found("tab"));
        }
        super::view::hide_handles(&controller, container);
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
    // Apply the target layout to the hidden moved containers so a later
    // `show_tab` only toggles visibility.
    for tab in tabs {
        let target = state::with_view(inner.id, tab, |entry| {
            let bounds = super::view::physical_bounds(inner, target_label, entry.parent);
            bounds.map(|bounds| (entry.controller.clone(), entry.container, bounds))
        })
        .flatten();
        if let Some((controller, container, bounds)) = target {
            unsafe {
                let _ = controller.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: bounds.2,
                    bottom: bounds.3,
                });
                let _ = SetWindowPos(
                    container,
                    None,
                    bounds.0,
                    bounds.1,
                    bounds.2,
                    bounds.3,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        }
    }
    Ok(())
}

pub(super) fn destroy_view_main(inner: &Arc<PlatformInner>, tab: &str) {
    let Some(entry) = state::remove_view(inner.id, tab) else {
        return;
    };
    // The entry is no longer current: completing deferrals/Stop below cannot
    // re-enter as a live view.
    super::popup::invalidate(inner, tab);
    let label = entry.window_label.clone();
    super::view::close_entry(entry);
    super::downloads::prune_tab(tab);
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
        super::popup::invalidate(inner, &entry.tab_id);
        let tab = entry.tab_id.clone();
        super::view::close_entry(entry);
        super::downloads::prune_tab(&tab);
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

/// Tear down every view and the environment so no further network activity is
/// possible. The driver remains blocked until a successful `set_proxy`.
pub(super) fn block_network_main(inner: &Arc<PlatformInner>) -> Result<(), BrowserError> {
    super::downloads::engine_cancel_all();
    let complete = super::super::windows_retirement::drain_in_order(
        state::drain_views(inner.id),
        |mut entry| {
            entry.runtime.document_guard.invalidate_download();
            super::popup::invalidate(inner, &entry.tab_id);
            let closed = super::retire_handles::stop_and_close(&entry.webview, &entry.controller);
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(entry.container);
            }
            closed
        },
        || state::drop_env(inner.id),
    );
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
    if !complete {
        Err(BrowserError::new(ErrorCode::Unavailable, true).detail("network-block"))
    } else {
        Ok(())
    }
}

pub(super) fn held_views_main(inner: &Arc<PlatformInner>, tabs: &[String]) -> Vec<String> {
    let live: Vec<String> = state::view_tabs(inner.id);
    tabs.iter()
        .filter(|tab| live.iter().any(|live| live == *tab))
        .cloned()
        .collect()
}
