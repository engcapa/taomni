//! Windows native WebView2 browser driver (design §§4, 6, 7; review R01).
//!
//! `PlatformDriver` is `Send + Sync` and contains only plain state. Every COM
//! object lives in `state`'s UI-thread registry. Calls from Core threads are
//! marshalled to the thread that owns the target Tauri window
//! (`GetWindowThreadProcessId` -> `AppHandle::run_on_main_thread`) and awaited
//! with a bounded timeout, so WebView2 always runs on its STA thread.
//!
//! Isolation invariants:
//! - one independent `ICoreWebView2Environment` per profile with its own
//!   `UserDataFolder` under `<app-data>/browser/sites/<profile-id>/data`;
//! - one child `TaomniBrowserHost` HWND + controller per tab under the browser
//!   window, never Wry/Tauri's shell WebView;
//! - no initialization scripts, script message handlers, host objects, custom
//!   protocols or WebMessage bridges are registered on browser views;
//! - navigation, subframes, new windows, permissions, downloads and reserved
//!   addresses are enforced in this driver, and no request is issued before a
//!   route is applied (`route-unset`) or while blocked (`network-blocked`).

mod admission;
mod downloads;
mod environment;
mod handlers;
mod navigation;
mod ops;
mod popup;
mod protocol;
mod popup_probe;
mod state;
mod site_permissions;
mod view;
mod view_guard;

use super::decide::{WindowLayout, clamp_zoom};
use super::proxy::{UpstreamKind, UpstreamProxy};
use super::site::SitePaths;
use crate::browser::driver::{
    DriverEvent, DriverSink, LeaveProbeOutcome, LeaveProtection, ViewSpec,
};
use crate::browser::model::{
    BrowserError, BrowserRect, CapabilityLimitation, Caps, EngineDownloadState,
    EngineDownloadStatus, ErrorCode,
};
use crate::browser::network::ResolvedEgress;
use crate::runtime::paths::ProfilePaths;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

static NEXT_DRIVER_ID: AtomicU64 = AtomicU64::new(1);

const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(15);
const ROUTE_RESTART_DETAIL: &str = "route-restart-required";

fn proxy_failed(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail(detail)
}

fn not_found(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail(detail)
}

#[derive(Default)]
struct RouteRuntime {
    configured: bool,
    /// Chromium proxy argument value (`http://host:port` / `socks5://host:port`)
    /// or `None` for explicit direct mode.
    proxy_url: Option<String>,
    key: String,
}

pub(super) struct RouteSnapshot {
    pub proxy_url: Option<String>,
    pub key: String,
}

#[derive(Default)]
pub(super) struct WindowState {
    pub suppressed: bool,
    pub active_tab: Option<String>,
    pub tabs: Vec<String>,
}

/// Shared, `Send + Sync` driver state. COM objects are never stored here.
pub(super) struct PlatformInner {
    pub id: u64,
    pub paths: ProfilePaths,
    pub engine: String,
    pub available: bool,
    pub unavailable_detail: Option<&'static str>,
    app: Mutex<Option<AppHandle>>,
    sink: RwLock<Option<DriverSink>>,
    route: Mutex<RouteRuntime>,
    blocked: AtomicBool,
    pub layouts: Mutex<HashMap<String, WindowLayout>>,
    pub windows: Mutex<HashMap<String, WindowState>>,
    pub tab_windows: Mutex<HashMap<String, String>>,
    env_key: Mutex<Option<String>>,
    pub view_count: AtomicUsize,
    ui_thread: AtomicU32,
}

impl PlatformInner {
    pub(super) fn emit(&self, event: DriverEvent) {
        let sink = self.sink.read().ok().and_then(|slot| slot.clone());
        if let Some(sink) = sink {
            sink(None, event);
        }
    }

    pub(super) fn emit_view(&self, view_epoch: u64, event: DriverEvent) {
        let sink = self.sink.read().ok().and_then(|slot| slot.clone());
        if let Some(sink) = sink {
            sink(Some(view_epoch), event);
        }
    }

    pub(super) fn app(&self) -> Option<AppHandle> {
        self.app.lock().ok().and_then(|slot| slot.clone())
    }

