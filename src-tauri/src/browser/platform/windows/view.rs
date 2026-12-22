//! WebView2 child-window creation, bounds/visibility and teardown.
//!
//! Each tab owns a hidden popup-less child HWND (`TaomniBrowserHost`) parented
//! to the Tauri browser window, with an independent `ICoreWebView2Controller`
//! filling it. Views are created hidden and shown only by `show_tab`; all
//! geometry is derived from Core's layout record in shell CSS pixels scaled by
//! the owning window's DPI.

use super::super::decide::{self, effective_layout};
use super::state::{self, ViewEntry, ViewRuntime};
use super::{PlatformInner, proxy_failed};
use crate::browser::driver::ViewSpec;
use crate::browser::model::BrowserError;
use std::sync::Once;
use std::sync::mpsc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{CreateCoreWebView2ControllerCompletedHandler, take_pwstr};
use windows::Win32::Foundation::{
    E_POINTER, E_UNEXPECTED, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GW_CHILD, GetWindow,
    HCURSOR, HICON, HWND_TOP, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_SETFOCUS, WNDCLASSEXW,
    WS_CHILD, WS_CLIPCHILDREN,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

static REGISTER_CLASS: Once = Once::new();

const HOST_CLASS: PCWSTR = w!("TaomniBrowserHost");

unsafe extern "system" fn host_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_SETFOCUS {
        unsafe {
            if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
                let _ = SetFocus(Some(child));
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn register_host_class() {
    REGISTER_CLASS.call_once(|| unsafe {
        let Ok(module) = GetModuleHandleW(PCWSTR::null()) else {
            return;
        };
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(host_window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: HINSTANCE(module.0),
            hIcon: HICON::default(),
            hCursor: HCURSOR::default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: HOST_CLASS,
            hIconSm: HICON::default(),
        };
        let _ = RegisterClassExW(&class);
    });
}

fn create_container(parent: HWND) -> Result<HWND, BrowserError> {
    register_host_class();
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .map(|module| HINSTANCE(module.0))
        .ok();
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            HOST_CLASS,
            PCWSTR::null(),
            WS_CHILD | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            Some(parent),
            None,
            module,
            None,
        )
        .map_err(|_| BrowserError::unavailable("view"))
    }
}

fn create_controller(
    env: &ICoreWebView2Environment,
    container: HWND,
    private: bool,
) -> Result<ICoreWebView2Controller, BrowserError> {
    // WebView2 requires COM apartment initialization on the UI thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let (tx, rx) = mpsc::channel();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            let result = (|| {
                error_code?;
                controller.ok_or_else(|| windows::core::Error::from(E_POINTER))
            })();
            tx.send(result)
                .map_err(|_| windows::core::Error::from(E_UNEXPECTED))
        },
    ));
    unsafe {
        if private {
            use windows::core::Interface;
            let env10: ICoreWebView2Environment10 = env
                .cast()
                .map_err(|_| BrowserError::unavailable("private-store"))?;
            let opts = env10
                .CreateCoreWebView2ControllerOptions()
                .map_err(|_| BrowserError::unavailable("private-store"))?;
            opts.SetProfileName(windows::core::w!("TaomniPrivate"))
                .and_then(|_| opts.SetIsInPrivateModeEnabled(true))
                .map_err(|_| BrowserError::unavailable("private-store"))?;
            env10
                .CreateCoreWebView2ControllerWithOptions(container, &opts, &handler)
                .map_err(|_| BrowserError::unavailable("private-store"))?;
        } else {
            env.CreateCoreWebView2Controller(container, &handler)
                .map_err(|_| BrowserError::unavailable("view"))?;
        }
    }
    match webview2_com::wait_with_pump(rx) {
        Ok(Ok(controller)) => Ok(controller),
        _ => Err(BrowserError::unavailable("view")),
    }
}

