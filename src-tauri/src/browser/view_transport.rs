//! Native view transport seam for close/transfer coordination (R02/R05).
//!
//! Core's close guard and cross-window transfer always talk to a
//! [`ViewTransport`]. Production uses [`DriverTransport`] over the native
//! driver; headless unit tests use [`HeadlessTransport`] (no native views) and
//! guard/transfer tests install an observable [`MockTransport`] keyed by the
//! live service so they can assert which view subset reaches `move_views`,
//! destructive `destroy_view` calls, rollback visibility restoration and leave
//! protection without WebKit or a Tauri app.

use super::driver::Driver;
use super::model::{BrowserError, BrowserRect};
use super::service::{BrowserService, Inner};
#[cfg(test)]
use std::collections::HashSet;
use std::sync::{Arc, Weak};
#[cfg(test)]
use std::sync::{LazyLock, Mutex};

/// One page reported by the engine as blocking a destructive leave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeaveItem {
    pub tab_id: String,
    /// Safe source label (scheme + host only); never a path or query string.
    pub source: String,
}

/// Explicit tri-state leave probe result (review S02).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaveProbeState {
    /// Every loaded page was verified and none blocks the destructive action.
    Allowed,
    /// One or more loaded pages reported an active leave guard.
    NeedsConfirm,
    /// At least one loaded page could not be verified (unsupported platform,
    /// timeout, missing/replaced view, navigation in flight). Callers must ask
    /// for an explicit impact confirmation; never treat this as allowed.
    Unknown,
}

impl LeaveProbeState {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::NeedsConfirm => "needs-confirm",
            Self::Unknown => "unknown",
        }
    }
}

/// Outcome of a non-destructive leave probe. `items` are the pages requiring
/// explicit confirmation; `unknown_ids` are loaded tab ids a transport could
/// not verify (Core maps them to sanitized `LeaveItem`s). `supported == false`
/// means the platform has no reliable native probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeaveProbe {
    pub state: LeaveProbeState,
    pub items: Vec<LeaveItem>,
    pub unknown_ids: Vec<String>,
    pub supported: bool,
}

impl LeaveProbe {
    pub(crate) fn allowed(supported: bool) -> Self {
        Self {
            state: LeaveProbeState::Allowed,
            items: Vec::new(),
            unknown_ids: Vec::new(),
            supported,
        }
    }
}

/// Native view operations needed outside the per-pane driver paths.
pub(crate) trait ViewTransport: Send + Sync {
    /// True when a native engine owns views for this service. Headless tests
    /// have no engine and transfer logical tab state only.
    fn engine_present(&self) -> bool;
    /// Whether existing native views can be reparented live.
    fn live_move(&self) -> bool;
    /// Move existing native views to `target_window`. Must validate every id
    /// before mutating so a failure leaves all views in place.
    fn move_views(
        &self,
        tab_ids: &[String],
        target_window: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError>;
    /// Destroy one native view (idempotent).
    fn destroy_view(&self, tab_id: &str);
    /// Atomically destroy only the currently rejected native view/navigation.
    fn destroy_rejected_view(&self, tab_id: &str, token: u64) -> Result<bool, BrowserError>;
    /// Record/apply a window's page rectangle.
    fn set_window_layout(&self, window: &str, rect: BrowserRect, visible: bool);
    /// Show only `tab_id` in `window` (other views hidden).
    fn show_tab(&self, window: &str, tab_id: &str);
    /// Hide all native views in `window`.
    fn hide_window_views(&self, window: &str);
    /// Non-destructive beforeunload/leave probe for the given tabs.
    fn probe_leave(&self, tab_ids: &[String]) -> LeaveProbe;
    /// Driver-held view ids for the queried tabs when the platform can report
    /// them; `None` means Core falls back to `view_ready` plus atomic
    /// `move_views` validation.
    fn held_views(&self, _tab_ids: &[String]) -> Option<Vec<String>> {
        None
    }
}

/// Production transport over the native driver, used when `Inner::driver` is
/// attached.
pub(crate) struct DriverTransport {
    driver: Arc<Driver>,
}

impl ViewTransport for DriverTransport {
    fn engine_present(&self) -> bool {
        true
    }

    fn live_move(&self) -> bool {
        self.driver.caps().live_move
    }

