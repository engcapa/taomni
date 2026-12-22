//! Main-thread GTK/WebKit state for the Linux driver.
//!
//! GTK objects are neither `Send` nor `Sync`, but `Driver` must be usable from
//! Core's async workers (`Arc<Driver>`). The driver therefore keeps only
//! plain data in `PlatformInner` (`Send + Sync`) and stores every GTK/WebKit
//! object — the profile's `WebContext`, per-window overlays and per-tab views —
//! in a main-thread-local registry keyed by driver id. All entry points run
//! their GTK work through `run_on_main`, so this registry is only ever touched
//! on the GTK main thread.

use super::super::decide::{self, effective_layout};
use super::super::proxy::AUTH_REALM;
use super::super::site::SitePaths;
use super::PlatformInner;
use super::cookies;
use crate::browser::driver::DriverEvent;
use crate::browser::model::{BrowserError, ErrorCode};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Manager};
use webkit2gtk::{
    AuthenticationRequestExt, NetworkProxyMode, NetworkProxySettings, TLSErrorsPolicy, WebContext,
    WebContextExt, WebResource, WebView, WebViewExt, WebsiteDataManager, WebsiteDataManagerExt,
    WebsiteDataManagerExtManual, glib,
};

static NEXT_VIEW_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static REGISTRY: RefCell<HashMap<u64, MainState>> = RefCell::new(HashMap::new());
}

/// Run `f` against the main-thread state for `driver_id`. Must only be called
/// on the GTK main thread. The returned value is moved out before the borrow is
/// released, so callers may safely drop removed widgets after this returns.
pub(super) fn with_state<R>(driver_id: u64, f: impl FnOnce(&mut MainState) -> R) -> R {
    REGISTRY.with(|cell| {
        let mut registry = cell.borrow_mut();
        let state = registry.entry(driver_id).or_insert_with(MainState::default);
        f(state)
    })
}

/// Per-profile WebKit context and data manager.
pub(super) struct ContextState {
    pub context: WebContext,
    pub manager: WebsiteDataManager,
    pub route_key: String,
}

/// One browser window: the overlay wrapping Tauri's `default_vbox` plus a
/// full-window `GtkFixed` that hosts browser page widgets.
pub(super) struct WindowEntry {
    pub gtk_window: gtk::ApplicationWindow,
    pub overlay: gtk::Overlay,
    pub fixed: gtk::Fixed,
    pub default_vbox: gtk::Box,
    /// The trusted shell WebView (Tauri's Wry view) used to return focus to the
    /// chrome; it stays the main child of the overlay.
    pub shell_view: Option<WebView>,
    pub mapped: bool,
    pub iconified: bool,
    /// Set by `hide_window_views` (mode switch / unmount / release) so later
    /// layout updates do not reveal a view again until `show_tab`.
    pub suppressed: bool,
    pub active_tab: Option<String>,
    pub tabs: Vec<String>,
}

/// Cached navigation action information captured in `decide-policy` and used
/// for `LoadStarted` (WebKitGTK reports `uri()` stale at `STARTED` for link
/// navigations, and exposes no method/gesture on `load-changed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PendingNav {
    pub uri: String,
    pub method: Option<String>,
    pub user_gesture: bool,
    pub is_redirect: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FindState {
    pub query: String,
    pub matches: i32,
    pub current: i32,
    pub failed: bool,
}