fn configure_settings(webview: &ICoreWebView2) -> Result<(), BrowserError> {
    use windows::core::BOOL;
    // The app shell retains its own messaging surface. Remote views have no
    // host objects or message channel, even when the runtime default enables
    // them. Read both settings back before the very first remote navigation.
    let unavailable = || BrowserError::unavailable("remote-host-boundary");
    let settings = unsafe { webview.Settings() }.map_err(|_| unavailable())?;
    let mut messages = BOOL::default();
    let mut objects = BOOL::default();
    unsafe {
        settings
            .SetIsWebMessageEnabled(false)
            .and_then(|_| settings.SetAreHostObjectsAllowed(false))
            .and_then(|_| settings.IsWebMessageEnabled(&mut messages))
            .and_then(|_| settings.AreHostObjectsAllowed(&mut objects))
    }
    .map_err(|_| unavailable())?;
    if messages.as_bool() || objects.as_bool() {
        return Err(unavailable());
    }
    unsafe {
        let _ = settings.SetIsStatusBarEnabled(true);
        let _ = settings.SetAreDevToolsEnabled(false);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(true);
    }
    if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
        unsafe {
            // Browser-level accelerators belong to Core's keyboard adapter;
            // edit keys (copy/paste/cut) remain active.
            let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
        }
    }
    if let Ok(settings4) = settings.cast::<ICoreWebView2Settings4>() {
        unsafe {
            let _ = settings4.SetIsGeneralAutofillEnabled(false);
            let _ = settings4.SetIsPasswordAutosaveEnabled(false);
        }
    }
    if let Ok(settings5) = settings.cast::<ICoreWebView2Settings5>() {
        unsafe {
            let _ = settings5.SetIsPinchZoomEnabled(false);
        }
    }
    // Keep the available built-in reputation service requested. Windows
    // policy may still control effective availability; report it as a setting.
    if let Ok(v) = settings.cast::<ICoreWebView2Settings8>() {
        let _ = unsafe { v.SetIsReputationCheckingRequired(true) };
    }
    if let Ok(settings6) = settings.cast::<ICoreWebView2Settings6>() {
        unsafe {
            let _ = settings6.SetIsSwipeNavigationEnabled(false);
        }
    }
    Ok(())
}

/// Compute physical bounds for a view from the stored layout. `None` hides
/// the view (window unmapped/minimized/suppressed, layout invisible or empty).
pub(super) fn physical_bounds(
    inner: &PlatformInner,
    label: &str,
    parent: HWND,
) -> Option<(i32, i32, i32, i32)> {
    let layout = state::layout_for(&inner.layouts, label);
    let mapped =
        unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(parent).as_bool() };
    let iconified = unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(parent).as_bool() };
    let suppressed = inner
        .windows
        .lock()
        .ok()
        .and_then(|windows| windows.get(label).map(|state| state.suppressed))
        .unwrap_or(false);
    if suppressed {
        return None;
    }
    let (x, y, width, height) = effective_layout(layout.as_ref(), mapped, iconified)?;
    let dpi = unsafe { GetDpiForWindow(parent) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 };
    let scale_value = |value: i32| -> i32 {
        let scaled = ((value as f64) * scale).round();
        if scaled.is_finite() {
            scaled.clamp(0.0, 100_000.0) as i32
        } else {
            0
        }
    };
    Some((
        scale_value(x),
        scale_value(y),
        scale_value(width).max(1),
        scale_value(height).max(1),
    ))
}