    fn move_views(
        &self,
        tab_ids: &[String],
        target_window: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError> {
        self.driver
            .move_views(tab_ids, target_window, rect, visible)
    }

    fn destroy_view(&self, tab_id: &str) {
        self.driver.destroy_view(tab_id);
    }

    fn destroy_rejected_view(&self, tab_id: &str, token: u64) -> Result<bool, BrowserError> {
        self.driver.destroy_rejected_view(tab_id, token)
    }

    fn set_window_layout(&self, window: &str, rect: BrowserRect, visible: bool) {
        let _ = self.driver.set_window_layout(window, rect, visible);
    }

    fn show_tab(&self, window: &str, tab_id: &str) {
        let _ = self.driver.show_tab(window, tab_id);
    }

    fn hide_window_views(&self, window: &str) {
        let _ = self.driver.hide_window_views(window);
    }

    fn probe_leave(&self, tab_ids: &[String]) -> LeaveProbe {
        match self.driver.probe_leave_outcome(tab_ids) {
            Ok(super::driver::LeaveProbeOutcome::Allowed) => LeaveProbe::allowed(true),
            Ok(super::driver::LeaveProbeOutcome::NeedsConfirm(items)) => LeaveProbe {
                state: LeaveProbeState::NeedsConfirm,
                items: items
                    .into_iter()
                    .map(|item| LeaveItem {
                        tab_id: item.tab_id,
                        source: item.source,
                    })
                    .collect(),
                unknown_ids: Vec::new(),
                supported: true,
            },
            Ok(super::driver::LeaveProbeOutcome::Unknown { tab_ids }) => LeaveProbe {
                state: LeaveProbeState::Unknown,
                items: Vec::new(),
                unknown_ids: tab_ids,
                supported: false,
            },
            // Probe unavailable (no display/app, timeout or missing view): every
            // queried loaded page is unknown, never silently allowed.
            Err(_) => LeaveProbe {
                state: LeaveProbeState::Unknown,
                items: Vec::new(),
                unknown_ids: tab_ids.to_vec(),
                supported: false,
            },
        }
    }

    fn held_views(&self, tab_ids: &[String]) -> Option<Vec<String>> {
        match self.driver.held_views(tab_ids) {
            Ok(ids) => Some(ids),
            Err(_) => None,
        }
    }
}

/// Headless transport: no native engine, logical tab moves only.
pub(crate) struct HeadlessTransport;

impl ViewTransport for HeadlessTransport {
    fn engine_present(&self) -> bool {
        false
    }

    fn live_move(&self) -> bool {
        true
    }

    fn move_views(
        &self,
        _tab_ids: &[String],
        _target_window: &str,
        _rect: BrowserRect,
        _visible: bool,
    ) -> Result<(), BrowserError> {
        Ok(())
    }

    fn destroy_view(&self, _tab_id: &str) {}

    fn destroy_rejected_view(&self, _tab_id: &str, _token: u64) -> Result<bool, BrowserError> {
        Ok(false)
    }

    fn set_window_layout(&self, _window: &str, _rect: BrowserRect, _visible: bool) {}

    fn show_tab(&self, _window: &str, _tab_id: &str) {}

    fn hide_window_views(&self, _window: &str) {}

    fn probe_leave(&self, _tab_ids: &[String]) -> LeaveProbe {
        LeaveProbe::allowed(true)
    }

    fn held_views(&self, _tab_ids: &[String]) -> Option<Vec<String>> {
        Some(Vec::new())
    }
}

#[cfg(test)]
mod mock {
    use super::*;
    use crate::browser::model::ErrorCode;

    /// Observable transport call made by Core.
    #[derive(Debug, Clone, PartialEq)]
    pub(crate) enum TransportCall {
        MoveViews {
            tab_ids: Vec<String>,
            target: String,
            visible: bool,
        },
        DestroyView(String),
        SetLayout {
            window: String,
            visible: bool,
        },
        ShowTab {
            window: String,
            tab_id: String,
        },
        HideWindow(String),
        ProbeLeave {
            tab_ids: Vec<String>,
        },
    }

    /// Deterministic driver stand-in for R02/R05 guard tests.
    pub(crate) struct MockTransport {
        pub engine: bool,
        pub live: bool,
        pub calls: Mutex<Vec<TransportCall>>,
        /// Views the fake driver currently holds.
        pub held: Mutex<HashSet<String>>,
        pub rejected: Mutex<std::collections::HashMap<String, u64>>,
        /// Whether `held_views` reports the held set (simulates a driver that
        /// can enumerate views). When false, Core falls back to view_ready.
        pub report_held: Mutex<bool>,
        /// Injected failure for the next `move_views` call.
        pub move_error: Mutex<Option<BrowserError>>,
        /// Injected failure for the next token-matched rejected-view destroy
        /// (simulates a UI-thread dispatch timeout leaving the view in place).
        pub destroy_error: Mutex<Option<BrowserError>>,
        pub leave_supported: Mutex<bool>,
        pub leave_blocked: Mutex<Vec<LeaveItem>>,
        /// Loaded tabs the fake driver could not verify (timeout/missing view).
        pub leave_unknown: Mutex<Vec<LeaveItem>>,
    }