/// Per-view runtime shared with the view's signal handlers (main thread only).
pub(super) struct ViewRuntime {
    /// Monotonic logical view-instance identity (never a raw GTK address).
    pub view_id: u64,
    pub window_label: String,
    pub zoom: f64,
    /// Core-issued view/navigation generation stamped on emitted events.
    pub view_epoch: u64,
    /// Admitted document epoch (set by navigation policy/load start; cleared
    /// when a superseding Core request retires the old document).
    pub active_epoch: Option<u64>,
    pub title: String,
    pub uri: String,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub crashed: bool,
    pub document_guard: crate::browser::driver::DocumentGuard,
    /// A main-frame load failed and the following `load-changed(FINISHED)`
    /// must not be reported as a successful `LoadFinished`.
    pub failed_load: bool,
    /// `load-failed-with-tls-errors` already reported the failure; the
    /// subsequent generic `load-failed` is suppressed once.
    pub tls_failure_pending: bool,
    pub pending_nav: Option<PendingNav>,
    /// Top-level resource request methods captured from `resource-load-started`
    /// and keyed by retained WebResource object identity (never URL equality).
    pub resource_methods: HashMap<usize, (WebResource, String)>,
    pub previous_main_resource: Option<WebResource>,
    pub resource_capture_open: bool,
    /// Trusted method for the current top-level navigation (Core pending or
    /// top-level WebResource request evidence; never borrowed across documents).
    pub top_method: Option<String>,
    pub top_method_known: bool,
    pub top_start_url: Option<String>,
    pub top_start_gesture: bool,
    pub top_start_redirect: bool,
    pub find: FindState,
}

impl ViewRuntime {
    pub(super) fn new(window_label: &str, zoom: f64, view_epoch: u64) -> Self {
        Self {
            view_id: NEXT_VIEW_ID.fetch_add(1, Ordering::SeqCst).max(1),
            window_label: window_label.to_string(),
            zoom,
            view_epoch,
            active_epoch: None,
            title: String::new(),
            uri: String::new(),
            can_go_back: false,
            can_go_forward: false,
            crashed: false,
            document_guard: Default::default(),
            failed_load: false,
            tls_failure_pending: false,
            pending_nav: None,
            resource_methods: HashMap::new(),
            previous_main_resource: None,
            resource_capture_open: false,
            top_method: None,
            top_method_known: false,
            top_start_url: None,
            top_start_gesture: false,
            top_start_redirect: false,
            find: FindState::default(),
        }
    }
}

/// One native page view plus shared runtime.
pub(super) struct ViewEntry {
    pub view: WebView,
    pub runtime: Rc<RefCell<ViewRuntime>>,
    /// Flipped before an intentional destruction so the widget's `destroy`
    /// signal handler does not treat it as an unexpected external destroy.
    pub intentional: Rc<std::cell::Cell<bool>>,
    /// Set before any synchronous native teardown/stop call so every callback
    /// from this view is ignored immediately without touching the state cell.
    pub retired: Rc<Cell<bool>>,
}

impl ViewEntry {
    pub(super) fn runtime(&self) -> std::cell::Ref<'_, ViewRuntime> {
        self.runtime.borrow()
    }

    pub(super) fn runtime_mut(&self) -> std::cell::RefMut<'_, ViewRuntime> {
        self.runtime.borrow_mut()
    }

    pub(super) fn window_label(&self) -> String {
        self.runtime.borrow().window_label.clone()
    }

    pub(super) fn retire(&self) {
        self.retired.set(true);
        self.runtime
            .borrow_mut()
            .document_guard
            .invalidate_download();
    }
}

/// Live-view gate for callbacks. Retired/quarantined/crashed views are ignored
/// before any runtime borrow so synchronous teardown cannot re-enter a
/// borrowed `RefCell`.
pub(super) fn live_epoch(
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) -> Option<u64> {
    if retired.get() {
        return None;
    }
    let state = runtime.borrow();
    if state.crashed || state.document_guard.quarantined() {
        return None;
    }
    Some(state.view_epoch)
}

/// Alias for view-level events (process termination) that do not require an
/// admitted document.
pub(super) fn live_view_epoch(
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) -> Option<u64> {
    live_epoch(runtime, retired)
}

/// Document callbacks require the current view epoch to have admitted a
/// navigation/document; superseding requests clear `active_epoch` first.
pub(super) fn live_document_epoch(
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) -> Option<u64> {
    if retired.get() {
        return None;
    }
    let state = runtime.borrow();
    if state.crashed || state.document_guard.quarantined() {
        return None;
    }
    (state.active_epoch == Some(state.view_epoch)).then_some(state.view_epoch)
}

