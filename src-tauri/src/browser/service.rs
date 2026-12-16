//! Browser runtime owner and service plumbing.
//!
//! [`BrowserRuntime`] is stored in `CoreState.browser` and holds no resources
//! until the browser is actually used: creating the service does not open the
//! private database, create site data or start WebKit. The first `browser_open`
//! (or explicit data operation) lazily opens the private history/checkpoint
//! database, creates the native driver and restores download records.
//!
//! All state lives in one `Mutex<Inner>`. Native driver, download manager and
//! local preview calls are always made outside that lock so callbacks from
//! those subsystems (which run on the GTK main thread or worker threads) never
//! deadlock against command handlers. Events are queued in an outbox while
//! the lock is held and flushed afterwards via directed `emit_to` calls.

use super::checkpoint::{PendingData, SaveWorkingOutcome};
use super::download::{DownloadHooks, DownloadManager};
use super::driver::{Driver, DriverEvent, DriverSink};
use super::history::HistoryStore;
use super::local::LocalService;
use super::model::*;
use super::network::{EgressMode, ResolvedEgress, resolve_egress};
use super::preferences;
use super::session::*;
use super::store::now_ms;
use crate::runtime::paths::ProfilePaths;
use rusqlite::Connection;
use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(test)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TestEvent {
    pub target: String,
    pub name: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RouteState {
    Unresolved,
    Ready(ResolvedEgress),
    Failed(BrowserError),
}

/// Events delivered to the browser worker thread. The native driver sink and
/// download hooks only push into this channel, so they never take the service
/// state lock on the GTK main thread or inside the download manager lock.
pub(crate) enum ServiceEvent {
    Driver(DriverEvent),
    Download(DownloadDelta, String),
}

pub(crate) enum EmitJob {
    Snapshot {
        window: String,
    },
    Change {
        window: String,
        change: BrowserChange,
    },
    OpenRequest {
        window: String,
        event: OpenRequestEvent,
    },
    Command {
        window: String,
        event: CommandEvent,
    },
    FocusWindow {
        window: String,
    },
    CloseWindow {
        window: String,
    },
    Preferences {
        revision: u64,
    },
}

pub(crate) struct Inner {
    pub(crate) session: SessionState,
    pub(crate) pending: Option<PendingData>,
    pub(crate) prompt_dismissed: bool,
    pub(crate) working_generation: u64,
    pub(crate) started: bool,
    pub(crate) generation: String,
    pub(crate) route: RouteState,
    pub(crate) vault_locked: bool,
    pub(crate) exiting: bool,
    pub(crate) down: bool,
    pub(crate) driver: Option<Arc<Driver>>,
    pub(crate) download: Option<Arc<DownloadManager>>,
    pub(crate) local: Option<Arc<LocalService>>,
    pub(crate) history: Option<HistoryStore>,
    pub(crate) startup_notices: Vec<NoticeDelta>,
    pub(crate) notices_to_main: Vec<NoticeDelta>,
    pub(crate) closing_windows: HashSet<String>,
    pub(crate) site_clear_pending: bool,
    pub(crate) key_notice_emitted: bool,
    pub(crate) outbox: Vec<EmitJob>,
    pub(crate) init_lock: Arc<Mutex<()>>,
    pub(crate) event_sender: Option<Sender<ServiceEvent>>,
    pub(crate) applied_requests: Vec<(String, String, BrowserApplyResult)>,
    pub(crate) open_requests: Vec<(String, String, BrowserOpenResult)>,
    #[cfg(test)]
    pub(crate) test_events: Vec<TestEvent>,
}
impl Inner {
    fn new(generation: String) -> Self {
        Self {
            session: SessionState::new(),
            pending: None,
            prompt_dismissed: false,
            working_generation: 0,
            started: false,
            generation,
            route: RouteState::Unresolved,
            vault_locked: false,
            exiting: false,
            down: false,
            driver: None,
            download: None,
            local: None,
            history: None,
            startup_notices: Vec::new(),
            notices_to_main: Vec::new(),
            closing_windows: HashSet::new(),
            site_clear_pending: false,
            key_notice_emitted: false,
            outbox: Vec::new(),
            init_lock: Arc::new(Mutex::new(())),
            event_sender: None,
            applied_requests: Vec::new(),
            open_requests: Vec::new(),
            #[cfg(test)]
            test_events: Vec::new(),
        }
    }
}

pub(crate) struct BrowserService {
    pub(crate) paths: ProfilePaths,
    pub(crate) app: OnceLock<AppHandle>,
    pub(crate) inner: Mutex<Inner>,
}

/// Owns the lazily created service for one profile.
pub(crate) struct BrowserRuntime {
    pub(crate) paths: ProfilePaths,
    generation: Mutex<String>,
    service: Mutex<Option<Arc<BrowserService>>>,
}

impl BrowserRuntime {
    pub(crate) fn new(paths: ProfilePaths, generation: String) -> Self {
        Self {
            paths,
            generation: Mutex::new(generation),
            service: Mutex::new(None),
        }
    }

    /// Lazily create the service handle (no disk, DB or engine work).
    pub(crate) fn service(&self) -> Arc<BrowserService> {
        let mut guard = self.service.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(service) = guard.as_ref() {
            return Arc::clone(service);
        }
        let generation = self
            .generation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let service = Arc::new(BrowserService::new(self.paths.clone(), generation));
        *guard = Some(Arc::clone(&service));
        service
    }

    /// Access the service only if it was already created; never initializes.
    pub(crate) fn peek_service(&self) -> Option<Arc<BrowserService>> {
        self.service
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(Arc::clone)
    }

    pub(crate) fn current_generation(&self) -> String {
        self.generation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Re-read `.profile-state.json`. A generation rotation (backup restore)
    /// invalidates leases, local grants and pending restore data for the old
    /// generation before the next command runs.
    pub(crate) fn sync_generation(&self) -> String {
        let on_disk = read_profile_generation(&self.paths.data);
        let mut generation = self.generation.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(new_generation) = on_disk {
            if *generation != new_generation {
                *generation = new_generation.clone();
                if let Some(service) = self.peek_service() {
                    service.invalidate_generation(&new_generation);
                }
            }
        }
        generation.clone()
    }

    pub(crate) fn prepare_for_exit(&self, app: &AppHandle) -> Result<(), String> {
        let Some(service) = self.peek_service() else {
            return Ok(());
        };
        service.prepare_for_exit(app)
    }

    pub(crate) fn shutdown(&self, app: &AppHandle) {
        if let Some(service) = self.peek_service() {
            service.shutdown(app);
        }
    }

    pub(crate) fn on_vault_locked(&self) {
        if let Some(service) = self.peek_service() {
            service.on_vault_locked();
        }
    }

    pub(crate) fn on_vault_unlocked(&self, db: &Connection, vault: &crate::vault::Vault, app: &AppHandle) {
        if let Some(service) = self.peek_service() {
            service.on_vault_unlocked(db, vault, app);
        }
    }

    pub(crate) fn on_app_proxy_changed(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: &AppHandle,
    ) {
        if let Some(service) = self.peek_service() {
            service.on_app_proxy_changed(db, vault, app);
        }
    }
}

/// Read the current profile generation from `.profile-state.json` without
/// taking the profile-state lock. A missing/malformed file leaves the startup
/// generation in place (fail-safe: no rotation detected).
pub(crate) fn read_profile_generation(data: &std::path::Path) -> Option<String> {
    let raw = std::fs::read(data.join(".profile-state.json")).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    if value.get("formatVersion").and_then(|v| v.as_u64()) != Some(1) {
        return None;
    }
    let generation = value.get("generation")?.as_str()?.trim();
    if generation.is_empty() || generation.len() > 64 {
        return None;
    }
    Some(generation.to_string())
}

impl BrowserService {
    pub(crate) fn new(paths: ProfilePaths, generation: String) -> Self {
        Self {
            paths,
            app: OnceLock::new(),
            inner: Mutex::new(Inner::new(generation)),
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn app_handle(&self) -> Option<AppHandle> {
        self.app.get().cloned()
    }

    pub(crate) fn attach_app(&self, app: &AppHandle) {
        let _ = self.app.set(app.clone());
    }

    pub(crate) fn caps(&self) -> Caps {
        match self.lock().driver.as_ref() {
            Some(driver) => driver.caps(),
            None => Caps::limited("unattached", "engine-not-initialized"),
        }
    }

    /// Inspect the startup notices queued for the first shell that opens the
    /// browser (corrupt checkpoint, key unavailable, ...).
    pub(crate) fn startup_notices(&self) -> Vec<NoticeDelta> {
        self.lock().startup_notices.clone()
    }

    /// Open the private browsing database on first browser use and consume the
    /// previous working generation into the pending restore set.
    pub(crate) fn ensure_started(&self) -> Result<(), BrowserError> {
        let mut inner = self.lock();
        if inner.started {
            return Ok(());
        }
        if inner.down {
            return Err(BrowserError::unavailable("shutting-down"));
        }
        let mut history = HistoryStore::open(&self.paths)?;
        let startup = history.load_startup(now_ms())?;
        inner.pending = startup.pending;
        inner.prompt_dismissed = false;
        inner.working_generation = startup.working_generation;
        inner.startup_notices.extend(startup.notices);
        inner.site_clear_pending = history.site_clear_pending();
        inner.history = Some(history);
        inner.started = true;
        Ok(())
    }

    /// Resolve and apply a route for the current preferences. A failure is
    /// stored as `RouteState::Failed`; navigation then fails closed with
    /// `PROXY_FAILED` and never falls back to a direct connection.
    pub(crate) fn resolve_route_for_prefs(
        prefs: &BrowserPreferences,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) -> Result<ResolvedEgress, BrowserError> {
        let mode = EgressMode::parse(&prefs.network.mode)?;
        let app_proxy = crate::proxy::default_app_proxy_path();
        resolve_egress(mode, &prefs.network.custom, &app_proxy, Some(db), Some(vault))
    }

    /// Ensure the route is resolved (retrying after a generation change) and
    /// pushed to the native driver. Returns the active route or the recorded
    /// failure; an unresolved route is resolved from stored preferences.
    pub(crate) fn prepare_route(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) -> Result<ResolvedEgress, BrowserError> {
        {
            let inner = self.lock();
            match &inner.route {
                RouteState::Ready(route) => return Ok(route.clone()),
                RouteState::Failed(error) => return Err(error.clone()),
                RouteState::Unresolved => {}
            }
        }
        let prefs = preferences::read_preferences(db)?;
        let resolved = Self::resolve_route_for_prefs(&prefs, db, vault);
        let driver = self.lock().driver.clone();
        let state = match resolved {
            Ok(route) => {
                if let Some(driver) = driver.as_ref() {
                    match driver.set_proxy(route.clone()) {
                        Ok(()) => RouteState::Ready(route.clone()),
                        Err(error) => RouteState::Failed(error),
                    }
                } else {
                    RouteState::Ready(route.clone())
                }
            }
            Err(error) => RouteState::Failed(error),
        };
        let mut inner = self.lock();
        inner.route = state.clone();
        match state {
            RouteState::Ready(route) => Ok(route),
            RouteState::Failed(error) => Err(error),
            RouteState::Unresolved => Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-unset")),
        }
    }

    /// Lazily create the local HTML service (no disk/network work).
    pub(crate) fn local_service(&self) -> Arc<LocalService> {
        let mut inner = self.lock();
        if let Some(local) = inner.local.as_ref() {
            return Arc::clone(local);
        }
        let local = Arc::new(LocalService::new(self.paths.clone()));
        inner.local = Some(Arc::clone(&local));
        local
    }

    /// Current egress route for the managed download client.
    pub(crate) fn download_proxy(&self) -> Result<ResolvedEgress, BrowserError> {
        let inner = self.lock();
        match &inner.route {
            RouteState::Ready(route) => Ok(route.clone()),
            RouteState::Failed(error) => Err(error.clone()),
            RouteState::Unresolved => {
                Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-unset"))
            }
        }
    }
}

/// Trusted shell labels allowed to call browser IPC. Remote pages never run
/// inside a Tauri webview, so the label check plus the local-origin check in
/// `commands.rs` is the authorization boundary.
pub(crate) fn is_trusted_shell_label(label: &str) -> bool {
    label == MAIN_WINDOW || label.starts_with("plugin-") || label.starts_with(DETACHED_PREFIX)
}

mod checkpointing;
mod engine;
mod events;
mod lifecycle;

pub(crate) use lifecycle::on_profile_restored;