    pub(super) fn route_configured(&self) -> bool {
        self.route
            .lock()
            .map(|route| route.configured)
            .unwrap_or(false)
    }

    pub(super) fn route_is_proxy(&self) -> bool {
        self.route
            .lock()
            .map(|route| route.proxy_url.is_some())
            .unwrap_or(false)
    }

    pub(super) fn is_blocked(&self) -> bool {
        self.blocked.load(Ordering::SeqCst)
    }

    pub(super) fn route_snapshot(&self) -> Result<RouteSnapshot, BrowserError> {
        let route = self.route.lock().map_err(|_| proxy_failed("route"))?;
        if !route.configured {
            return Err(proxy_failed("route-unset"));
        }
        Ok(RouteSnapshot {
            proxy_url: route.proxy_url.clone(),
            key: route.key.clone(),
        })
    }

    pub(super) fn route_key(&self) -> Result<String, BrowserError> {
        self.route_snapshot().map(|route| route.key)
    }

    pub(super) fn set_env_key(&self, key: String) {
        if let Ok(mut slot) = self.env_key.lock() {
            *slot = Some(key);
        }
    }

    pub(super) fn clear_env_key(&self) {
        if let Ok(mut slot) = self.env_key.lock() {
            *slot = None;
        }
    }

    pub(super) fn set_active_tab(&self, tab_id: &str) {
        let _ = tab_id;
    }
}

#[derive(Clone)]
pub struct PlatformDriver {
    inner: Arc<PlatformInner>,
}

fn build_route(route: &ResolvedEgress) -> Result<(String, Option<String>), BrowserError> {
    let scope = if route.is_direct() { "direct" } else { "proxy" };
    let key = format!("{scope}:{}", route.version);
    if route.is_direct() {
        return Ok((key, None));
    }
    let upstream =
        UpstreamProxy::from_resolved(route)?.ok_or_else(|| proxy_failed("proxy-route"))?;
    if !upstream.username.is_empty() || !upstream.password.is_empty() {
        // WebView2 exposes no supported proxy-auth hook for fixed environment
        // arguments; reject fail-closed instead of losing credentials or
        // bypassing the proxy.
        return Err(proxy_failed("proxy-auth"));
    }
    let scheme = match upstream.kind {
        UpstreamKind::Http => "http",
        UpstreamKind::Socks5 => "socks5",
    };
    Ok((
        key,
        Some(format!("{scheme}://{}:{}", upstream.host, upstream.port)),
    ))
}

fn window_hwnd_raw(app: &AppHandle, label: &str) -> Result<usize, BrowserError> {
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| not_found("window"))?;
    let handle = window
        .hwnd()
        .map_err(|_| BrowserError::unavailable("window"))?;
    Ok(handle.0 as usize)
}

fn window_hwnd(app: &AppHandle, label: &str) -> Result<HWND, BrowserError> {
    window_hwnd_raw(app, label).map(|raw| HWND(raw as *mut core::ffi::c_void))
}

fn dispatch_on_ui<T: Send + 'static>(
    app: &AppHandle,
    ui_tid: u32,
    f: impl FnOnce() -> Result<T, BrowserError> + Send + 'static,
) -> Result<T, BrowserError> {
    if unsafe { GetCurrentThreadId() } == ui_tid {
        return f();
    }
    let (tx, rx) = mpsc::sync_channel::<Result<T, BrowserError>>(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|_| BrowserError::unavailable("main-thread"))?;
    rx.recv_timeout(MAIN_THREAD_TIMEOUT)
        .map_err(|_| BrowserError::unavailable("main-thread-timeout"))?
}

fn ui_thread_of_window(hwnd: HWND) -> u32 {
    unsafe { GetWindowThreadProcessId(hwnd, None) }
}

fn dispatch_window<T: Send + 'static>(
    app: &AppHandle,
    inner: Arc<PlatformInner>,
    label: String,
    f: impl FnOnce() -> Result<T, BrowserError> + Send + 'static,
) -> Result<T, BrowserError> {
    let hwnd = window_hwnd(app, &label)?;
    let tid = ui_thread_of_window(hwnd);
    if tid == 0 {
        return Err(BrowserError::unavailable("window"));
    }
    let _ = inner
        .ui_thread
        .compare_exchange(0, tid, Ordering::SeqCst, Ordering::SeqCst);
    dispatch_on_ui(app, tid, f)
}