pub(super) fn navigation_uri_key(raw: &str) -> String {
    decide::validate_target_url(raw).unwrap_or_else(|_| raw.trim().to_string())
}

pub(super) struct MainState {
    pub context: Option<ContextState>,
    pub windows: HashMap<String, WindowEntry>,
    pub views: HashMap<String, ViewEntry>,
    /// Set by `block_network`: while true no new view may be created and
    /// existing views were stopped/terminated until `set_proxy` succeeds.
    pub network_blocked: bool,
}

impl Default for MainState {
    fn default() -> Self {
        Self {
            context: None,
            windows: HashMap::new(),
            views: HashMap::new(),
            network_blocked: false,
        }
    }
}

impl MainState {
    /// Remove a window and every view it owns, without touching GTK widgets.
    /// Returns the removed entries so the caller drops them outside the
    /// registry borrow (dropping widgets can emit signals that re-enter state).
    pub(super) fn forget_window(
        &mut self,
        inner: &Arc<PlatformInner>,
        label: &str,
    ) -> (Option<WindowEntry>, Vec<ViewEntry>) {
        let Some(window) = self.windows.remove(label) else {
            return (None, Vec::new());
        };
        let mut removed = Vec::new();
        for tab in &window.tabs {
            if let Some(entry) = self.views.remove(tab) {
                entry.retire();
                removed.push(entry);
            }
        }
        if let Ok(mut keys) = inner.view_keys.lock() {
            let tabs = &window.tabs;
            keys.retain(|_, tab| !tabs.contains(tab));
        }
        if let Ok(mut layouts) = inner.layouts.lock() {
            layouts.remove(label);
        }
        (Some(window), removed)
    }

    /// Remove one view from the state if it still maps to `view`.
    pub(super) fn take_view_if_same(
        &mut self,
        inner: &Arc<PlatformInner>,
        tab_id: &str,
        view: &WebView,
    ) -> Option<ViewEntry> {
        let same = self
            .views
            .get(tab_id)
            .is_some_and(|entry| entry.view.as_ptr() == view.as_ptr());
        if !same {
            return None;
        }
        let entry = self.views.remove(tab_id)?;
        entry.retire();
        if let Ok(mut keys) = inner.view_keys.lock() {
            keys.remove(&(view.as_ptr() as usize));
        }
        for window in self.windows.values_mut() {
            window.tabs.retain(|tab| tab != tab_id);
            if window.active_tab.as_deref() == Some(tab_id) {
                window.active_tab = None;
            }
        }
        Some(entry)
    }
}

