//! Linux native WebKitGTK driver (design §§4, 6, 7).
//!
//! `PlatformDriver` is `Send + Sync`: it holds only plain data, the Tauri
//! `AppHandle`, the Core sink, the loopback proxy forwarder and layout/pointer
//! maps. All GTK/WebKit objects live in `state`'s main-thread registry; every
//! operation is marshalled with `run_on_main` (inline when already on the GTK
//! main thread, otherwise `AppHandle::run_on_main_thread` plus a bounded wait).
//!
//! The driver never touches WebKit in `new`, never creates the site directory
//! before the first view, never registers a script message handler or user
//! script, and never falls back to direct egress when an explicit proxy route
//! cannot be established.

mod authentication;
mod certificate;
mod cookies;
mod fetch_guard;
mod history;
mod leave_probe;
mod main_document;
mod proxy_challenge;
mod security;
mod site_ops;
mod state;
mod view;
mod window_ops;

use super::decide::{WindowLayout, clamp_zoom};
use super::proxy::{BlockedForwarder, LocalProxyForwarder, ProxyToken};
use crate::browser::driver::{DriverEvent, DriverSink, ViewSpec};
use crate::browser::model::{BrowserError, CapabilityLimitation, Caps, ErrorCode};
use crate::browser::network::ResolvedEgress;
use crate::runtime::paths::ProfilePaths;
use site_ops::{clear_find_main, ensure_view_main};
use state::{PendingNav, with_state};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tauri::AppHandle;
use webkit2gtk::{BackForwardListExt, BackForwardListItemExt, WebViewExt};

static NEXT_DRIVER_ID: AtomicU64 = AtomicU64::new(1);

const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const SITE_CLEAR_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct RouteRuntime {
    forwarder: Option<LocalProxyForwarder>,
    /// Loopback sink kept alive while the network gate is closed.
    blocker: Option<BlockedForwarder>,
    proxy_url: Option<String>,
    configured: bool,
    blocked: bool,
    route_key: Option<String>,
    direct_route: Option<ResolvedEgress>,
}

/// Shared, `Send + Sync` driver data captured by main-thread closures.
pub(super) struct PlatformInner {
    pub id: u64,
    pub paths: ProfilePaths,
    pub engine: String,
    pub available: bool,
    pub unavailable_detail: Option<&'static str>,
    app: Mutex<Option<AppHandle>>,
    sink: RwLock<Option<DriverSink>>,
    route: Mutex<RouteRuntime>,
    /// `Some(detail)` when persistent cookie storage could not be configured;
    /// `caps` reports `persistent_sites: false` + a limitation instead of
    /// claiming persistent logins.
    security: Arc<security::Proofs>,
    cookie_limitation: Mutex<Option<&'static str>>,
    pub layouts: Mutex<HashMap<String, WindowLayout>>,
    /// `WebView` raw pointer -> `tab_id`, used to attribute `download-started`
    /// (a context-level signal) to the initiating tab.
    pub view_keys: Mutex<HashMap<usize, String>>,
    last_active_tab: Mutex<Option<String>>,
}

impl PlatformInner {
    fn admit_sandbox(&self) -> Result<(), BrowserError> {
        self.security
            .permit(!self.paths.private_browser() && !self.paths.remote_browser())
    }

    fn emit(&self, event: DriverEvent) {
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

    fn app(&self) -> Option<AppHandle> {
        self.app.lock().ok().and_then(|slot| slot.clone())
    }

    pub(super) fn download_route_snapshot(&self) -> Option<(String, Option<String>)> {
        let state = self.route.lock().ok()?;
        if !state.configured || state.blocked {
            return None;
        }
        Some((state.route_key.clone()?, state.proxy_url.clone()))
    }

    pub(super) fn download_route_key(&self) -> Option<String> {
        self.download_route_snapshot().map(|(key, _)| key)
    }

    fn route_configured(&self) -> bool {
        self.route
            .lock()
            .map(|state| state.configured && !state.blocked)
            .unwrap_or(false)
    }

    pub(super) fn cookie_limitation(&self) -> Option<&'static str> {
        self.cookie_limitation.lock().ok().and_then(|slot| *slot)
    }

    pub(super) fn set_cookie_limitation(&self, detail: Option<&'static str>) {
        if let Ok(mut slot) = self.cookie_limitation.lock() {
            *slot = detail;
        }
    }

    fn route_is_proxy(&self) -> bool {
        self.route
            .lock()
            .map(|state| state.proxy_url.is_some())
            .unwrap_or(false)
    }