fn dispatch_app<T: Send + 'static>(
    app: &AppHandle,
    inner: Arc<PlatformInner>,
    f: impl FnOnce() -> Result<T, BrowserError> + Send + 'static,
) -> Result<T, BrowserError> {
    let mut tid = inner.ui_thread.load(Ordering::SeqCst);
    if tid == 0 {
        if let Some(hwnd) = app
            .webview_windows()
            .values()
            .find_map(|window| window.hwnd().ok())
        {
            tid = ui_thread_of_window(HWND(hwnd.0));
            if tid != 0 {
                let _ =
                    inner
                        .ui_thread
                        .compare_exchange(0, tid, Ordering::SeqCst, Ordering::SeqCst);
            }
        }
    }
    if tid == 0 {
        // No window exists yet; no UI-thread COM objects can exist either.
        return f();
    }
    dispatch_on_ui(app, tid, f)
}

impl PlatformDriver {
    pub(crate) fn download_driver_id(&self) -> u64 {
        self.inner.id
    }

    pub fn new(paths: ProfilePaths) -> Self {
        let (engine, available, unavailable_detail) = environment::engine_info();
        let id = NEXT_DRIVER_ID.fetch_add(1, Ordering::Relaxed);
        Self {
            inner: Arc::new(PlatformInner {
                id,
                paths,
                engine,
                available,
                unavailable_detail,
                app: Mutex::new(None),
                sink: RwLock::new(None),
                route: Mutex::new(RouteRuntime::default()),
                blocked: AtomicBool::new(false),
                layouts: Mutex::new(HashMap::new()),
                windows: Mutex::new(HashMap::new()),
                tab_windows: Mutex::new(HashMap::new()),
                env_key: Mutex::new(None),
                view_count: AtomicUsize::new(0),
                ui_thread: AtomicU32::new(0),
            }),
        }
    }

    pub fn caps(&self) -> Caps {
        let inner = &self.inner;
        if !inner.available {
            let detail = inner.unavailable_detail.unwrap_or("engine-unavailable");
            let mut caps = Caps::limited(inner.engine.clone(), detail);
            caps.limitations.push(CapabilityLimitation {
                capability: "web-view-driver".into(),
                code: "UNAVAILABLE".into(),
                detail_id: detail.into(),
            });
            return caps;
        }
        let find_supported = environment::supports_find(&inner.engine);
        let mut limitations = vec![
            CapabilityLimitation {
                capability: "proxy-auth".into(),
                code: "UNSUPPORTED".into(),
                detail_id: "windows-proxy-auth-unavailable".into(),
            },
            CapabilityLimitation {
                capability: "leave-probe".into(),
                code: "UNSUPPORTED".into(),
                detail_id: "leave-probe-unsupported".into(),
            },
            CapabilityLimitation {
                capability: "popup-script-detection".into(),
                code: "LIMITED".into(),
                detail_id: "script-popup-gesture-indistinguishable".into(),
            },
        ];
        if !find_supported {
            limitations.push(CapabilityLimitation {
                capability: "find".into(),
                code: "UNSUPPORTED".into(),
                detail_id: "find-runtime-unavailable".into(),
            });
        }
        Caps {
            isolated: true,
            routes: vec!["app".into(), "custom".into(), "none".into()],
            persistent_sites: true,
            live_move: true,
            find: find_supported,
            download_kinds: vec!["native-response".into()],
            engine: inner.engine.clone(),
            limitations,
            capabilities: Vec::new(),
        }
    }

    pub fn engine_version(&self) -> String {
        self.inner.engine.clone()
    }

    pub fn attach(&self, app: AppHandle, sink: DriverSink) {
        if let Ok(mut slot) = self.inner.app.lock() {
            *slot = Some(app);
        }
        if let Ok(mut slot) = self.inner.sink.write() {
            *slot = Some(sink);
        }
    }

