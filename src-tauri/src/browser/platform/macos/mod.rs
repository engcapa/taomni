//! macOS native WKWebView browser driver (design §§4, 6, 7; review R01).
//!
//! `PlatformDriver` is `Send + Sync` and holds only plain state. Every WebKit
//! and AppKit object lives in `state`'s main-thread registry; calls from Core
//! threads are marshalled through `AppHandle::run_on_main_thread` and awaited
//! with a bounded timeout.
//!
//! Isolation invariants:
//! - each profile uses a dedicated `WKWebsiteDataStore` (persistent identifier
//!   store on macOS 14+, dedicated non-persistent store on older systems),
//!   never `defaultDataStore`;
//! - each tab is an independent `WKWebView` with its own configuration and
//!   delegate, added as a subview of the browser window's content view — never
//!   Wry/Tauri's shell WebView and never with user scripts, message handlers,
//!   custom scheme handlers or a host bridge;
//! - navigation, new windows, permissions, downloads and reserved addresses
//!   are enforced here; routes are accepted only when they can be enforced
//!   (macOS 14+ per-store proxy configuration), otherwise the adapter fails
//!   closed and reports an explicit limitation.

mod certificate;
mod delegates;
mod downloads;
mod environment;
mod find;
mod history;
mod navigation;
mod network_framework;
mod route_proof;
mod security;
mod state;
mod view;

use super::decide::{WindowLayout, clamp_zoom};
use super::native_proxy::Lease;
use super::proxy::ProxyToken;
use crate::browser::driver::{
    DriverEvent, DriverSink, LeaveProbeOutcome, LeaveProtection, ViewSpec,
};
use crate::browser::model::{
    BrowserError, BrowserRect, CapabilityLimitation, Caps, EngineDownloadState,
    EngineDownloadStatus, ErrorCode,
};
use crate::browser::network::ResolvedEgress;
use crate::runtime::paths::ProfilePaths;
use objc2_foundation::MainThreadMarker;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;
use taomni_browser_routing::proxy_endpoint::Endpoint;
use tauri::{AppHandle, Manager};

static NEXT_DRIVER_ID: AtomicU64 = AtomicU64::new(1);

const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(15);

fn proxy_failed(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail(detail)
}

fn not_found(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail(detail)
}

#[derive(Default)]
struct RouteRuntime {
    lease: Option<Lease>,
}

pub(super) struct RouteSnapshot {
    pub proxy: Option<Endpoint>,
    pub installation: String,
    pub key: String,
    token: Option<ProxyToken>,
}
impl RouteSnapshot {
    fn for_lease(lease: &Lease) -> Self {
        Self {
            proxy: lease.endpoint.clone(),
            installation: lease.installation_key(),
            key: lease.key.clone(),
            token: lease.local().map(|(_, t)| t.clone()),
        }
    }
}

#[derive(Default)]
pub(super) struct WindowState {
    pub suppressed: bool,
    pub active_tab: Option<String>,
    pub tabs: Vec<String>,
}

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
    store_key: Mutex<Option<String>>,
    pub view_count: AtomicUsize,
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
            .map(|route| route.lease.is_some() && !self.is_blocked())
            .unwrap_or(false)
    }

    pub(super) fn route_is_proxy(&self) -> bool {
        self.route
            .lock()
            .map(|route| route.lease.as_ref().is_some_and(|l| l.endpoint.is_some()))
            .unwrap_or(false)
    }

    pub(super) fn is_blocked(&self) -> bool {
        self.blocked.load(Ordering::SeqCst)
    }

    pub(super) fn route_snapshot(&self) -> Result<RouteSnapshot, BrowserError> {
        let route = self.route.lock().map_err(|_| proxy_failed("route"))?;
        route
            .lease
            .as_ref()
            .map(RouteSnapshot::for_lease)
            .ok_or_else(|| proxy_failed("route-unset"))
    }

    pub(super) fn owns_route_installation(&self, key: &str) -> bool {
        !self.is_blocked()
            && self.route.lock().is_ok_and(|r| {
                r.lease
                    .as_ref()
                    .is_some_and(|lease| lease.installation_key() == key)
            })
    }

    pub(super) fn route_key(&self) -> Result<String, BrowserError> {
        self.route_snapshot().map(|route| route.key)
    }

    pub(super) fn set_store_key(&self, key: String) {
        if let Ok(mut slot) = self.store_key.lock() {
            *slot = Some(key);
        }
    }

    pub(super) fn clear_store_key(&self) {
        if let Ok(mut slot) = self.store_key.lock() {
            *slot = None;
        }
    }
}

#[derive(Clone)]
pub struct PlatformDriver {
    inner: Arc<PlatformInner>,
}

fn window_ns_view_raw(app: &AppHandle, label: &str) -> Result<usize, BrowserError> {
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| not_found("window"))?;
    let raw = window
        .ns_view()
        .map_err(|_| BrowserError::unavailable("window"))?;
    if raw.is_null() {
        return Err(BrowserError::unavailable("window"));
    }
    Ok(raw as usize)
}