/// Install the full-window overlay for `label` if it is not installed yet.
///
/// Tauri builds a `GtkApplicationWindow` whose sole child is a `GtkBox`
/// (`default_vbox`) holding the trusted shell WebView (and any menu bar). We
/// replace that direct child with a `GtkOverlay` whose main child is the
/// original `default_vbox` and whose overlay layer is a `GtkFixed` filling the
/// window. Browser WebViews are positioned inside that `GtkFixed`; the fixed
/// overlay is pass-through for events outside its children, so the shell
/// WebView, menus and titlebar keep their existing input behavior.
pub(super) fn ensure_window(
    inner: &Arc<PlatformInner>,
    app: &AppHandle,
    label: &str,
) -> Result<(), BrowserError> {
    let inner_arc = inner.clone();
    with_state(inner.id, |state| {
        if state.windows.contains_key(label) {
            return Ok(());
        }
        let window = app
            .get_webview_window(label)
            .ok_or_else(|| BrowserError::new(ErrorCode::Unavailable, false).detail("window"))?;
        let gtk_window = window
            .gtk_window()
            .map_err(|_| BrowserError::unavailable("window"))?;
        let default_vbox = window
            .default_vbox()
            .map_err(|_| BrowserError::unavailable("overlay"))?;
        let existing_overlay = gtk_window
            .children()
            .into_iter()
            .find_map(|child| child.downcast::<gtk::Overlay>().ok());
        let (overlay, fixed, default_vbox) = match existing_overlay {
            Some(overlay) => {
                let mut found_fixed = None;
                let mut found_vbox = None;
                for child in overlay.children() {
                    if found_fixed.is_none() {
                        found_fixed = child.clone().downcast::<gtk::Fixed>().ok();
                    }
                    if found_vbox.is_none() {
                        found_vbox = child.clone().downcast::<gtk::Box>().ok();
                    }
                }
                match (found_fixed, found_vbox) {
                    (Some(fixed), Some(vbox)) => (overlay, fixed, vbox),
                    _ => return Err(BrowserError::unavailable("overlay")),
                }
            }
            None => {
                gtk_window.remove(&default_vbox);
                let overlay = gtk::Overlay::new();
                overlay.set_hexpand(true);
                overlay.set_vexpand(true);
                overlay.add(&default_vbox);
                let fixed = gtk::Fixed::new();
                fixed.set_hexpand(true);
                fixed.set_vexpand(true);
                fixed.set_halign(gtk::Align::Fill);
                fixed.set_valign(gtk::Align::Fill);
                // Visibility of the fixed and its WebView children is managed
                // explicitly; `window.show_all()` must not reveal hidden tabs.
                fixed.set_no_show_all(true);
                overlay.add_overlay(&fixed);
                overlay.set_overlay_pass_through(&fixed, true);
                gtk_window.add(&overlay);
                overlay.show_all();
                fixed.show();
                (overlay, fixed, default_vbox)
            }
        };
        let shell_view = find_shell_webview(default_vbox.upcast_ref::<gtk::Widget>());
        let mapped = gtk_window.is_mapped();
        let entry = WindowEntry {
            gtk_window: gtk_window.clone(),
            overlay,
            fixed,
            default_vbox: default_vbox.clone(),
            shell_view,
            mapped,
            iconified: false,
            suppressed: false,
            active_tab: None,
            tabs: Vec::new(),
        };
        state.windows.insert(label.to_string(), entry);
        install_window_handlers(inner_arc, &gtk_window, label);
        apply_window_visibility(inner, state, label);
        Ok(())
    })
}

fn install_window_handlers(
    inner: Arc<PlatformInner>,
    gtk_window: &gtk::ApplicationWindow,
    label: &str,
) {
    // Destroy: drop our overlay/view references exactly once. Core also calls
    // `destroy_window` from its `Destroyed` handler; both paths are idempotent.
    let destroy_inner = inner.clone();
    let destroy_label = label.to_string();
    gtk_window.connect_destroy(move |_| {
        let removed = with_state(destroy_inner.id, |state| {
            state.forget_window(&destroy_inner, &destroy_label)
        });
        drop(removed);
    });

    // Minimize / withdraw: hide native page views while the window is not
    // visible so they cannot intercept clicks or keyboard input.
    let state_inner = inner.clone();
    let state_label = label.to_string();
    gtk_window.connect_window_state_event(move |_window, event| {
        let iconified = event
            .new_window_state()
            .contains(gtk::gdk::WindowState::ICONIFIED);
        let id = state_inner.id;
        with_state(id, |state| {
            if let Some(window) = state.windows.get_mut(&state_label) {
                window.iconified = iconified;
            }
            apply_window_visibility(&state_inner, state, &state_label);
        });
        glib::Propagation::Proceed
    });

    // Map/unmap covers hide/show, workspace switches and minimize variants.
    let map_inner = inner.clone();
    let map_label = label.to_string();
    gtk_window.connect_map(move |_| {
        let id = map_inner.id;
        with_state(id, |state| {
            if let Some(window) = state.windows.get_mut(&map_label) {
                window.mapped = true;
            }
            apply_window_visibility(&map_inner, state, &map_label);
        });
    });
    let unmap_inner = inner;
    let unmap_label = label.to_string();
    gtk_window.connect_unmap(move |_| {
        let id = unmap_inner.id;
        with_state(id, |state| {
            if let Some(window) = state.windows.get_mut(&unmap_label) {
                window.mapped = false;
            }
            apply_window_visibility(&unmap_inner, state, &unmap_label);
        });
    });
}

