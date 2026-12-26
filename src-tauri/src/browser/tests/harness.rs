//! Shared test harness: a headless `BrowserService` over a temporary profile.
//!
//! No Tauri app, WebKit or display server is required. Events are captured by
//! the service's test outbox so tests can assert directed routing, revisions
//! and payloads. Driver events are injected directly through the same
//! `process_driver_event` entry point the native worker uses.

use crate::browser::driver::DriverEvent;
use crate::browser::model::TabSnapshot as BrowserTabSnapshot;
use crate::browser::model::*;
use crate::browser::preferences::{self, PreferencesWriteOutcome};
use crate::browser::service::{BrowserService, TestEvent};
use crate::browser::store;
use crate::runtime::paths::ProfilePaths;
use rusqlite::Connection;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const GENERATION: &str = "11111111-1111-4111-8111-111111111111";

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub(crate) struct LeaseRef {
    pub lease_id: String,
    pub epoch: u64,
    pub group_id: String,
}

impl LeaseRef {
    pub fn from_mount(mount: &BrowserMount) -> Self {
        Self {
            lease_id: mount.lease_id.clone(),
            epoch: mount.epoch,
            group_id: mount.group_id.clone(),
        }
    }
}

pub(crate) struct Harness {
    pub dir: tempfile::TempDir,
    pub paths: ProfilePaths,
    pub db: Connection,
    pub vault: crate::vault::Vault,
    pub service: Arc<BrowserService>,
    pub generation: String,
}

impl Harness {
    pub fn new() -> Self {
        Self::with_preferences(|_| {})
    }

    /// Build a profile whose browser egress is explicit direct mode (`none`)
    /// so route resolution never depends on the user's machine proxy config.
    pub fn with_preferences(tweak: impl FnOnce(&mut BrowserPreferences)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = ProfilePaths::isolated(dir.path());
        std::fs::create_dir_all(&paths.data).unwrap();
        let db = Connection::open(paths.data.join("taomni.db")).unwrap();
        store::init_tables(&db).unwrap();
        let vault = crate::vault::Vault::open(&paths.data.join("vault.db")).unwrap();
        let mut prefs = BrowserPreferences::default();
        prefs.network.mode = "none".into();
        prefs.local_html.network.mode = "none".into();
        tweak(&mut prefs);
        let outcome = preferences::write_preferences(&db, 0, &prefs).unwrap();
        assert!(matches!(outcome, PreferencesWriteOutcome::Accepted(_)));
        let service = Arc::new(BrowserService::new(paths.clone(), GENERATION.into()));
        Self {
            dir,
            paths,
            db,
            vault,
            service,
            generation: GENERATION.into(),
        }
    }

    /// Simulate an application restart on the same profile data.
    pub fn restart(&mut self) {
        self.service = Arc::new(BrowserService::new(
            self.paths.clone(),
            self.generation.clone(),
        ));
    }

    pub fn defer_restore_and_exit(&mut self) -> Result<(), String> {
        if let Some(lease) = self.lease("main") {
            let _ = self.apply("main", &lease, BrowserAction::SessionDefer);
        }
        self.service.prepare_exit_for_tests()
    }

    /// Simulate a clean app exit (checkpoint with cleanExit=true).
    pub fn exit_clean(&self) -> Result<(), String> {
        self.service.prepare_exit_for_tests()
    }

    pub fn lease(&self, window: &str) -> Option<LeaseRef> {
        let inner = self.service.lock();
        inner
            .session
            .leases
            .iter()
            .find(|lease| lease.window_label == window)
            .map(|lease| LeaseRef {
                lease_id: lease.lease_id.clone(),
                epoch: lease.epoch,
                group_id: lease.group_id.clone(),
            })
    }

    pub fn open(&self, caller: &str, mount_id: &str) -> BrowserMount {
        self.service
            .browser_open(
                None,
                &self.db,
                &self.vault,
                caller,
                mount_id,
                None,
                None,
                Some(BROWSER_PROTOCOL),
            )
            .unwrap()
    }

    pub fn open_main(&self) -> BrowserMount {
        self.open("main", "mount-main")
    }

    pub fn rev(&self) -> u64 {
        self.service.lock().session.revision
    }

    pub fn snapshot(&self, caller: &str, lease: &LeaseRef) -> BrowserSnapshot {
        self.service
            .browser_snapshot(caller, &lease.lease_id, lease.epoch)
            .unwrap()
    }

    pub fn apply(
        &self,
        caller: &str,
        lease: &LeaseRef,
        action: BrowserAction,
    ) -> BrowserApplyResult {
        let base = self.rev();
        self.apply_at(caller, lease, base, action)
    }

    pub fn apply_at(
        &self,
        caller: &str,
        lease: &LeaseRef,
        base_revision: u64,
        action: BrowserAction,
    ) -> BrowserApplyResult {
        let request_id = format!("req-{}", REQUEST_SEQ.fetch_add(1, Ordering::Relaxed));
        self.apply_raw(caller, lease, base_revision, &request_id, action)
            .unwrap()
    }

    pub fn apply_raw(
        &self,
        caller: &str,
        lease: &LeaseRef,
        base_revision: u64,
        request_id: &str,
        action: BrowserAction,
    ) -> Result<BrowserApplyResult, BrowserError> {
        self.service.apply_action(
            None,
            &self.db,
            &self.vault,
            caller,
            &lease.lease_id,
            lease.epoch,
            request_id,
            base_revision,
            action,
        )
    }