    fn proxy_url(&self) -> Option<String> {
        self.route
            .lock()
            .ok()
            .and_then(|state| state.proxy_url.clone())
    }

    fn proxy_token_for(
        &self,
        tab: &str,
        owner: &str,
        binding: &crate::browser::download::origin::NativeDownloadBinding,
        host: Option<&str>,
        port: u32,
        realm: &str,
    ) -> Option<ProxyToken> {
        let route = self.route.lock().ok()?;
        if !route.configured
            || route.blocked
            || !binding.matches(self.id, tab, owner, route.route_key.as_deref()?)
        {
            return None;
        }
        let f = route.forwarder.as_ref()?;
        (f.token().realm == realm && proxy_challenge::matches_listener(f.addr(), host, port))
            .then(|| f.token().clone())
    }

    fn set_active_tab(&self, tab_id: &str) {
        if let Ok(mut slot) = self.last_active_tab.lock() {
            *slot = Some(tab_id.to_string());
        }
    }

    fn clear_active_tab(&self, tab_id: &str) {
        if let Ok(mut slot) = self.last_active_tab.lock() {
            if slot.as_deref() == Some(tab_id) {
                *slot = None;
            }
        }
    }

    pub(super) fn last_active_tab(&self) -> Option<String> {
        self.last_active_tab
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }
}

/// Execute `f` on the GTK main thread. When already on the GTK main thread the
/// closure runs inline; otherwise it is dispatched through Tauri's main-thread
/// event loop and awaited with a bounded timeout. Never called while holding a
/// `with_state` borrow.
pub(super) fn run_on_main<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, BrowserError> {
    if gtk::is_initialized_main_thread() {
        return Ok(f());
    }
    let (tx, rx) = std::sync::mpsc::sync_channel::<T>(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|_| BrowserError::unavailable("main-thread"))?;
    rx.recv_timeout(MAIN_THREAD_TIMEOUT)
        .map_err(|_| BrowserError::unavailable("main-thread-timeout"))
}

fn proxy_failed(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail(detail)
}

fn not_found(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail(detail)
}

fn engine_info() -> (String, bool, Option<&'static str>) {
    // Version getters are plain C accessors and are safe before GTK init.
    let major = unsafe { webkit2gtk::ffi::webkit_get_major_version() };
    let minor = unsafe { webkit2gtk::ffi::webkit_get_minor_version() };
    let micro = unsafe { webkit2gtk::ffi::webkit_get_micro_version() };
    let engine = format!("WebKitGTK {major}.{minor}.{micro}");
    if major < 2 {
        return (engine, false, Some("engine-unavailable"));
    }
    if !display_available() {
        return (engine, false, Some("display-unavailable"));
    }
    (engine, true, None)
}

fn display_available() -> bool {
    let present = |key: &str| {
        std::env::var_os(key)
            .map(|value| !value.is_empty())
            .unwrap_or(false)
    };
    present("DISPLAY") || present("WAYLAND_DISPLAY")
}

/// Linux WebKitGTK platform driver.
#[derive(Clone)]
pub struct PlatformDriver {
    inner: Arc<PlatformInner>,
}

impl PlatformDriver {
    pub(crate) fn download_driver_id(&self) -> u64 {
        self.inner.id
    }