pub(super) fn position_handles(
    controller: &ICoreWebView2Controller,
    container: HWND,
    bounds: (i32, i32, i32, i32),
) {
    let (x, y, width, height) = bounds;
    unsafe {
        let _ = controller.SetBounds(RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        });
        let _ = SetWindowPos(
            container,
            Some(HWND_TOP),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

pub(super) fn reveal_container(container: HWND) {
    unsafe {
        let _ = ShowWindow(container, SW_SHOWNOACTIVATE);
    }
}

pub(super) fn reveal_controller(controller: &ICoreWebView2Controller) {
    unsafe {
        let _ = controller.SetIsVisible(true);
    }
}

pub(super) fn hide_handles(controller: &ICoreWebView2Controller, container: HWND) {
    unsafe {
        let _ = controller.SetIsVisible(false);
        let _ = ShowWindow(container, SW_HIDE);
    }
}

/// Apply the active tab, suppression and layout for one window to all its
/// views. Views in other windows are untouched.
pub(super) fn apply_window_visibility(inner: &PlatformInner, label: &str) {
    let (suppressed, active) = match inner.windows.lock() {
        Ok(windows) => match windows.get(label) {
            Some(state) => (state.suppressed, state.active_tab.clone()),
            None => return,
        },
        Err(_) => return,
    };
    let tabs = state::window_tabs(inner.id, label);
    for tab in tabs {
        let Some((controller, container, bounds, quarantined)) =
            state::with_view(inner.id, &tab, |entry| {
                let bounds = if suppressed {
                    None
                } else {
                    physical_bounds(inner, label, entry.parent)
                };
                Some((
                    entry.controller.clone(),
                    entry.container,
                    bounds,
                    entry.runtime.document_guard.quarantined(),
                ))
            })
            .flatten()
        else {
            continue;
        };
        let show = active.as_deref() == Some(tab.as_str()) && !quarantined;
        let still_live = || {
            state::with_view(inner.id, &tab, |entry| {
                (
                    entry.container == container,
                    !entry.runtime.crashed && !entry.runtime.document_guard.quarantined(),
                )
            })
            .is_some_and(|(same, live)| super::super::navigation::allow_reveal(same, live))
        };
        match (show, bounds) {
            (true, Some(bounds)) => {
                position_handles(&controller, container, bounds);
                if !still_live() {
                    hide_handles(&controller, container);
                    continue;
                }
                reveal_container(container);
                if !still_live() {
                    hide_handles(&controller, container);
                    continue;
                }
                // No visibility native call follows SetIsVisible(true), so a
                // synchronous rejection can hide without being shown again.
                reveal_controller(&controller);
            }
            _ => hide_handles(&controller, container),
        }
    }
}

/// Destroy a view's COM objects and child window. Idempotent-safe.
pub(super) fn close_entry(mut entry: ViewEntry) {
    entry.runtime.document_guard.invalidate_download();
    unsafe {
        let _ = entry.webview.Stop();
        let _ = entry.controller.Close();
        let _ = DestroyWindow(entry.container);
    }
    drop(entry);
}

/// Main-thread body of `ensure_view`.
pub(super) fn ensure_view_main(
    inner: &std::sync::Arc<PlatformInner>,
    parent: HWND,
    spec: ViewSpec,
) -> Result<(), BrowserError> {
    if let Err(error) = super::handlers::require_route(inner) {
        return Err(error);
    }
    let label = spec.window_label.clone();
    let tab = spec.tab_id.clone();
    let zoom = decide::clamp_zoom(spec.zoom)?;
    let url = spec.url.clone();

    if let Some(existing) = state::with_view(inner.id, &tab, |entry| {
        let crashed = entry.runtime.crashed;
        let quarantined = entry.runtime.document_guard.quarantined();
        (
            crashed,
            quarantined,
            entry.window_label.clone(),
            entry.runtime.view_epoch,
        )
    }) {
        if spec.view_epoch < existing.3 {
            return Err(BrowserError::stale_owner("view-epoch"));
        }
        if !existing.0 && !existing.1 {
            if existing.2 != label {
                return Err(BrowserError::stale_owner("tab-window"));
            }
            let target = state::with_view(inner.id, &tab, |entry| {
                entry.runtime.zoom = zoom;
                let epoch_changed = entry.runtime.view_epoch != spec.view_epoch;
                if epoch_changed {
                    entry.runtime.supersede_view_epoch(spec.view_epoch);
                    entry.runtime.pending_nav = None;
                    entry.runtime.failed_load = false;
                    entry.runtime.blocked_nav = false;
                }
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
                        method: Some("GET".to_string()),
                        user_gesture: false,
                        is_redirect: false,
                    });
                    entry.runtime.failed_load = false;
                    entry.runtime.blocked_nav = false;
                    true
                } else {
                    false
                };
                (
                    entry.controller.clone(),
                    navigate.then(|| entry.webview.clone()),
                )
            });
            let Some((controller, target)) = target else {
                return Err(super::not_found("tab"));
            };
            unsafe {
                let _ = controller.SetZoomFactor(zoom);
            }
            if let Some(webview) = target {
                unsafe {
                    webview
                        .Navigate(&HSTRING::from(url.as_str()))
                        .map_err(|_| BrowserError::unavailable("navigate"))?;
                }
            }
            return Ok(());
        }
        // Crashed or quarantined view: never reuse it in place; remove it
        // before any synchronous native teardown callback can observe it.
        if let Some(entry) = state::remove_view(inner.id, &tab) {
            super::popup::invalidate(inner, &tab);
            close_entry(entry);
            inner
                .view_count
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    // Ensure the environment matches the current route and no stale views of
    // this driver survive an environment swap.
    let snapshot = inner.route_snapshot()?;
    let route_key = snapshot.key;
    let installation = snapshot.installation;
    let env = match state::env_get(inner.id) {
        Some((env, key)) if key == installation => env,
        Some(_) => {
            if !state::view_tabs(inner.id).is_empty() {
                return Err(proxy_failed("route-restart-required"));
            }
            state::drop_env(inner.id);
            let env = super::environment::create_environment(inner, &installation)?;
            state::env_set(inner.id, env.clone(), installation.clone());
            env
        }
        None => {
            let env = super::environment::create_environment(inner, &installation)?;
            state::env_set(inner.id, env.clone(), installation.clone());
            env
        }
    };
    inner.set_env_key(route_key.clone());

    let container = create_container(parent)?;
    let controller = match create_controller(&env, container, inner.paths.private_browser()) {
        Ok(controller) => controller,
        Err(error) => {
            unsafe {
                let _ = DestroyWindow(container);
            }
            return Err(error);
        }
    };
    let webview = match unsafe { controller.CoreWebView2() } {
        Ok(webview) => webview,
        Err(_) => {
            unsafe {
                let _ = controller.Close();
                let _ = DestroyWindow(container);
            }
            return Err(BrowserError::unavailable("view"));
        }
    };
    if let Err(error) = configure_settings(&webview)
        .and_then(|_| super::handlers::attach_handlers(&env, &webview, inner, &tab))
    {
        unsafe {
            let _ = controller.Close();
            let _ = DestroyWindow(container);
        }
        return Err(error);
    }
    let bounds = physical_bounds(inner, &label, parent).unwrap_or((0, 0, 1, 1));
    unsafe {
        let _ = controller.SetBounds(RECT {
            left: 0,
            top: 0,
            right: bounds.2,
            bottom: bounds.3,
        });
        let _ = controller.SetZoomFactor(zoom);
        let _ = controller.SetIsVisible(false);
        let _ = ShowWindow(container, SW_HIDE);
    }
    let mut runtime = ViewRuntime::new(zoom, spec.view_epoch);
    runtime
        .document_guard
        .bind_download(inner.id, runtime.view_id, &tab, &label, route_key);
    let entry = ViewEntry {
        tab_id: tab.clone(),
        window_label: label.clone(),
        parent,
        container,
        controller,
        webview: webview.clone(),
        runtime,
        find: None,
    };
    state::insert_view(inner.id, entry);
    inner
        .view_count
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    inner.set_active_tab(&tab);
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
                method: Some("GET".to_string()),
                user_gesture: false,
                is_redirect: false,
            });
        });
        unsafe {
            webview
                .Navigate(&HSTRING::from(url.as_str()))
                .map_err(|_| BrowserError::unavailable("navigate"))?;
        }
    }
    Ok(())
}

