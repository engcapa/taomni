//! Main-thread WKWebView / data-store registry for the macOS adapter.
//!
//! AppKit/WebKit objects are `!Send` and main-thread only. Environments
//! (data stores) and views live in thread-local maps; driver methods are
//! marshalled to the main thread and callbacks run there.

use super::super::decide;
use super::super::navigation::{
    ActiveNavigation, NavigationGate, NavigationIdTable, NavigationRegistrationKind,
    ResponseExpectationTable, ViewOrigin,
};
use super::delegates::{DownloadDelegate, NavigationDelegate, UiDelegate};
use objc2::Message;
use objc2::rc::Retained;
use objc2_foundation::{
    NSError, NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration, NSString,
};
use objc2_web_kit::{WKNavigation, WKWebView, WKWebsiteDataStore};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_VIEW_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub(super) struct PendingNav {
    pub uri: String,
    pub method: String,
    pub user_gesture: bool,
}

pub(super) struct ViewRuntime {
    /// Monotonic logical view-instance id (never a raw native address).
    pub view_id: u64,
    pub crashed: bool,
    pub document_guard: crate::browser::driver::DocumentGuard,
    /// Core-issued view/navigation generation stamped on emitted events.
    pub view_epoch: u64,
    /// Admitted navigation identity bound to the current view epoch.
    pub navigation: NavigationGate,
    /// Logical navigation ids bound to retained native objects; bounded.
    pub navigation_ids: NavigationIdTable,
    pub navigation_objects: HashMap<u64, Retained<WKNavigation>>,
    /// Main-frame response policy expectations keyed by logical navigation id.
    pub response_expectations: ResponseExpectationTable,
    pub history: super::history::ViewHistory,
    /// Retained WKNavigation object matching `navigation.active_id()`.
    pub active_navigation: Option<Retained<WKNavigation>>,
    /// True while a native load call is in progress (synchronous callbacks are
    /// deferred until the returned WKNavigation can be bound).
    pub issuing: bool,
    /// Synchronous didStart callbacks observed while issuing, keyed by their
    /// actual WKNavigation identity so an old callback cannot be mistaken for
    /// the load whose returned navigation is being bound.
    pub deferred_starts: Vec<(u64, String)>,
    /// Synchronous failure callbacks observed while issuing, keyed by native
    /// navigation identity; only the returned/bound identity may be attributed.
    pub deferred_failures: Vec<(u64, Retained<NSError>)>,
    pub uri: String,
    pub zoom: f64,
    pub pending_nav: Option<PendingNav>,
    pub blocked_nav: bool,
    pub failed_load: bool,
    pub last_title: String,
    pub find_request: Option<std::rc::Rc<()>>,
}