    impl MockTransport {
        pub(crate) fn new(live: bool) -> Arc<Self> {
            Arc::new(Self {
                engine: true,
                live,
                calls: Mutex::new(Vec::new()),
                held: Mutex::new(HashSet::new()),
                rejected: Mutex::new(std::collections::HashMap::new()),
                report_held: Mutex::new(true),
                move_error: Mutex::new(None),
                destroy_error: Mutex::new(None),
                leave_supported: Mutex::new(true),
                leave_blocked: Mutex::new(Vec::new()),
                leave_unknown: Mutex::new(Vec::new()),
            })
        }

        pub(crate) fn hold(&self, tab_ids: &[&str]) {
            let mut held = self.held.lock().unwrap();
            for id in tab_ids {
                held.insert((*id).to_string());
            }
        }

        pub(crate) fn fail_next_move(&self, detail: &str) {
            *self.move_error.lock().unwrap() =
                Some(BrowserError::new(ErrorCode::Unavailable, true).detail(detail));
        }

        pub(crate) fn fail_next_destroy(&self, detail: &str) {
            *self.destroy_error.lock().unwrap() =
                Some(BrowserError::new(ErrorCode::Unavailable, true).detail(detail));
        }

        pub(crate) fn block_leave(&self, tab_id: &str, source: &str) {
            self.leave_blocked.lock().unwrap().push(LeaveItem {
                tab_id: tab_id.to_string(),
                source: source.to_string(),
            });
        }

        pub(crate) fn unknown_leave(&self, tab_id: &str, source: &str) {
            self.leave_unknown.lock().unwrap().push(LeaveItem {
                tab_id: tab_id.to_string(),
                source: source.to_string(),
            });
        }

        pub(crate) fn calls(&self) -> Vec<TransportCall> {
            self.calls.lock().unwrap().clone()
        }

        pub(crate) fn clear_calls(&self) {
            self.calls.lock().unwrap().clear();
        }

        fn record(&self, call: TransportCall) {
            self.calls.lock().unwrap().push(call);
        }
    }

    impl ViewTransport for MockTransport {
        fn engine_present(&self) -> bool {
            self.engine
        }

        fn live_move(&self) -> bool {
            self.live
        }

        fn move_views(
            &self,
            tab_ids: &[String],
            target_window: &str,
            _rect: BrowserRect,
            visible: bool,
        ) -> Result<(), BrowserError> {
            self.record(TransportCall::MoveViews {
                tab_ids: tab_ids.to_vec(),
                target: target_window.to_string(),
                visible,
            });
            if let Some(error) = self.move_error.lock().unwrap().take() {
                return Err(error);
            }
            let mut held = self.held.lock().unwrap();
            for id in tab_ids {
                if !held.contains(id) {
                    return Err(BrowserError::unavailable("tab-not-found"));
                }
            }
            Ok(())
        }

        fn destroy_view(&self, tab_id: &str) {
            self.record(TransportCall::DestroyView(tab_id.to_string()));
            self.held.lock().unwrap().remove(tab_id);
            self.rejected.lock().unwrap().remove(tab_id);
        }

        fn destroy_rejected_view(&self, tab_id: &str, token: u64) -> Result<bool, BrowserError> {
            if self.rejected.lock().unwrap().get(tab_id).copied() != Some(token) {
                return Ok(false);
            }
            if let Some(error) = self.destroy_error.lock().unwrap().take() {
                return Err(error);
            }
            self.destroy_view(tab_id);
            Ok(true)
        }

        fn set_window_layout(&self, window: &str, _rect: BrowserRect, visible: bool) {
            self.record(TransportCall::SetLayout {
                window: window.to_string(),
                visible,
            });
        }

        fn show_tab(&self, window: &str, tab_id: &str) {
            self.record(TransportCall::ShowTab {
                window: window.to_string(),
                tab_id: tab_id.to_string(),
            });
        }

        fn hide_window_views(&self, window: &str) {
            self.record(TransportCall::HideWindow(window.to_string()));
        }