    fn ensure_available(&self) -> Result<(), BrowserError> {
        if self.inner.available {
            Ok(())
        } else {
            Err(BrowserError::unavailable(
                self.inner
                    .unavailable_detail
                    .unwrap_or("engine-unavailable"),
            ))
        }
    }

    fn ensure_live_route(&self) -> Result<(), BrowserError> {
        if self.inner.is_blocked() {
            return Err(proxy_failed("network-blocked"));
        }
        if !self.inner.route_configured() {
            return Err(proxy_failed("route-unset"));
        }
        Ok(())
    }

    pub fn set_proxy(&self, route: ResolvedEgress) -> Result<(), BrowserError> {
        let (key, proxy_url) = build_route(&route)?;
        {
            let active = self.inner.env_key.lock().ok().and_then(|slot| slot.clone());
            if let Some(active) = active {
                if active != key && self.inner.view_count.load(Ordering::SeqCst) > 0 {
                    // The environment's Chromium proxy flags are fixed at
                    // environment creation. Fail closed; Core blocks the old
                    // route, destroys views and retries `set_proxy`.
                    return Err(proxy_failed(ROUTE_RESTART_DETAIL));
                }
            }
        }
        {
            let mut state = self.inner.route.lock().map_err(|_| proxy_failed("route"))?;
            state.configured = true;
            state.proxy_url = proxy_url;
            state.key = key;
        }
        self.inner.blocked.store(false, Ordering::SeqCst);
        Ok(())
    }

    pub fn block_network(&self) -> Result<(), BrowserError> {
        self.inner.blocked.store(true, Ordering::SeqCst);
        let inner = self.inner.clone();
        if inner.view_count.load(Ordering::SeqCst) == 0 {
            inner.clear_env_key();
            return Ok(());
        }
        let Some(app) = inner.app() else {
            return Err(BrowserError::new(ErrorCode::Unavailable, true).detail("network-block"));
        };
        let run_inner = inner.clone();
        let result = dispatch_app(&app, inner.clone(), move || {
            ops::block_network_main(&run_inner)
        });
        inner.clear_env_key();
        result
    }

    pub fn engine_download_status(
        &self,
        transfer_id: &str,
    ) -> Result<EngineDownloadStatus, BrowserError> {
        let Some(app) = self.inner.app() else {
            return Ok(EngineDownloadStatus {
                state: EngineDownloadState::Unknown,
                received_bytes: 0,
                total_bytes: None,
                failure: None,
            });
        };
        let id = transfer_id.to_string();
        dispatch_app(&app, self.inner.clone(), move || {
            Ok(downloads::engine_status(&id))
        })
    }

    pub fn cancel_engine_download(&self, transfer_id: &str) -> Result<(), BrowserError> {
        let Some(app) = self.inner.app() else {
            return Ok(());
        };
        let id = transfer_id.to_string();
        dispatch_app(&app, self.inner.clone(), move || {
            downloads::engine_cancel(&id);
            Ok(())
        })?;
        Ok(())
    }

    pub fn probe_leave(&self, _tab_ids: &[String]) -> Result<Vec<LeaveProtection>, BrowserError> {
        // WebView2 has no non-destructive way to raise a real `beforeunload`
        // dialog: closing or navigating would destroy page state. Never fake
        // a synthetic-event heuristic; Core asks for explicit confirmation.
        Err(BrowserError::new(ErrorCode::Unavailable, false).detail("leave-probe-unsupported"))
    }

    /// Every loaded page is `Unknown` on this platform; Core promotes them to
    /// explicit impact-confirmation targets instead of assuming they are safe.
    pub fn probe_leave_outcome(
        &self,
        tab_ids: &[String],
    ) -> Result<LeaveProbeOutcome, BrowserError> {
        Ok(LeaveProbeOutcome::Unknown {
            tab_ids: tab_ids.to_vec(),
        })
    }

    pub fn held_views(&self, tab_ids: &[String]) -> Result<Vec<String>, BrowserError> {
        let unsupported =
            || BrowserError::new(ErrorCode::Unavailable, false).detail("held-views-unsupported");
        if !self.inner.available {
            return Err(unsupported());
        }
        if self.inner.view_count.load(Ordering::SeqCst) == 0 {
            return Ok(Vec::new());
        }
        let app = self.inner.app().ok_or_else(unsupported)?;
        let inner = self.inner.clone();
        let ids = tab_ids.to_vec();
        dispatch_app(&app, inner.clone(), move || {
            Ok(ops::held_views_main(&inner, &ids))
        })
    }