fn find_shell_webview(widget: &gtk::Widget) -> Option<WebView> {
    if let Some(view) = widget.downcast_ref::<WebView>() {
        return Some(view.clone());
    }
    if let Some(container) = widget.downcast_ref::<gtk::Container>() {
        for child in container.children() {
            if let Some(found) = find_shell_webview(&child) {
                return Some(found);
            }
        }
    }
    None
}

/// Offset of the trusted shell WebView's content origin inside the overlay, in
/// GTK logical pixels. Normally `(0, 0)`; a native menu bar (if any) packed
/// above the shell view in `default_vbox` is accounted for automatically.
fn shell_offset(window: &WindowEntry) -> (i32, i32) {
    window
        .shell_view
        .as_ref()
        .and_then(|shell| shell.translate_coordinates(&window.overlay, 0, 0))
        .unwrap_or((0, 0))
}

/// Apply the stored layout / visibility / active tab to every view in a
/// window. This is the single place that decides whether a native page widget
/// is shown, positioned or hidden.
pub(super) fn apply_window_visibility(inner: &Arc<PlatformInner>, state: &MainState, label: &str) {
    let Some(window) = state.windows.get(label) else {
        return;
    };
    let layout = inner
        .layouts
        .lock()
        .ok()
        .and_then(|layouts| layouts.get(label).cloned());
    let effective = if window.suppressed {
        None
    } else {
        effective_layout(layout.as_ref(), window.mapped, window.iconified)
    };
    let offset = shell_offset(window);
    let active = window.active_tab.clone();
    for tab in &window.tabs {
        let Some(entry) = state.views.get(tab) else {
            continue;
        };
        let Some((x, y, width, height)) = effective else {
            if entry.view.is_visible() {
                entry.view.hide();
            }
            continue;
        };
        if active.as_deref() == Some(tab.as_str()) && !entry.runtime().document_guard.quarantined()
        {
            let (px, py) = (x + offset.0, y + offset.1);
            entry.view.set_size_request(width, height);
            window.fixed.move_(&entry.view, px, py);
            if !entry.view.is_visible() {
                entry.view.show();
            }
        } else if entry.view.is_visible() {
            entry.view.hide();
        }
    }
}