    pub fn new(paths: ProfilePaths) -> Self {
        Self::with_engine_info(paths, engine_info())
    }
    fn with_engine_info(paths: ProfilePaths, info: (String, bool, Option<&'static str>)) -> Self {
        let (engine, available, unavailable_detail) = info;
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
                security: Default::default(),
                cookie_limitation: Mutex::new(None),
                layouts: Mutex::new(HashMap::new()),
                view_keys: Mutex::new(HashMap::new()),
                last_active_tab: Mutex::new(None),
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
        // Persistent cookies are advertised only while the CookieManager
        // persistent storage actually initialized; otherwise report the
        // login limitation honestly.
        let cookie_limitation = inner.cookie_limitation();
        let mut limitations = vec![CapabilityLimitation {
            capability: "popup-opener".into(),
            code: "UNSUPPORTED".into(),
            detail_id: "new-window-opener-blocked".into(),
        }];
        if let Some(detail) = cookie_limitation {
            limitations.push(CapabilityLimitation {
                capability: "persistent-sites".into(),
                code: "DEGRADED".into(),
                detail_id: detail.into(),
            });
        }
        Caps {
            isolated: true,
            routes: vec!["app".into(), "custom".into(), "none".into()],
            persistent_sites: cookie_limitation.is_none(),
            live_move: true,
            find: true,
            // Native intake captures the original response until complete
            // redirect-chain proof can support a safe independent GET.
            download_kinds: vec!["native-response".into()],
            engine: inner.engine.clone(),
            limitations,
            capabilities: Vec::new(),
        }
    }

    #[allow(dead_code)]
    pub(crate) fn sandbox_challenge(&self) -> Option<u64> {
        self.inner.security.challenge()
    }
    pub(crate) fn accept_sandbox(&self, stamp: u64) -> bool {
        self.inner.security.accept(stamp)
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

    pub fn set_proxy(&self, route: ResolvedEgress) -> Result<(), BrowserError> {
        let inner = self.inner.clone();
        // Start the new forwarder (and validate the upstream) before changing
        // anything. Direct routes create no listener and no socket. On failure
        // the old route is left untouched and the caller keeps the gate closed.
        let new_forwarder = LocalProxyForwarder::start(&route)?;
        let new_url = new_forwarder.as_ref().map(|forwarder| forwarder.url());

        // Swap the route state first so the WebKit `authenticate` handler for a
        // new forwarder challenge already sees the new token. The old forwarder
        // (and any network blocker) is kept alive locally until WebKit has been
        // switched, so in-flight requests can drain; it is then dropped
        // (listener + tunnels closed).
        let (old_forwarder, old_blocker) = {
            let mut route_state = inner
                .route
                .lock()
                .map_err(|_| BrowserError::unavailable("route"))?;
            route_state.route_key =
                Some(crate::browser::download::origin::NativeDownloadBinding::route_key(&route));
            route_state.direct_route = route.is_direct().then(|| route.clone());
            route_state.proxy_url = new_url.clone();
            route_state.configured = true;
            route_state.blocked = false;
            (
                std::mem::replace(&mut route_state.forwarder, new_forwarder),
                route_state.blocker.take(),
            )
        };

        let applied = if let Some(app) = inner.app() {
            let apply_inner = inner.clone();
            let apply_url = new_url.clone();
            let apply_key =
                crate::browser::download::origin::NativeDownloadBinding::route_key(&route);
            run_on_main(&app, move || {
                with_state(apply_inner.id, |state| {
                    state.network_blocked = false;
                    if let Some(context) = state.context.as_mut() {
                        if context.route_key != apply_key {
                            for entry in state.views.values() {
                                entry.runtime_mut().document_guard.invalidate_download();
                            }
                        }
                        state::apply_proxy_to_manager(&context.manager, apply_url.as_deref());
                        context.route_key = apply_key;
                    }
                });
            })
        } else {
            Ok(())
        };
        drop(old_forwarder);
        drop(old_blocker);
        if let Err(error) = applied {
            // WebKit could not be switched: fail closed rather than leaving a
            // half-applied route behind.
            if let Ok(mut route_state) = inner.route.lock() {
                route_state.proxy_url = None;
                route_state.configured = false;
                route_state.blocked = true;
                let forwarder = route_state.forwarder.take();
                drop(route_state);
                drop(forwarder);
            }
            return Err(error);
        }
        Ok(())
    }

    /// Fail closed immediately: point WebKit at a loopback sink, drop the old
    /// forwarder so existing tunnels close, stop every view and terminate its
    /// web process (timers, fetches and WebSockets stop). `set_proxy` is the
    /// only operation that clears the blocked state. Works without an attached
    /// GTK app (unit tests / never-opened browser) by swapping route state.
    pub fn block_network(&self) -> Result<(), BrowserError> {
        self.inner.security.expire();
        let inner = self.inner.clone();
        let sink_url = {
            let mut route_state = inner
                .route
                .lock()
                .map_err(|_| BrowserError::unavailable("route"))?;
            if route_state.blocker.is_none() {
                // Prepared before mutating any state: if the sink cannot
                // start, the old route state is left for the caller to fail
                // closed via view destruction.
                route_state.blocker = Some(BlockedForwarder::start()?);
            }
            let url = route_state
                .blocker
                .as_ref()
                .map(BlockedForwarder::url)
                .unwrap_or_default();
            route_state.proxy_url = Some(url.clone());
            route_state.configured = false;
            route_state.blocked = true;
            let old_forwarder = route_state.forwarder.take();
            drop(route_state);
            // Closing the old forwarder closes every existing tunnel; new
            // attempts to reach its closed listener are refused.
            drop(old_forwarder);
            url
        };
        if let Some(app) = inner.app() {
            let apply_inner = inner.clone();
            let sink = sink_url.clone();
            run_on_main(&app, move || {
                state::block_network_on_main(&apply_inner, &sink)
            })?;
        }
        Ok(())
    }

    pub fn ensure_view(&self, app: &AppHandle, spec: ViewSpec) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let inner = self.inner.clone();
        if !spec.url.trim().is_empty() && !inner.route_configured() {
            // Fail closed: never issue a request before Core has resolved the
            // egress route (direct or explicit proxy).
            return Err(proxy_failed("route-unset"));
        }
        if let Ok(mut slot) = inner.app.lock() {
            if slot.is_none() {
                *slot = Some(app.clone());
            }
        }
        // A host can report "enabled" but fatally terminate WebKit during
        // startup. Validate before touching a real profile or acquiring the
        // main-thread registry; never continue on unknown or failed launch.
        if let Some(cause) = crate::linux_webkit_launch::launch_refusal() {
            return Err(BrowserError::unavailable(cause));
        }
        let dispatch = app.clone();
        let main_app = app.clone();
        run_on_main(&dispatch, move || ensure_view_main(inner, main_app, spec))?
    }

    pub fn navigate(&self, tab_id: &str, url: &str, view_epoch: u64) -> Result<(), BrowserError> {
        self.inner.admit_sandbox()?;
        self.ensure_available()?;
        if !self.inner.route_configured() {
            return Err(proxy_failed("route-unset"));
        }
        let app = self.app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        let target = url.to_string();
        let rebuild_app = app.clone();
        run_on_main(&app, move || -> Result<(), BrowserError> {
            enum Target {
                View(webkit2gtk::WebView),
                Rebuild(ViewSpec),
            }
            let action = with_state(inner.id, |state| -> Result<Target, BrowserError> {
                let Some(entry) = state.views.get(&tab) else {
                    return Err(not_found("tab"));
                };
                let (crashed, reusable, window_label, zoom) = {
                    let runtime = entry.runtime();
                    (
                        runtime.crashed,
                        runtime.reusable_on_route(
                            inner.id,
                            &tab,
                            state.context.as_ref().map(|ctx| ctx.route_key.as_str()),
                        ),
                        runtime.window_label.clone(),
                        runtime.zoom,
                    )
                };
                if view_epoch < entry.runtime().view_epoch {
                    return Err(BrowserError::stale_owner("view-epoch"));
                }
                if crashed {
                    return Err(BrowserError::new(ErrorCode::EngineCrashed, true).detail("crashed"));
                }
                if !reusable {
                    return Ok(Target::Rebuild(ViewSpec {
                        tab_id: tab.clone(),
                        window_label,
                        url: target.clone(),
                        zoom,
                        view_epoch,
                    }));
                }
                {
                    let mut runtime = entry.runtime_mut();
                    runtime.view_epoch = view_epoch;
                    runtime.active_epoch = None;
                    runtime.history.clear_selection();
                    runtime.document_guard.prepare_web();
                    runtime.document_guard.development_origin.issue(&target);
                    runtime.pending_nav = Some(PendingNav {
                        uri: target.clone(),
                        method: Some("GET".into()),
                        user_gesture: false,
                        is_redirect: false,
                    });
                    runtime.failed_load = false;
                }
                Ok(Target::View(entry.view.clone()))
            })?;
            match action {
                Target::View(view) => view.load_uri(&target),
                Target::Rebuild(spec) => {
                    ensure_view_main(inner.clone(), rebuild_app, spec)?;
                }
            }
            Ok(())
        })?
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
        let app = self.app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        run_on_main(&app, move || -> Result<(), BrowserError> {
            let view = with_state(
                inner.id,
                |state| -> Result<Option<webkit2gtk::WebView>, BrowserError> {
                    let Some(entry) = state.views.get(&tab) else {
                        return Err(not_found("tab"));
                    };
                    if entry.runtime().crashed {
                        return Ok(None);
                    }
                    entry.runtime_mut().history.clear_selection();
                    Ok(Some(entry.view.clone()))
                },
            )?;
            if let Some(view) = view {
                view.stop_loading();
            }
            Ok(())
        })?
    }

    fn navigation_action(&self, tab_id: &str, action: &'static str) -> Result<(), BrowserError> {
        self.inner.admit_sandbox()?;
        self.ensure_available()?;
        if !self.inner.route_configured() {
            return Err(proxy_failed("route-unset"));
        }
        let app = self.app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        run_on_main(&app, move || -> Result<(), BrowserError> {
            let (view, epoch) = with_state(inner.id, |state| {
                let entry = state.views.get(&tab).ok_or_else(|| not_found("tab"))?;
                if entry.runtime().crashed {
                    return Err(BrowserError::new(ErrorCode::EngineCrashed, true).detail("crashed"));
                }
                if entry.runtime().document_guard.quarantined() {
                    return Err(BrowserError::unavailable("view-quarantined"));
                }
                entry.runtime_mut().document_guard.prepare_web();
                Ok((entry.view.clone(), entry.runtime().view_epoch))
            })?;
            if (action == "back" && !view.can_go_back())
                || (action == "forward" && !view.can_go_forward())
            {
                return Err(BrowserError::unavailable("history-target-unavailable"));
            }
            // Retain both SDK items. A later list movement must never make us
            // issue a different Back/Forward request by relative position.
            let selected = if matches!(action, "back" | "forward") {
                let list = view
                    .back_forward_list()
                    .ok_or_else(|| not_found("history-list"))?;
                let target = if action == "back" {
                    list.back_item()
                } else {
                    list.forward_item()
                }
                .ok_or_else(|| BrowserError::unavailable("history-target-unavailable"))?;
                let current = list.current_item();
                let from = current.as_ref().and_then(|i| i.uri());
                let to = target.uri();
                Some((current, from, target, to))
            } else {
                None
            };
            // SDK queries can reenter. Check the same original view and
            // epoch again before retiring the previous document or issuing.
            with_state(inner.id, |state| {
                let entry = state.views.get(&tab).ok_or_else(|| not_found("tab"))?;
                let mut rt = entry.runtime_mut();
                if entry.view != view
                    || rt.view_epoch != epoch
                    || rt.crashed
                    || rt.document_guard.quarantined()
                {
                    return Err(BrowserError::unavailable("navigation-owner-changed"));
                }
                rt.history.clear_selection();
                if let Some((Some(current), Some(from), target, Some(to))) = &selected
                    && rt.active_epoch == Some(epoch)
                    && !rt.failed_load
                    && rt.pending_nav.is_none()
                    && rt.uri == from.as_str()
                {
                    rt.history
                        .select(epoch, (current, from.as_str()), (target, to.as_str()));
                }
                rt.active_epoch = None;
                Ok(())
            })?;
            if let Some((_, _, target, _)) = selected {
                view.go_to_back_forward_list_item(&target);
            } else if action == "reload" {
                view.reload();
            } else {
                return Err(BrowserError::unavailable("navigation-action-unknown"));
            }
            Ok(())
        })?
    }

    pub fn set_zoom(&self, tab_id: &str, zoom: f64) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let zoom = clamp_zoom(zoom)?;
        let app = self.app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        run_on_main(&app, move || -> Result<(), BrowserError> {
            with_state(inner.id, |state| -> Result<(), BrowserError> {
                let Some(entry) = state.views.get(&tab) else {
                    return Err(not_found("tab"));
                };
                entry.view.set_zoom_level(zoom);
                entry.runtime_mut().zoom = zoom;
                Ok(())
            })
        })?
    }