    pub fn ensure_view(&self, app: &AppHandle, spec: ViewSpec) -> Result<(), BrowserError> {
        self.ensure_available()?;
        self.ensure_live_route()?;
        let inner = self.inner.clone();
        if let Ok(mut slot) = inner.app.lock() {
            if slot.is_none() {
                *slot = Some(app.clone());
            }
        }
        let label = spec.window_label.clone();
        let parent_raw = window_hwnd_raw(app, &label)?;
        dispatch_window(app, inner.clone(), label, move || {
            let parent = HWND(parent_raw as *mut core::ffi::c_void);
            view::ensure_view_main(&inner, parent, spec)
        })
    }

    pub fn navigate(&self, tab_id: &str, url: &str, view_epoch: u64) -> Result<(), BrowserError> {
        self.ensure_available()?;
        self.ensure_live_route()?;
        let target = super::decide::validate_target_url(url)?;
        let app = self
            .inner
            .app()
            .ok_or_else(|| BrowserError::unavailable("not-attached"))?;
        let inner = self.inner.clone();
        let label = inner
            .tab_windows
            .lock()
            .ok()
            .and_then(|map| map.get(tab_id).cloned())
            .ok_or_else(|| not_found("tab"))?;
        let tab = tab_id.to_string();
        dispatch_window(&app, inner.clone(), label, move || {
            view::navigate_main(&inner, &tab, &target, view_epoch)
        })
    }

    fn navigation_action(&self, tab_id: &str, action: &'static str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        self.ensure_live_route()?;
        let app = self
            .inner
            .app()
            .ok_or_else(|| BrowserError::unavailable("not-attached"))?;
        let inner = self.inner.clone();
        let label = inner
            .tab_windows
            .lock()
            .ok()
            .and_then(|map| map.get(tab_id).cloned())
            .ok_or_else(|| not_found("tab"))?;
        let tab = tab_id.to_string();
        dispatch_window(&app, inner.clone(), label, move || {
            view::navigation_action_main(&inner, &tab, action)
        })
    }

    pub fn back(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.navigation_action(tab_id, "back")
    }

    pub fn forward(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.navigation_action(tab_id, "forward")
    }

    pub fn reload(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.navigation_action(tab_id, "reload")
    }

    fn tab_label(&self, tab_id: &str) -> Result<String, BrowserError> {
        self.inner
            .tab_windows
            .lock()
            .ok()
            .and_then(|map| map.get(tab_id).cloned())
            .ok_or_else(|| not_found("tab"))
    }

    fn attached_app(&self) -> Result<AppHandle, BrowserError> {
        self.inner
            .app()
            .ok_or_else(|| BrowserError::unavailable("not-attached"))
    }

    pub fn stop(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let label = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_window(&app, inner.clone(), label, move || {
            view::stop_main(&inner, &tab)
        })
    }