fn dispatch_main<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> Result<T, BrowserError> + Send + 'static,
) -> Result<T, BrowserError> {
    if MainThreadMarker::new().is_some() {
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
                store_key: Mutex::new(None),
                view_count: AtomicUsize::new(0),
            }),
        }
    }

    pub fn caps(&self) -> Caps {
        let inner = &self.inner;
        let routes_ok = environment::routes_available();
        let stores_ok = environment::persistent_stores_available();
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
        let mut limitations = vec![
            CapabilityLimitation {
                capability: "leave-probe".into(),
                code: "UNSUPPORTED".into(),
                detail_id: "leave-probe-unsupported".into(),
            },
            CapabilityLimitation {
                capability: "find-count".into(),
                code: "LIMITED".into(),
                detail_id: "wkwebview-find-count-unavailable".into(),
            },
            CapabilityLimitation {
                capability: "popup-opener".into(),
                code: "UNSUPPORTED".into(),
                detail_id: "new-window-opener-blocked".into(),
            },
            CapabilityLimitation {
                capability: "subresource-reserved-guard".into(),
                code: "LIMITED".into(),
                detail_id: "navigation-level-guard-only".into(),
            },
            CapabilityLimitation {
                capability: "direct-system-proxy".into(),
                code: "LIMITED".into(),
                detail_id: "system-proxy-blocks-direct".into(),
            },
        ];
        if !routes_ok {
            limitations.push(CapabilityLimitation {
                capability: "proxy-routes".into(),
                code: "UNAVAILABLE".into(),
                detail_id: "macos-proxy-api-unavailable".into(),
            });
        }
        if !stores_ok {
            limitations.push(CapabilityLimitation {
                capability: "persistent-sites".into(),
                code: "UNAVAILABLE".into(),
                detail_id: "macos14-store-required".into(),
            });
        }
        Caps {
            isolated: true,
            routes: if routes_ok {
                vec!["app".into(), "custom".into(), "none".into()]
            } else {
                Vec::new()
            },
            persistent_sites: stores_ok,
            live_move: true,
            find: true,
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
        let route = self.inner.route_snapshot()?;
        if route.proxy.is_none() && environment::system_proxy_enabled() {
            // A system proxy appeared after direct mode was accepted; fail
            // closed rather than silently following it.
            return Err(proxy_failed("system-proxy-present"));
        }
        Ok(())
    }

    pub fn set_proxy(&self, route: ResolvedEgress) -> Result<(), BrowserError> {
        let spec = environment::build_route(&route)?;
        let same =
            !self.inner.is_blocked() && self.inner.route_key().ok().as_ref() == Some(&spec.key);
        match route_proof::update(same, self.inner.view_count.load(Ordering::SeqCst)) {
            route_proof::RouteUpdate::Keep => return Ok(()),
            route_proof::RouteUpdate::Review => return Err(proxy_failed("route-restart-required")),
            route_proof::RouteUpdate::Install => {}
        }
        let lease = Lease::prepare(spec, &route)?;
        let app = self.inner.app();
        let has_store = self
            .inner
            .store_key
            .lock()
            .map(|slot| slot.is_some())
            .unwrap_or(false);
        if has_store {
            let Some(app) = app else {
                return Err(BrowserError::unavailable("not-attached"));
            };
            let inner = self.inner.clone();
            let snapshot = RouteSnapshot::for_lease(&lease);
            dispatch_main(&app, move || {
                environment::apply_store_route(&inner, &snapshot)
            })?;
            self.inner.set_store_key(lease.key.clone());
        }
        let old = self
            .inner
            .route
            .lock()
            .map_err(|_| proxy_failed("route"))?
            .lease
            .replace(lease);
        drop(old); // joins the retired listener outside the route mutex
        self.inner.blocked.store(false, Ordering::SeqCst);
        Ok(())
    }

    pub fn block_network(&self) -> Result<(), BrowserError> {
        self.inner.blocked.store(true, Ordering::SeqCst);
        let retired = self
            .inner
            .route
            .lock()
            .map_err(|_| proxy_failed("route"))?
            .lease
            .take();
        drop(retired);
        let inner = self.inner.clone();
        if inner.view_count.load(Ordering::SeqCst) == 0 {
            inner.clear_store_key();
            return Ok(());
        }
        let Some(app) = inner.app() else {
            return Err(BrowserError::new(ErrorCode::Unavailable, true).detail("network-block"));
        };
        let run_inner = inner.clone();
        let result = dispatch_main(&app, move || view::block_network_main(&run_inner));
        inner.clear_store_key();
        result
    }

    pub fn accept_engine_download(&self, transfer_id: &str) -> Result<(), BrowserError> {
        let app = self
            .inner
            .app()
            .ok_or_else(|| BrowserError::unavailable("engine-unavailable"))?;
        let id = transfer_id.to_owned();
        dispatch_main(&app, move || downloads::engine_accept(&id))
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
        dispatch_main(&app, move || Ok(downloads::engine_status(&id)))
    }

    pub fn cancel_engine_download(&self, transfer_id: &str) -> Result<(), BrowserError> {
        let Some(app) = self.inner.app() else {
            return Ok(());
        };
        let id = transfer_id.to_string();
        dispatch_main(&app, move || {
            downloads::engine_cancel(&id);
            Ok(())
        })?;
        Ok(())
    }

    pub fn probe_leave(&self, _tab_ids: &[String]) -> Result<Vec<LeaveProtection>, BrowserError> {
        // WKWebView has no non-destructive API that raises the real
        // `beforeunload` confirmation without navigating/closing the page.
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
        dispatch_main(&app, move || Ok(view::held_views_main(&inner, &ids)))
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
        let parent_raw = window_ns_view_raw(app, &label)?;
        dispatch_main(app, move || {
            view::ensure_view_main(&inner, parent_raw, spec)
        })
    }

    pub fn navigate(&self, tab_id: &str, url: &str, view_epoch: u64) -> Result<(), BrowserError> {
        self.ensure_available()?;
        self.ensure_live_route()?;
        let target = super::decide::validate_target_url(url)?;
        let app = self.attached_app()?;
        let label = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_main(&app, move || {
            let _ = label;
            view::navigate_main(&inner, &tab, &target, view_epoch)
        })
    }

    fn navigation_action(&self, tab_id: &str, action: &'static str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        self.ensure_live_route()?;
        let app = self.attached_app()?;
        let _ = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_main(&app, move || {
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

    pub fn stop(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let _ = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_main(&app, move || view::stop_main(&inner, &tab))
    }

    pub fn set_zoom(&self, tab_id: &str, zoom: f64) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let zoom = clamp_zoom(zoom)?;
        let app = self.attached_app()?;
        let _ = self.tab_label(tab_id)?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_main(&app, move || view::set_zoom_main(&inner, &tab, zoom))
    }

    pub fn find(&self, tab_id: &str, text: &str, forward: bool) -> Result<(), BrowserError> {
        self.ensure_available()?;
        self.tab_label(tab_id)?;
        let app = self.attached_app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        let query = text.to_string();
        dispatch_main(&app, move || find::run(inner, tab, query, forward))
    }

    pub fn clear_find(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.find(tab_id, "", true)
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
        dispatch_main(&app, move || match tab.as_deref() {
            Some(tab) => view::focus_tab_main(&inner, &label, tab),
            None => view::focus_shell_main(&inner, &label),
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
        let inner = self.inner.clone();
        let label = window_label.to_string();
        dispatch_main(&app, move || {
            view::set_window_layout_main(&inner, &label);
            Ok(())
        })
    }

    pub fn show_tab(&self, window_label: &str, tab_id: &str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.attached_app()?;
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let tab = tab_id.to_string();
        dispatch_main(&app, move || view::show_tab_main(&inner, &label, &tab))
    }

    pub fn hide_window_views(&self, window_label: &str) -> Result<(), BrowserError> {
        let Some(app) = self.inner.app() else {
            return Ok(());
        };
        let inner = self.inner.clone();
        let label = window_label.to_string();
        dispatch_main(&app, move || {
            view::hide_window_views_main(&inner, &label);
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
        let target_parent_raw = window_ns_view_raw(&app, target_window)?;
        if let Ok(mut layouts) = self.inner.layouts.lock() {
            layouts.insert(target_window.to_string(), WindowLayout { rect, visible });
        }
        if let Ok(mut windows) = self.inner.windows.lock() {
            windows.entry(target_window.to_string()).or_default();
        }
        let inner = self.inner.clone();
        let target = target_window.to_string();
        let tabs = tab_ids.to_vec();
        dispatch_main(&app, move || {
            view::move_views_main(&inner, &target, target_parent_raw, &tabs)
        })
    }

    pub fn destroy_view(&self, tab_id: &str) {
        let Some(app) = self.inner.app() else {
            return;
        };
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        let _ = dispatch_main(&app, move || {
            view::destroy_view_main(&inner, &tab);
            Ok(())
        });
    }

    pub(crate) fn destroy_rejected_view(
        &self,
        tab_id: &str,
        token: u64,
    ) -> Result<bool, BrowserError> {
        let app = self.attached_app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        dispatch_main(&app, move || {
            let matches = state::with_view(inner.id, &tab, |entry| {
                entry.runtime.document_guard.matches(token)
            })
            .unwrap_or(false);
            if matches {
                view::destroy_view_main(&inner, &tab);
            }
            Ok(matches)
        })
    }

    pub fn destroy_window(&self, window_label: &str) {
        let Some(app) = self.inner.app() else {
            return;
        };
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let _ = dispatch_main(&app, move || {
            view::destroy_window_main(&inner, &label);
            Ok(())
        });
    }

    pub fn clear_site_data(&self) -> Result<(), BrowserError> {
        let inner = self.inner.clone();
        let result = match inner.app() {
            Some(app) => {
                let run_inner = inner.clone();
                dispatch_main(&app, move || environment::clear_site_data(&run_inner))
            }
            None => {
                if MainThreadMarker::new().is_some() {
                    environment::clear_site_data(&inner)
                } else {
                    Err(BrowserError::unavailable("not-attached"))
                }
            }
        };
        if result.is_ok() {
            inner.clear_store_key();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    include!("tests.rs");
}