        fn probe_leave(&self, tab_ids: &[String]) -> LeaveProbe {
            self.record(TransportCall::ProbeLeave {
                tab_ids: tab_ids.to_vec(),
            });
            let supported = *self.leave_supported.lock().unwrap();
            if !supported {
                return LeaveProbe {
                    state: LeaveProbeState::Unknown,
                    items: Vec::new(),
                    unknown_ids: tab_ids.to_vec(),
                    supported: false,
                };
            }
            let blocked: Vec<LeaveItem> = self
                .leave_blocked
                .lock()
                .unwrap()
                .iter()
                .filter(|item| tab_ids.iter().any(|id| id == &item.tab_id))
                .cloned()
                .collect();
            let unknown: Vec<LeaveItem> = self
                .leave_unknown
                .lock()
                .unwrap()
                .iter()
                .filter(|item| tab_ids.iter().any(|id| id == &item.tab_id))
                .cloned()
                .collect();
            if !unknown.is_empty() {
                let mut items = blocked;
                items.extend(unknown.iter().cloned());
                return LeaveProbe {
                    state: LeaveProbeState::Unknown,
                    items,
                    unknown_ids: unknown.into_iter().map(|item| item.tab_id).collect(),
                    supported: true,
                };
            }
            if blocked.is_empty() {
                LeaveProbe::allowed(true)
            } else {
                LeaveProbe {
                    state: LeaveProbeState::NeedsConfirm,
                    items: blocked,
                    unknown_ids: Vec::new(),
                    supported: true,
                }
            }
        }

        fn held_views(&self, tab_ids: &[String]) -> Option<Vec<String>> {
            if !*self.report_held.lock().unwrap() {
                return None;
            }
            let held = self.held.lock().unwrap();
            Some(
                tab_ids
                    .iter()
                    .filter(|id| held.contains(*id))
                    .cloned()
                    .collect(),
            )
        }
    }
}

#[cfg(test)]
pub(crate) use mock::{MockTransport, TransportCall};

struct Installed {
    owner: Weak<BrowserService>,
    transport: Arc<dyn ViewTransport>,
}

#[cfg(test)]
static TEST_TRANSPORTS: LazyLock<Mutex<Vec<Installed>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// Install an observable transport for one live service in tests.
#[cfg(test)]
pub(crate) fn install_test_transport(
    service: &Arc<BrowserService>,
    transport: Arc<dyn ViewTransport>,
) {
    let ptr = Arc::as_ptr(service) as usize;
    let mut installed = TEST_TRANSPORTS.lock().unwrap_or_else(|e| e.into_inner());
    installed.retain(|entry| entry.owner.upgrade().is_some());
    installed.retain(|entry| entry.owner.as_ptr() as usize != ptr);
    installed.push(Installed {
        owner: Arc::downgrade(service),
        transport,
    });
}

/// Resolve the transport for one service operation. Tests that installed a
/// mock win over the headless/driver defaults.
pub(crate) fn view_transport(
    service: &Arc<BrowserService>,
    driver: Option<Arc<Driver>>,
) -> Arc<dyn ViewTransport> {
    #[cfg(test)]
    {
        let ptr = Arc::as_ptr(service) as usize;
        let mut installed = TEST_TRANSPORTS.lock().unwrap_or_else(|e| e.into_inner());
        installed.retain(|entry| entry.owner.upgrade().is_some());
        if let Some(entry) = installed
            .iter()
            .find(|entry| entry.owner.as_ptr() as usize == ptr)
        {
            return Arc::clone(&entry.transport);
        }
    }
    #[cfg(not(test))]
    let _ = service;
    match driver {
        Some(driver) => Arc::new(DriverTransport { driver }),
        None => Arc::new(HeadlessTransport),
    }
}

/// Resolve the transport from an `Inner` snapshot (driver is cloned out so the
/// state lock stays uncontended during driver calls).
pub(crate) fn inner_transport(
    service: &Arc<BrowserService>,
    inner: &Inner,
) -> Arc<dyn ViewTransport> {
    view_transport(service, inner.driver.clone())
}

/// Sync the visible native view for a group through the transport (mirrors
/// `session_tab_support::sync_visible_tab`, but observable by test transports).
pub(crate) fn sync_visible(
    transport: &dyn ViewTransport,
    inner: &Inner,
    window: &str,
    group_id: &str,
    active_id: Option<&str>,
) {
    if !transport.engine_present() {
        return;
    }
    let Some(group) = inner.session.group(group_id) else {
        return;
    };
    let visible = group
        .layout
        .as_ref()
        .is_some_and(|layout| layout.visible && !layout.rect.is_empty());
    if !visible {
        return;
    }
    let active = active_id
        .and_then(|id| group.tabs.iter().find(|tab| tab.id == id))
        .or_else(|| group.active_tab());
    let show = active.filter(|tab| {
        tab.kind == super::model::TabKind::Web
            && tab.view_ready
            && !matches!(
                tab.phase,
                super::model::TabPhase::Failed | super::model::TabPhase::Crashed
            )
    });
    match show {
        Some(tab) => transport.show_tab(window, &tab.id),
        None => transport.hide_window_views(window),
    }
}