    pub fn set_zoom(&self, tab_id: &str, zoom: f64) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let zoom = clamp_zoom(zoom)?;
        let app = self.attached_app()?;
        let label = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_window(&app, inner.clone(), label, move || {
            view::set_zoom_main(&inner, &tab, zoom)
        })
    }

    pub fn find(&self, tab_id: &str, text: &str, forward: bool) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let label = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        let text = text.to_string();
        dispatch_window(&app, inner.clone(), label, move || {
            if text.is_empty() {
                ops::clear_find_main(&inner, &tab)
            } else {
                ops::find_main(&inner, &tab, &text, forward)
            }
        })
    }

    pub fn clear_find(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let label = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_window(&app, inner.clone(), label, move || {
            ops::clear_find_main(&inner, &tab)
        })
    }

    pub fn focus(&self, window_label: &str, tab_id: Option<&str>) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let tab = tab_id.map(str::to_string);
        if tab.is_none() {
            if let Some(window) = app.get_webview_window(window_label) {
                let _ = window.set_focus();
            }
        }
        dispatch_window(&app, inner.clone(), label.clone(), move || {
            ops::focus_main(&inner, &label, tab.as_deref())
        })
    }

    pub fn set_window_layout(
        &self,
        window_label: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError> {
        if let Ok(mut layouts) = self.inner.layouts.lock() {
            layouts.insert(window_label.to_string(), WindowLayout { rect, visible });
        }
        let Some(app) = self.inner.app() else {
            return Ok(());
        };
        if window_hwnd(&app, window_label).is_err() {
            // Window not created yet (or already gone): layout is stored and
            // applied on the next view/show.
            return Ok(());
        }
        let inner = self.inner.clone();
        let label = window_label.to_string();
        dispatch_window(&app, inner.clone(), label.clone(), move || {
            ops::set_window_layout_main(&inner, &label);
            Ok(())
        })
    }

    pub fn show_tab(&self, window_label: &str, tab_id: &str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let tab = tab_id.to_string();
        dispatch_window(&app, inner.clone(), label.clone(), move || {
            ops::show_tab_main(&inner, &label, &tab)
        })
    }

    pub fn hide_window_views(&self, window_label: &str) -> Result<(), BrowserError> {
        let Some(app) = self.inner.app() else {
            return Ok(());
        };
        if window_hwnd(&app, window_label).is_err() {
            return Ok(());
        }
        let inner = self.inner.clone();
        let label = window_label.to_string();
        dispatch_window(&app, inner.clone(), label.clone(), move || {
            ops::hide_window_views_main(&inner, &label);
            Ok(())
        })
    }

    pub fn move_views(
        &self,
        tab_ids: &[String],
        target_window: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let target_parent_raw = window_hwnd_raw(&app, target_window)?;
        if let Ok(mut layouts) = self.inner.layouts.lock() {
            layouts.insert(target_window.to_string(), WindowLayout { rect, visible });
        }
        if let Ok(mut windows) = self.inner.windows.lock() {
            windows.entry(target_window.to_string()).or_default();
        }
        let inner = self.inner.clone();
        let target = target_window.to_string();
        let tabs = tab_ids.to_vec();
        dispatch_window(&app, inner.clone(), target.clone(), move || {
            let parent = HWND(target_parent_raw as *mut core::ffi::c_void);
            ops::move_views_main(&inner, &target, parent, &tabs)
        })
    }

    pub fn destroy_view(&self, tab_id: &str) {
        let Some(app) = self.inner.app() else {
            return;
        };
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        let label = inner
            .tab_windows
            .lock()
            .ok()
            .and_then(|map| map.get(tab_id).cloned());
        let result = match label {
            Some(label) if window_hwnd(&app, &label).is_ok() => {
                dispatch_window(&app, inner.clone(), label, move || {
                    ops::destroy_view_main(&inner, &tab);
                    Ok(())
                })
            }
            _ => dispatch_app(&app, inner.clone(), move || {
                ops::destroy_view_main(&inner, &tab);
                Ok(())
            }),
        };
        let _ = result;
    }

    pub fn destroy_window(&self, window_label: &str) {
        let Some(app) = self.inner.app() else {
            return;
        };
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let result = if window_hwnd(&app, window_label).is_ok() {
            dispatch_window(&app, inner.clone(), label.clone(), move || {
                ops::destroy_window_main(&inner, &label);
                Ok(())
            })
        } else {
            let label = window_label.to_string();
            dispatch_app(&app, inner.clone(), move || {
                ops::destroy_window_main(&inner, &label);
                Ok(())
            })
        };
        let _ = result;
    }

    pub fn clear_site_data(&self) -> Result<(), BrowserError> {
        let Some(app) = self.inner.app() else {
            // No view ever existed: remove a stale isolated directory.
            return SitePaths::for_profile(&self.inner.paths).remove();
        };
        let inner = self.inner.clone();
        let run_inner = inner.clone();
        let result = dispatch_app(&app, inner.clone(), move || {
            environment::clear_browsing_data(&run_inner)
        });
        if result.is_ok() {
            inner.clear_env_key();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    include!("tests.rs");
}