/// Read the current URI of the view (for leave probes / tests) without
/// touching the page.
#[allow(dead_code)]
pub(super) fn current_uri(webview: &ICoreWebView2) -> String {
    let mut ptr = PWSTR::null();
    if unsafe { webview.Source(&mut ptr) }.is_ok() {
        take_pwstr(ptr)
    } else {
        String::new()
    }
}

pub(super) fn navigate_main(
    inner: &std::sync::Arc<PlatformInner>,
    tab: &str,
    url: &str,
    view_epoch: u64,
) -> Result<(), BrowserError> {
    enum Target {
        View(ICoreWebView2),
        Rebuild {
            parent: HWND,
            label: String,
            zoom: f64,
        },
    }
    let target = state::with_view(inner.id, tab, |entry| -> Result<Target, BrowserError> {
        if view_epoch < entry.runtime.view_epoch {
            return Err(BrowserError::stale_owner("view-epoch"));
        }
        if entry.runtime.crashed {
            return Err(
                BrowserError::new(crate::browser::model::ErrorCode::EngineCrashed, true)
                    .detail("crashed"),
            );
        }
        if entry.runtime.document_guard.quarantined() {
            return Ok(Target::Rebuild {
                parent: entry.parent,
                label: entry.window_label.clone(),
                zoom: entry.runtime.zoom,
            });
        }
        if entry.runtime.view_epoch != view_epoch {
            entry.runtime.supersede_view_epoch(view_epoch);
        }
        // Superseding request retires the old admitted navigation before the
        // native Navigate call; the state borrow drops before that call.
        entry.runtime.navigation.retire_active();
        entry.runtime.document_guard.prepare_web();
        entry.runtime.document_guard.development_origin.issue(&url);
        entry.runtime.pending_nav = Some(state::PendingNav {
            uri: url.to_string(),
            method: Some("GET".to_string()),
            user_gesture: false,
            is_redirect: false,
        });
        entry.runtime.failed_load = false;
        entry.runtime.blocked_nav = false;
        Ok(Target::View(entry.webview.clone()))
    });
    let target = target.ok_or_else(|| super::not_found("tab"))??;
    match target {
        Target::View(webview) => unsafe {
            webview
                .Navigate(&HSTRING::from(url))
                .map_err(|_| BrowserError::unavailable("navigate"))
        },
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
    inner: &std::sync::Arc<PlatformInner>,
    tab: &str,
    action: &'static str,
) -> Result<(), BrowserError> {
    let webview = state::with_view(inner.id, tab, |entry| {
        if entry.runtime.crashed {
            return Err(
                BrowserError::new(crate::browser::model::ErrorCode::EngineCrashed, true)
                    .detail("crashed"),
            );
        }
        if entry.runtime.document_guard.quarantined() {
            return Err(
                BrowserError::new(crate::browser::model::ErrorCode::Unavailable, true)
                    .detail("view-quarantined"),
            );
        }
        entry.runtime.document_guard.prepare_web();
        Ok(entry.webview.clone())
    });
    let webview = webview.ok_or_else(|| super::not_found("tab"))??;
    if action == "back" || action == "forward" {
        let mut available = windows::core::BOOL::default();
        let ok = unsafe {
            if action == "back" {
                webview.CanGoBack(&mut available)
            } else {
                webview.CanGoForward(&mut available)
            }
        };
        if !ok.is_ok() || !available.as_bool() {
            return Ok(());
        }
    }
    let previous = state::with_view(inner.id, tab, |entry| {
        if entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
            || entry.webview.as_raw() != webview.as_raw()
        {
            return None;
        }
        let epoch = entry.runtime.view_epoch;
        entry
            .runtime
            .navigation
            .begin_action(epoch)
            .map(|previous| (epoch, previous))
    })
    .flatten();
    let result = unsafe {
        match action {
            "back" => webview.GoBack(),
            "forward" => webview.GoForward(),
            "reload" => webview.Reload(),
            _ => Ok(()),
        }
    };
    if result.is_err() {
        if let Some((epoch, previous)) = previous {
            state::with_view(inner.id, tab, |entry| {
                if entry.webview.as_raw() == webview.as_raw() {
                    entry.runtime.navigation.restore_action(epoch, previous);
                }
            });
        }
        return Err(BrowserError::unavailable("navigation"));
    }
    Ok(())
}

pub(super) fn stop_main(
    inner: &std::sync::Arc<PlatformInner>,
    tab: &str,
) -> Result<(), BrowserError> {
    if state::with_view(inner.id, tab, |entry| entry.runtime.crashed).unwrap_or(false) {
        return Ok(());
    }
    let webview = state::with_view(inner.id, tab, |entry| entry.webview.clone());
    let webview = webview.ok_or_else(|| super::not_found("tab"))?;
    unsafe {
        let _ = webview.Stop();
    }
    Ok(())
}

pub(super) fn set_zoom_main(
    inner: &std::sync::Arc<PlatformInner>,
    tab: &str,
    zoom: f64,
) -> Result<(), BrowserError> {
    state::with_view(inner.id, tab, |entry| {
        unsafe {
            entry
                .controller
                .SetZoomFactor(zoom)
                .map_err(|_| BrowserError::unavailable("zoom"))?;
        }
        entry.runtime.zoom = zoom;
        Ok(())
    })
    .unwrap_or_else(|| Err(super::not_found("tab")))
}
