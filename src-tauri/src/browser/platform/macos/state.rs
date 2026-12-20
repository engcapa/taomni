//! Main-thread WKWebView / data-store registry for the macOS adapter.
//!
//! AppKit/WebKit objects are `!Send` and main-thread only. Environments
//! (data stores) and views live in thread-local maps; driver methods are
//! marshalled to the main thread and callbacks run there.

use super::delegates::{DownloadDelegate, NavigationDelegate, UiDelegate};
use objc2::rc::Retained;
use objc2_foundation::{
    NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration, NSString,
};
use objc2_web_kit::{WKWebView, WKWebsiteDataStore};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub(super) struct PendingNav {
    pub uri: String,
    pub method: String,
    pub user_gesture: bool,
}

pub(super) struct ViewRuntime {
    pub crashed: bool,
    pub document_guard: crate::browser::driver::DocumentGuard,
    pub uri: String,
    pub zoom: f64,
    pub pending_nav: Option<PendingNav>,
    pub blocked_nav: bool,
    pub failed_load: bool,
    pub last_title: String,
    pub find_request: Option<std::rc::Rc<()>>,
}

impl ViewRuntime {
    pub fn new(zoom: f64) -> Self {
        Self {
            crashed: false,
            document_guard: Default::default(),
            uri: String::new(),
            zoom,
            pending_nav: None,
            blocked_nav: false,
            failed_load: false,
            last_title: String::new(),
            find_request: None,
        }
    }
}

pub(super) struct ViewEntry {
    pub tab_id: String,
    pub window_label: String,
    /// Raw pointer to the owning Tauri window's content `NSView` (not owned).
    pub parent: usize,
    pub webview: Retained<WKWebView>,
    pub navigation_delegate: Retained<NavigationDelegate>,
    pub ui_delegate: Retained<UiDelegate>,
    pub download_delegate: Retained<DownloadDelegate>,
    pub runtime: ViewRuntime,
}

const PAGE_KEYS: [&str; 2] = ["title", "URL"];

impl ViewEntry {
    pub fn observe_page(&self) {
        for key in PAGE_KEYS {
            // The entry owns both objects until Drop unregisters this delegate.
            unsafe {
                self.webview.addObserver_forKeyPath_options_context(
                    &self.navigation_delegate,
                    &NSString::from_str(key),
                    NSKeyValueObservingOptions::empty(),
                    std::ptr::null_mut(),
                );
            }
        }
    }
}

impl Drop for ViewEntry {
    fn drop(&mut self) {
        for key in PAGE_KEYS {
            unsafe {
                self.webview
                    .removeObserver_forKeyPath(&self.navigation_delegate, &NSString::from_str(key));
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct StoreInfo {
    pub store: Retained<WKWebsiteDataStore>,
    pub persistent: bool,
    pub identifier: Option<[u8; 16]>,
    pub proxy_applied: Option<String>,
}

thread_local! {
    static STORES: RefCell<HashMap<u64, StoreInfo>> = RefCell::new(HashMap::new());
    static VIEWS: RefCell<HashMap<(u64, String), ViewEntry>> = RefCell::new(HashMap::new());
}

pub(super) fn store_get(driver_id: u64) -> Option<StoreInfo> {
    STORES.with(|stores| stores.borrow().get(&driver_id).cloned())
}

pub(super) fn store_set(driver_id: u64, info: StoreInfo) {
    STORES.with(|stores| {
        stores.borrow_mut().insert(driver_id, info);
    });
}

pub(super) fn store_mark_proxy(driver_id: u64, proxy_applied: Option<String>) {
    STORES.with(|stores| {
        if let Some(info) = stores.borrow_mut().get_mut(&driver_id) {
            info.proxy_applied = proxy_applied;
        }
    });
}

pub(super) fn store_remove(driver_id: u64) -> Option<StoreInfo> {
    STORES.with(|stores| stores.borrow_mut().remove(&driver_id))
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

pub(super) fn take_window_views(driver_id: u64, window_label: &str) -> Vec<ViewEntry> {
    VIEWS.with(|views| {
        let mut map = views.borrow_mut();
        let keys: Vec<(u64, String)> = map
            .iter()
            .filter(|((id, _), entry)| *id == driver_id && entry.window_label == window_label)
            .map(|(key, _)| key.clone())
            .collect();
        keys.into_iter()
            .filter_map(|key| map.remove(&key))
            .collect()
    })
}

pub(super) fn drain_driver(driver_id: u64) -> Vec<ViewEntry> {
    let removed = VIEWS.with(|views| {
        let mut map = views.borrow_mut();
        let keys: Vec<(u64, String)> = map
            .keys()
            .filter(|(id, _)| *id == driver_id)
            .cloned()
            .collect();
        keys.into_iter()
            .filter_map(|key| map.remove(&key))
            .collect()
    });
    let _ = store_remove(driver_id);
    removed
}