/// Create the profile's isolated WebKit context on first use and connect the
/// download interception handler.
pub(super) fn ensure_context(inner: &Arc<PlatformInner>) -> Result<(), BrowserError> {
    let sites = SitePaths::for_profile(&inner.paths);
    with_state(inner.id, |state| {
        if state.context.is_some() {
            return Ok(());
        }
        let ephemeral = inner.paths.private_browser();
        let manager = if ephemeral {
            let m = WebsiteDataManager::new_ephemeral();
            if !m.is_ephemeral() {
                return Err(BrowserError::unavailable("private-store"));
            }
            m
        } else {
            sites.ensure()?;
            WebsiteDataManager::builder()
                .is_ephemeral(false)
                .base_data_directory(sites.data.to_string_lossy().to_string())
                .base_cache_directory(sites.cache.to_string_lossy().to_string())
                .build()
        };
        // WebKitGTK does not persist cookies unless the WebsiteDataManager's
        // CookieManager is given explicit persistent storage. Point it at a
        // private profile-scoped SQLite file under the isolated site dir
        // before the first request. A failure is reported through caps
        // (`persistent_sites: false` + limitation), never faked as success.
        if !ephemeral {
            match cookies::configure_cookie_persistence(&manager, &sites) {
                Ok(_) => inner.set_cookie_limitation(None),
                Err(_) => {
                    inner.set_cookie_limitation(Some("cookie-storage"));
                    tracing::warn!(
                        detail = "cookie-storage",
                        "Browser persistent cookie storage could not be configured; persistent login disabled"
                    );
                }
            }
        }
        // Disable WebKit's libsecret/org.freedesktop.secrets lookup: non-forwarder
        // auth challenges are cancelled, and the loopback forwarder supplies its
        // per-route in-memory token on `authenticate`. Querying Secret Service on
        // a 407 before emitting `authenticate` blocks WebKitNetworkProcess up to
        // the 120s D-Bus activation timeout when no Secret Service daemon owns
        // the current session bus.
        manager.set_persistent_credential_storage_enabled(false);
        let (route_key, proxy_url) = inner
            .download_route_snapshot()
            .ok_or_else(|| BrowserError::unavailable("route-unset"))?;
        apply_proxy_to_manager(&manager, proxy_url.as_deref());
        manager.set_tls_errors_policy(TLSErrorsPolicy::Fail);
        let context = WebContext::with_website_data_manager(&manager);
        context.set_sandbox_enabled(true);
        inner.security.context(&context, &manager);
        context.set_automation_allowed(false);
        context.set_spell_checking_enabled(false);
        super::view::connect_download_handler(&context, inner);
        state.context = Some(ContextState {
            context,
            manager,
            route_key,
        });
        Ok(())
    })
}

/// Configure WebKit's network proxy mode. Direct mode is an explicit `NoProxy`
/// so environment/system proxies are never consulted; explicit routes point at
/// the loopback forwarder with an empty ignore list (loopback targets also go
/// through the proxy).
pub(super) fn apply_proxy_to_manager(manager: &WebsiteDataManager, proxy_url: Option<&str>) {
    match proxy_url {
        Some(url) => {
            let mut settings = NetworkProxySettings::new(Some(url), &[]);
            manager.set_network_proxy_settings(NetworkProxyMode::Custom, Some(&mut settings));
        }
        None => {
            manager.set_network_proxy_settings(NetworkProxyMode::NoProxy, None);
        }
    }
}

/// Paths of the profile's isolated site-data directories (used by
/// `clear_site_data` when no WebKit context exists yet).
pub(super) fn site_paths(inner: &Arc<PlatformInner>) -> SitePaths {
    SitePaths::for_profile(&inner.paths)
}

/// Fail closed on the GTK main thread: point WebKit at the loopback sink,
/// stop every view and terminate its web process so timers, fetches and
/// WebSockets stop immediately. Idempotent; `set_proxy` clears the flag.
pub(super) fn block_network_on_main(inner: &Arc<PlatformInner>, sink_url: &str) {
    super::view::cancel_pending_downloads();
    let views: Vec<WebView> = with_state(inner.id, |state| {
        state.network_blocked = true;
        if let Some(context) = state.context.as_ref() {
            apply_proxy_to_manager(&context.manager, Some(sink_url));
        }
        state
            .views
            .values()
            .map(|entry| {
                entry.runtime_mut().document_guard.invalidate_download();
                entry.view.clone()
            })
            .collect()
    });
    for view in views {
        view.stop_loading();
        view.terminate_web_process();
    }
}

/// Clear cookies/local storage/IndexedDB/caches through WebKit. Must be called
/// on the GTK main thread; returns the callback channel receiver so the caller
/// can wait without blocking the main loop. `None` means no WebKit context was
/// created yet (nothing to clear; the isolated directory is removed instead).
pub(super) fn start_site_clear_on_main(
    inner: &Arc<PlatformInner>,
) -> Option<std::sync::mpsc::Receiver<bool>> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<bool>(1);
    with_state(inner.id, |state| {
        let Some(context) = state.context.as_ref() else {
            return None;
        };
        // Clear the in-memory jar and the persistent store through WebKit
        // while the manager is alive; never unlink its backing file here.
        cookies::clear_cookie_jar(&context.manager);
        let callback_tx = tx.clone();
        context.manager.clear(
            webkit2gtk::WebsiteDataTypes::ALL,
            glib::TimeSpan::from_seconds(0),
            Option::<&webkit2gtk::gio::Cancellable>::None,
            move |result| {
                let _ = callback_tx.send(result.is_ok());
            },
        );
        Some(rx)
    })
}