    pub fn apply_err(&self, caller: &str, lease: &LeaseRef, action: BrowserAction) -> BrowserError {
        let base = self.rev();
        self.apply_raw(
            caller,
            lease,
            base,
            &format!("req-{}", REQUEST_SEQ.fetch_add(1, Ordering::Relaxed)),
            action,
        )
        .unwrap_err()
    }

    /// Drain captured directed events (name + target + JSON payload).
    pub fn events(&self) -> Vec<TestEvent> {
        let mut inner = self.service.lock();
        std::mem::take(&mut inner.test_events)
    }

    /// Inject a native driver event exactly like the worker would (legacy
    /// untracked form used by headless tests).
    pub fn drive(&self, event: DriverEvent) {
        self.service.on_driver_event(event);
    }

    /// Inject a native event stamped with a Core-issued view epoch.
    pub fn drive_from(&self, view_epoch: Option<u64>, event: DriverEvent) {
        self.service.on_driver_event_from(view_epoch, event);
    }

    pub fn view_epoch(&self, tab_id: &str) -> u64 {
        self.service
            .lock()
            .session
            .tab(tab_id)
            .map(|tab| tab.view_epoch)
            .unwrap_or(0)
    }

    /// Complete a tab load: commit + finish + title.
    pub fn finish_load(&self, tab_id: &str, url: &str, title: &str) {
        self.drive(DriverEvent::LoadCommitted {
            tab_id: tab_id.to_string(),
            url: url.to_string(),
        });
        self.drive(DriverEvent::LoadFinished {
            tab_id: tab_id.to_string(),
            url: url.to_string(),
        });
        if !title.is_empty() {
            self.drive(DriverEvent::TitleChanged {
                tab_id: tab_id.to_string(),
                title: title.to_string(),
            });
        }
    }

    /// Create a web tab with a URL and finish loading it.
    pub fn open_url(&self, lease: &LeaseRef, url: &str, title: &str) -> String {
        let result = self.apply(
            "main",
            lease,
            BrowserAction::Create {
                url: Some(url.to_string()),
                active: Some(true),
                pinned: None,
                background: None,
            },
        );
        assert!(result.accepted, "create failed: {result:?}");
        let value = result.result.expect("create result");
        let tab_id = value["tabId"].as_str().unwrap().to_string();
        self.finish_load(&tab_id, url, title);
        tab_id
    }

    pub fn active_tab(&self, caller: &str, lease: &LeaseRef) -> Option<BrowserTabSnapshot> {
        let snapshot = self.snapshot(caller, lease);
        let id = snapshot.group.active_tab_id.clone()?;
        snapshot.group.tabs.into_iter().find(|tab| tab.id == id)
    }

    pub fn tab(&self, caller: &str, lease: &LeaseRef, tab_id: &str) -> Option<BrowserTabSnapshot> {
        self.snapshot(caller, lease)
            .group
            .tabs
            .into_iter()
            .find(|tab| tab.id == tab_id)
    }

    /// Write a local HTML file and grant it from `window`, returning the grant.
    pub fn grant_local(&self, window: &str, name: &str, content: &str) -> BrowserLocalGrant {
        let dir = self.paths.data.join("fixtures");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        self.service
            .local_grant(
                window,
                path.to_str().unwrap(),
                "local",
                None,
                Some(&format!(
                    "grant-req-{}",
                    REQUEST_SEQ.fetch_add(1, Ordering::Relaxed)
                )),
            )
            .unwrap()
    }

    /// Issue a fresh grant for an existing fixture file without rewriting it
    /// (so file identity stays stable for same-file reuse checks).
    pub fn grant_existing(&self, window: &str, path: &std::path::Path) -> BrowserLocalGrant {
        self.service
            .local_grant(
                window,
                path.to_str().unwrap(),
                "local",
                None,
                Some(&format!(
                    "grant-req-{}",
                    REQUEST_SEQ.fetch_add(1, Ordering::Relaxed)
                )),
            )
            .unwrap()
    }

    /// Apply an `open` for a detached target window created by a transfer.
    pub fn open_window(
        &self,
        label: &str,
        mount_id: &str,
        transfer_id: Option<&str>,
    ) -> BrowserMount {
        self.service
            .browser_open(
                None,
                &self.db,
                &self.vault,
                label,
                mount_id,
                None,
                transfer_id,
                Some(BROWSER_PROTOCOL),
            )
            .unwrap()
    }
}

/// Render the last snapshot event targeted at `window`.
pub(crate) fn last_snapshot_event(events: &[TestEvent], window: &str) -> Option<BrowserSnapshot> {
    events
        .iter()
        .rev()
        .filter(|event| event.target == window && event.name == "browser://change")
        .find_map(|event| {
            let payload = &event.payload;
            if payload.get("kind").and_then(|kind| kind.as_str()) == Some("snapshot") {
                serde_json::from_value::<BrowserSnapshot>(payload.get("delta")?.clone()).ok()
            } else {
                None
            }
        })
}

impl BrowserService {
    pub(crate) fn on_driver_event(self: &Arc<Self>, event: DriverEvent) {
        self.on_driver_event_from(None, event);
    }

    pub(crate) fn on_driver_event_from(
        self: &Arc<Self>,
        view_epoch: Option<u64>,
        event: DriverEvent,
    ) {
        let arrival = self.lock().history_clock.capture();
        self.process_driver_event(view_epoch, event, arrival);
    }
}