    pub fn find(&self, tab_id: &str, text: &str, forward: bool) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        let text = text.to_string();
        run_on_main(&app, move || -> Result<(), BrowserError> {
            if text.is_empty() {
                return clear_find_main(&inner, &tab);
            }
            let target = with_state(
                inner.id,
                |state| -> Result<
                    Option<(
                        webkit2gtk::WebView,
                        std::rc::Rc<std::cell::RefCell<state::ViewRuntime>>,
                    )>,
                    BrowserError,
                > {
                    let Some(entry) = state.views.get(&tab) else {
                        return Err(not_found("tab"));
                    };
                    if entry.runtime().crashed {
                        return Err(
                            BrowserError::new(ErrorCode::EngineCrashed, true).detail("crashed")
                        );
                    }
                    Ok(Some((entry.view.clone(), entry.runtime.clone())))
                },
            )?;
            let Some((view, runtime)) = target else {
                return Ok(());
            };
            view::run_find(&view, &runtime, &text, forward)
        })?
    }

    pub fn clear_find(&self, tab_id: &str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        run_on_main(&app, move || clear_find_main(&inner, &tab))?
    }
}

impl PlatformDriver {
    fn app(&self) -> Result<AppHandle, BrowserError> {
        self.inner
            .app()
            .ok_or_else(|| BrowserError::unavailable("not-attached"))
    }
}