impl ViewRuntime {
    pub fn new(zoom: f64, view_epoch: u64) -> Self {
        Self {
            view_id: NEXT_VIEW_ID.fetch_add(1, Ordering::SeqCst).max(1),
            crashed: false,
            document_guard: Default::default(),
            view_epoch,
            navigation: NavigationGate::new(view_epoch),
            navigation_ids: NavigationIdTable::default(),
            navigation_objects: HashMap::new(),
            response_expectations: ResponseExpectationTable::default(),
            history: Default::default(),
            active_navigation: None,
            issuing: false,
            deferred_starts: Vec::new(),
            deferred_failures: Vec::new(),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StartEmission {
    pub epoch: u64,
    pub url: String,
    pub method: Option<String>,
    pub user_gesture: bool,
}

pub(super) fn navigation_uri_key(raw: &str) -> String {
    decide::validate_target_url(raw).unwrap_or_else(|_| raw.trim().to_string())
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
    /// Register a genuinely new or currently-live native navigation object.
    /// Known retired objects and saturated tables are rejected: they are never
    /// re-registered under a fresh logical id as the current navigation.
    pub(super) fn register_navigation(&mut self, navigation: &WKNavigation) -> Option<u64> {
        let address = navigation as *const WKNavigation as usize as u64;
        let registration = self.runtime.navigation_ids.register(address);
        match registration.kind {
            NavigationRegistrationKind::New => {
                let id = registration.id?;
                self.runtime
                    .navigation_objects
                    .insert(id, navigation.retain());
                Some(id)
            }
            NavigationRegistrationKind::Existing => registration.id,
            NavigationRegistrationKind::Retired => None,
            NavigationRegistrationKind::Saturated => {
                self.runtime.navigation.saturate();
                None
            }
        }
    }

    /// During synchronous issue callbacks, a known old object's failure still
    /// needs its existing logical id for bookkeeping cleanup. Unknown objects
    /// may be registered only while capacity remains.
    pub(super) fn resolve_or_register_failure(&mut self, navigation: &WKNavigation) -> Option<u64> {
        let address = navigation as *const WKNavigation as usize as u64;
        if let Some(id) = self.runtime.navigation_ids.resolve(address) {
            return Some(id);
        }
        let registration = self.runtime.navigation_ids.register(address);
        match registration.kind {
            NavigationRegistrationKind::New => {
                let id = registration.id?;
                self.runtime
                    .navigation_objects
                    .insert(id, navigation.retain());
                Some(id)
            }
            NavigationRegistrationKind::Existing | NavigationRegistrationKind::Retired => {
                registration.id
            }
            NavigationRegistrationKind::Saturated => {
                self.runtime.navigation.saturate();
                None
            }
        }
    }

    pub(super) fn navigation_object_id(&self, navigation: &WKNavigation) -> Option<u64> {
        let address = navigation as *const WKNavigation as usize as u64;
        self.runtime.navigation_ids.resolve(address)
    }

    pub(super) fn ensure_response_expectation(&mut self, navigation_id: u64) {
        self.runtime.response_expectations.expect(ViewOrigin::new(
            self.runtime.view_id,
            self.runtime.view_epoch,
            Some(navigation_id),
        ));
    }

    fn retire_response_expectation(&mut self) {
        let active = self.runtime.navigation.active();
        let active_id = active.and_then(|item| item.id);
        let committed = active.is_some_and(|item| item.committed);
        self.runtime
            .response_expectations
            .retire(active_id, committed);
    }

    pub(super) fn supersede_view_epoch(&mut self, epoch: u64) {
        if epoch != self.runtime.view_epoch {
            self.runtime.history.clear_selection();
            if let Some(id) = self.runtime.navigation.active_id() {
                self.runtime.navigation_ids.retire(id);
            }
            self.retire_response_expectation();
            if self.runtime.navigation.supersede(epoch) {
                self.runtime.active_navigation = None;
            }
        }
        self.runtime.view_epoch = epoch;
    }

    pub(super) fn retire_active_navigation(&mut self) {
        self.runtime.history.clear_selection();
        if let Some(id) = self.runtime.navigation.active_id() {
            self.runtime.navigation_ids.retire(id);
        }
        self.retire_response_expectation();
        self.runtime.navigation.retire_active();
        self.runtime.active_navigation = None;
    }

    pub(super) fn can_issue_navigation(&self) -> bool {
        !self.runtime.navigation.is_saturated() && self.runtime.navigation_ids.can_register_new()
    }

    pub(super) fn begin_navigation_issue(
        &mut self,
        epoch: u64,
    ) -> Result<Option<ActiveNavigation>, ()> {
        if !self.can_issue_navigation() {
            return Err(());
        }
        if let Some(id) = self.runtime.navigation.active_id() {
            self.runtime.navigation_ids.retire(id);
        }
        self.retire_response_expectation();
        let previous = self.runtime.navigation.begin_issue_checked(epoch)?;
        self.runtime.history.clear_selection();
        self.runtime.issuing = true;
        self.runtime.deferred_starts.clear();
        self.runtime.deferred_failures.clear();
        Ok(previous)
    }

    pub(super) fn restore_navigation_issue(&mut self, epoch: u64, previous: ActiveNavigation) {
        let previous_id = previous.id;
        self.runtime.navigation.restore_issue(epoch, previous);
        if let Some(id) = previous_id {
            self.runtime.navigation_ids.unretire(id);
            if self.runtime.navigation.active_id() == Some(id) {
                self.runtime.response_expectations.finish_navigation(id);
                self.ensure_response_expectation(id);
            }
        }
    }

    pub(super) fn navigation_matches(&self, navigation: &WKNavigation) -> bool {
        self.navigation_object_id(navigation)
            .is_some_and(|id| self.runtime.navigation.active_id() == Some(id))
    }

    pub(super) fn retain_active_navigation(&mut self, navigation: &WKNavigation) {
        self.runtime.active_navigation = Some(navigation.retain());
    }

    /// Admit a native `didStartProvisionalNavigation` through the gate,
    /// consume its pending request metadata and return a valid LoadStarted
    /// emission. Stale/unknown identities return None without touching state.
    pub(super) fn admit_started_navigation(
        &mut self,
        navigation: &WKNavigation,
        fallback_url: &str,
    ) -> Option<StartEmission> {
        let epoch = self.runtime.view_epoch;
        let id = self.register_navigation(navigation)?;
        if let Some(old_id) = self.runtime.navigation.active_id() {
            if old_id != id
                && self
                    .runtime
                    .navigation
                    .active()
                    .is_some_and(|active| active.committed)
            {
                self.runtime.navigation_ids.retire(old_id);
            }
        }
        let pending = self.runtime.pending_nav.clone();
        let uri = pending
            .as_ref()
            .map(|nav| nav.uri.clone())
            .unwrap_or_else(|| fallback_url.to_string());
        let key = navigation_uri_key(&uri);
        if !self.runtime.navigation.admit_start(epoch, id, Some(key)) {
            self.runtime.navigation_ids.retire(id);
            return None;
        }
        self.retain_active_navigation(navigation);
        let pending = self.runtime.pending_nav.take();
        self.runtime.find_request = None;
        self.runtime.failed_load = false;
        let url = pending
            .as_ref()
            .map(|nav| nav.uri.clone())
            .unwrap_or_else(|| fallback_url.to_string());
        let method = pending
            .as_ref()
            .map(|nav| nav.method.clone())
            .filter(|method| !method.is_empty());
        let user_gesture = pending
            .as_ref()
            .map(|nav| nav.user_gesture)
            .unwrap_or(false);
        let valid = decide::validate_target_url(&url).ok()?;
        self.runtime.history.started(id, &valid, method.as_deref());
        self.ensure_response_expectation(id);
        self.runtime.document_guard.begin_web();
        Some(StartEmission {
            epoch,
            url: valid,
            method,
            user_gesture,
        })
    }

    /// Cancel a provisional (uncommitted) active navigation after a policy
    /// rejection: retire its identity and clear its response expectation so a
    /// later unrelated ID-bearing callback cannot forge a terminal event.
    pub(super) fn cancel_provisional_navigation(&mut self) {
        self.runtime.history.clear_selection();
        let active = self.runtime.navigation.active();
        let Some(active) = active.filter(|active| !active.committed) else {
            return;
        };
        let id = active.id;
        if let Some(id) = id {
            self.runtime.navigation_ids.retire(id);
        }
        self.runtime.navigation.retire_active();
        self.runtime.active_navigation = None;
        if let Some(id) = id {
            self.runtime.response_expectations.finish_navigation(id);
        }
    }

    pub(super) fn committed_origin(&self) -> Option<ViewOrigin> {
        let epoch = self.runtime.view_epoch;
        let (epoch, navigation_id) = self.runtime.navigation.committed_document_identity(epoch)?;
        Some(ViewOrigin::new(
            self.runtime.view_id,
            epoch,
            Some(navigation_id),
        ))
    }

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
        super::downloads::forget_tab(&self.tab_id);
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
    pub proxy_object: Option<Retained<objc2::runtime::NSObject>>,
    pub persistent: bool,
    pub identifier: Option<[u8; 16]>,
    pub route_key: String,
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

pub(super) fn store_mark_proxy(
    driver_id: u64,
    route_key: String,
    proxy_object: Option<Retained<objc2::runtime::NSObject>>,
) {
    STORES.with(|stores| {
        if let Some(info) = stores.borrow_mut().get_mut(&driver_id) {
            info.route_key = route_key;
            info.proxy_object = proxy_object;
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
