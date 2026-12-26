//! Main-thread view/environment registry for the Windows WebView2 adapter.
//!
//! COM objects are `!Send`: environments and views live in thread-local maps
//! owned by the UI thread. Driver methods marshal to that thread (`mod.rs`),
//! and callbacks run on it, so every access is a short `RefCell` borrow that
//! never crosses a callback boundary.

use super::super::decide::WindowLayout;
use super::super::navigation::NavigationGate;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Environment, ICoreWebView2Find,
};
use windows::Win32::Foundation::HWND;

static NEXT_VIEW_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub(super) struct PendingNav {
    pub uri: String,
    pub method: Option<String>,
    pub user_gesture: bool,
    pub is_redirect: bool,
}

pub(super) struct ViewRuntime {
    /// Monotonic logical view-instance identity (never a raw COM address).
    pub view_id: u64,
    pub crashed: bool,
    pub document_guard: crate::browser::driver::DocumentGuard,
    /// Core-issued generation for the current view/navigation request.
    pub view_epoch: u64,
    /// Admitted native navigation identity bound to the current view epoch.
    pub navigation: NavigationGate,
    pub document: u64,
    /// Only the fresh popup controller's first top-level document can supply
    /// its original method. Never infer it from another request in the tab.
    pub popup_document: Option<String>,
    pub popup_times: std::collections::VecDeque<std::time::Instant>,
    pub uri: String,
    pub zoom: f64,
    pub pending_nav: Option<PendingNav>,
    pub failed_load: bool,
    pub pending_relay_failure: Option<u64>,
    pub last_title: String,
    pub blocked_nav: bool,
}

impl ViewRuntime {
    pub fn supersede_view_epoch(&mut self, view_epoch: u64) {
        self.navigation.supersede(view_epoch);
        self.view_epoch = view_epoch;
    }

    pub fn new(zoom: f64, view_epoch: u64) -> Self {
        Self {
            view_id: NEXT_VIEW_ID.fetch_add(1, Ordering::SeqCst).max(1),
            crashed: false,
            document_guard: Default::default(),
            view_epoch,
            navigation: NavigationGate::new(view_epoch),
            document: 0,
            popup_document: None,
            popup_times: Default::default(),
            uri: String::new(),
            zoom,
            pending_nav: None,
            failed_load: false,
            pending_relay_failure: None,
            last_title: String::new(),
            blocked_nav: false,
        }
    }
}

pub(super) struct FindState {
    pub find: ICoreWebView2Find,
    pub query: String,
}

pub(super) struct ViewEntry {
    pub tab_id: String,
    pub window_label: String,
    pub parent: HWND,
    pub container: HWND,
    pub controller: ICoreWebView2Controller,
    pub webview: ICoreWebView2,
    pub runtime: ViewRuntime,
    pub find: Option<FindState>,
}

pub(super) struct EnvEntry {
    pub env: ICoreWebView2Environment,
    pub key: String,
}

/// Stored window layout record (thread-safe; read by the UI thread only when
/// applying visibility, written by `set_window_layout` from any thread).
pub(super) fn layout_for(
    layouts: &std::sync::Mutex<HashMap<String, WindowLayout>>,
    label: &str,
) -> Option<WindowLayout> {
    layouts.lock().ok().and_then(|map| map.get(label).cloned())
}

thread_local! {
    static ENVS: RefCell<HashMap<u64, EnvEntry>> = RefCell::new(HashMap::new());
    static VIEWS: RefCell<HashMap<(u64, String), ViewEntry>> = RefCell::new(HashMap::new());
}

pub(super) fn env_get(driver_id: u64) -> Option<(ICoreWebView2Environment, String)> {
    ENVS.with(|envs| {
        envs.borrow()
            .get(&driver_id)
            .map(|entry| (entry.env.clone(), entry.key.clone()))
    })
}

pub(super) fn env_set(driver_id: u64, env: ICoreWebView2Environment, key: String) {
    ENVS.with(|envs| {
        envs.borrow_mut().insert(driver_id, EnvEntry { env, key });
    });
}

pub(super) fn drop_env(driver_id: u64) {
    // Release COM after the registry borrow is over; release can re-enter the UI.
    let environment = ENVS.with(|envs| envs.borrow_mut().remove(&driver_id));
    drop(environment);
}

pub(super) fn insert_view(driver_id: u64, entry: ViewEntry) {
    VIEWS.with(|views| {
        views
            .borrow_mut()
            .insert((driver_id, entry.tab_id.clone()), entry);
    });
}

pub(super) fn remove_view(driver_id: u64, tab_id: &str) -> Option<ViewEntry> {
    VIEWS.with(|views| views.borrow_mut().remove(&(driver_id, tab_id.to_string())))
}

pub(super) fn with_view<R>(
    driver_id: u64,
    tab_id: &str,
    f: impl FnOnce(&mut ViewEntry) -> R,
) -> Option<R> {
    VIEWS.with(|views| {
        views
            .borrow_mut()
            .get_mut(&(driver_id, tab_id.to_string()))
            .map(f)
    })
}

pub(super) fn view_tabs(driver_id: u64) -> Vec<String> {
    VIEWS.with(|views| {
        views
            .borrow()
            .keys()
            .filter(|(id, _)| *id == driver_id)
            .map(|(_, tab)| tab.clone())
            .collect()
    })
}

pub(super) fn window_tabs(driver_id: u64, window_label: &str) -> Vec<String> {
    VIEWS.with(|views| {
        views
            .borrow()
            .iter()
            .filter(|((id, _), entry)| *id == driver_id && entry.window_label == window_label)
            .map(|(_, entry)| entry.tab_id.clone())
            .collect()
    })
}

pub(super) fn first_webview(driver_id: u64) -> Option<ICoreWebView2> {
    VIEWS.with(|views| {
        views
            .borrow()
            .iter()
            .find(|((id, _), _)| *id == driver_id)
            .map(|(_, entry)| entry.webview.clone())
    })
}

pub(super) fn is_our_container(hwnd: HWND) -> bool {
    VIEWS.with(|views| views.borrow().values().any(|entry| entry.container == hwnd))
}

/// Remove and return every view belonging to a window (in stable tab order).
pub(super) fn take_window_views(driver_id: u64, window_label: &str) -> Vec<ViewEntry> {
    VIEWS.with(|views| {
        let mut map = views.borrow_mut();
        let keys: Vec<(u64, String)> = map
            .iter()
            .filter(|((id, _), entry)| *id == driver_id && entry.window_label == window_label)
            .map(|(key, _)| key.clone())
            .collect();
        let mut removed = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(entry) = map.remove(&key) {
                removed.push(entry);
            }
        }
        removed
    })
}

/// Remove current view identities before any Stop/Close callback can re-enter.
/// The caller releases this driver's separate environment after all controllers.
pub(super) fn drain_views(driver_id: u64) -> Vec<ViewEntry> {
    VIEWS.with(|views| {
        let mut map = views.borrow_mut();
        let keys: Vec<(u64, String)> = map
            .keys()
            .filter(|(id, _)| *id == driver_id)
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|key| map.remove(&key))
            .collect()
    })
}