/// Drop the profile context once all views are gone so the site directory can
/// be deleted and a later view starts from a fresh network process.
pub(super) fn drop_context_if_idle(inner: &Arc<PlatformInner>) -> bool {
    with_state(inner.id, |state| {
        if state.views.is_empty() {
            state.context = None;
            inner.security.clear();
            true
        } else {
            false
        }
    })
}

/// Emit an unscoped event (engine-wide notices such as download evidence).
pub(super) fn emit_event(inner: &Arc<PlatformInner>, event: DriverEvent) {
    inner.emit(event);
}

/// Emit a callback stamped with the originating view's Core epoch.
pub(super) fn emit_view_event(inner: &Arc<PlatformInner>, view_epoch: u64, event: DriverEvent) {
    inner.emit_view(view_epoch, event);
}

/// Authentication handler for WebKit's `authenticate` signal.
///
/// The forwarder's 407 challenge uses [`AUTH_REALM`] and is answered with the
/// in-memory loopback token so the native page never sees a credential dialog
/// and other local processes cannot use the forwarder. All other HTTP
/// authentication (site Basic auth, upstream proxy 407) is cancelled and
/// reported as a denied permission; no native credential dialog is ever shown.
pub(super) fn handle_authenticate(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    view_epoch: u64,
    request: &webkit2gtk::AuthenticationRequest,
) -> bool {
    if request.is_for_proxy() {
        let realm = request
            .realm()
            .map(|realm| realm.to_string())
            .unwrap_or_default();
        if realm == AUTH_REALM {
            if let Some(token) = inner.proxy_token() {
                let credential = webkit2gtk::Credential::new(
                    &token.username,
                    &token.password,
                    webkit2gtk::CredentialPersistence::ForSession,
                );
                // The safe binding lacks `authenticate`; call the C API used by
                // the documented WebKitGTK proxy-auth flow.
                unsafe {
                    webkit2gtk::ffi::webkit_authentication_request_authenticate(
                        request.as_ptr() as *mut _,
                        credential.as_ptr(),
                    );
                }
                return true;
            }
        }
        request.cancel();
        emit_view_event(
            inner,
            view_epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab_id.to_string(),
                kind: "proxy-authentication".into(),
            },
        );
        return true;
    }
    request.cancel();
    emit_view_event(
        inner,
        view_epoch,
        DriverEvent::PermissionDenied {
            tab_id: tab_id.to_string(),
            kind: "authentication".into(),
        },
    );
    true
}

/// The main-thread entry point for `destroy_window`: remove the overlay and
/// restore `default_vbox` as the window's direct child. Returns removed view
/// entries to drop after the state borrow is released.
pub(super) fn remove_window_entry(
    inner: &Arc<PlatformInner>,
    label: &str,
) -> (Option<WindowEntry>, Vec<ViewEntry>) {
    let (window, views) = with_state(inner.id, |state| state.forget_window(inner, label));
    if let Some(window) = &window {
        if window.gtk_window.is_realized() {
            let _ = window.overlay.remove(&window.fixed);
            let _ = window.overlay.remove(&window.default_vbox);
            let _ = window.gtk_window.remove(&window.overlay);
            let _ = window.gtk_window.add(&window.default_vbox);
            window.default_vbox.show_all();
        }
    }
    (window, views)
}

/// Ensure `run_on_main` failures map to a safe error (helper for callers that
/// cannot use `?` directly in tests).
#[allow(dead_code)]
pub(super) fn unavailable(detail: &str) -> BrowserError {
    BrowserError::unavailable(detail)
}
