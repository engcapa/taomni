//! R06 regression tests: Core-owned open/load scheduling for mounted windows.

use super::harness::{Harness, LeaseRef};
use crate::browser::model::*;
use crate::browser::session_tab_support::TestLoadRecord;
use crate::browser::store::now_ms;

fn enable_test_engine(h: &Harness) {
    {
        let mut inner = h.service.lock();
        inner.session.load_schedule.test_engine_ready = true;
    }
    h.service
        .prepare_route(&h.db, &h.vault)
        .expect("prepare route");
}

fn defer_loads(h: &Harness) {
    h.service.lock().session.load_schedule.defer_execution = true;
}

fn set_load_clock(h: &Harness, now: Option<u64>) {
    h.service.lock().session.load_schedule.test_now_ms = now;
}

fn open_web(h: &Harness, caller: &str, request_id: &str, url: &str) -> BrowserOpenResult {
    h.service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            BrowserOpenRequest {
                request_id: request_id.into(),
                source: "markdown".into(),
                resource: OpenResource::Web { url: url.into() },
            },
        )
        .expect("open request")
}

fn records_for(h: &Harness, tab_id: &str) -> Vec<TestLoadRecord> {
    h.service
        .lock()
        .session
        .load_schedule
        .test_loads
        .iter()
        .filter(|record| record.tab_id == tab_id)
        .cloned()
        .collect()
}

fn logical_tab_count(h: &Harness, tab_id: &str) -> usize {
    h.service
        .lock()
        .session
        .groups
        .iter()
        .flat_map(|group| group.tabs.iter())
        .filter(|tab| tab.id == tab_id)
        .count()
}

fn layout(width: f64, height: f64, seq: u64) -> BrowserAction {
    BrowserAction::Layout(LayoutAction {
        rect: BrowserRect {
            x: 0.0,
            y: 40.0,
            width,
            height,
        },
        visible: true,
        layout_seq: seq,
    })
}

fn prepare_detached_transfer(
    h: &Harness,
    lease: &LeaseRef,
    tab_ids: Vec<String>,
) -> (String, String) {
    let prepared = h.apply(
        "main",
        lease,
        BrowserAction::TransferPrepare {
            tab_ids,
            target: "detached".into(),
            docs: Vec::new(),
        },
    );
    assert!(prepared.accepted, "prepare failed: {prepared:?}");
    let value = prepared.result.unwrap();
    (
        value["transferId"].as_str().unwrap().to_string(),
        value["targetWindow"].as_str().unwrap().to_string(),
    )
}

fn fail_proxy_route(h: &Harness) {
    let mut prefs = crate::browser::preferences::read_preferences(&h.db).unwrap();
    prefs.network.mode = "custom".into();
    prefs.network.custom.host = String::new();
    let _ = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, prefs.revision, &prefs)
        .expect("incomplete custom proxy saves");
}

#[test]
fn request_open_before_mount_loads_once_on_first_open() {
    let h = Harness::new();
    enable_test_engine(&h);
    h.events();
    let result = open_web(&h, "main", "r06-first", "https://example.org/first");
    assert_eq!(result.disposition, OpenDisposition::Opened);
    let tab_id = result.tab_id.clone().expect("tab");
    // No target lease yet: dispatch succeeds but nothing reaches the driver.
    assert!(records_for(&h, &tab_id).is_empty());

    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let records = records_for(&h, &tab_id);
    assert_eq!(records.len(), 1, "fallback load once: {records:?}");
    assert_eq!(records[0].origin, "pending-mount");
    assert_eq!(records[0].url, "https://example.org/first");
    assert_eq!(records[0].request_id, "r06-first");
    assert_eq!(records[0].operation_id, result.operation_id);
    assert_eq!(records[0].source_window, "main");

    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 1);
    let tab = &snapshot.group.tabs[0];
    assert_eq!(tab.id, tab_id);
    assert_eq!(tab.phase, TabPhase::Loading);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/first")
    );
    assert!(tab.committed_url.is_none());
    assert_eq!(logical_tab_count(&h, &tab_id), 1);

    // Only driver completion marks the page loaded/content available.
    h.finish_load(&tab_id, "https://example.org/first", "First");
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(
        tab.committed_url.as_deref(),
        Some("https://example.org/first")
    );
    assert_eq!(tab.title, "First");
    // Remounting the same group does not replay the load.
    let remount = h.open("main", "mount-main-2");
    let new_lease = LeaseRef::from_mount(&remount);
    assert_eq!(records_for(&h, &tab_id).len(), 1);
    assert_eq!(
        h.tab("main", &new_lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
}

#[test]
fn request_open_on_mounted_main_loads_once_and_replay_is_idempotent() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let original = h.open_url(&lease, "https://example.org/doc", "Doc");
    h.events();

    let result = open_web(&h, "main", "r06-main", "https://example.org/target");
    assert_eq!(result.disposition, OpenDisposition::Opened);
    let tab_id = result.tab_id.clone().expect("tab");
    let records = records_for(&h, &tab_id);
    assert_eq!(
        records.len(),
        1,
        "mounted main loads immediately once: {records:?}"
    );
    assert_eq!(records[0].origin, "request-open");
    assert_eq!(records[0].url, "https://example.org/target");
    assert_eq!(records[0].request_id, "r06-main");
    assert_eq!(records[0].operation_id, result.operation_id);
    assert_eq!(records[0].source_window, "main");

    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 3); // blank + original + new link tab
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(tab_id.as_str())
    );
    let target = snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.id == tab_id)
        .unwrap();
    assert_eq!(target.phase, TabPhase::Loading);
    assert_eq!(
        target.pending_url.as_deref(),
        Some("https://example.org/target")
    );
    assert!(
        target.committed_url.is_none(),
        "dispatch success is not page success"
    );
    assert!(h.tab("main", &lease, &original).is_some());
    assert_eq!(logical_tab_count(&h, &tab_id), 1);

    // Repeating the same requestId returns the cached dispatch result: one
    // logical tab, one driver load, no second navigation.
    let replay = open_web(&h, "main", "r06-main", "https://example.org/target");
    assert_eq!(replay.operation_id, result.operation_id);
    assert_eq!(replay.tab_id.as_deref(), Some(tab_id.as_str()));
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), 3);
    assert_eq!(records_for(&h, &tab_id).len(), 1);
    assert_eq!(logical_tab_count(&h, &tab_id), 1);

    h.finish_load(&tab_id, "https://example.org/target", "Target");
    let target = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(target.phase, TabPhase::Ready);
    assert_eq!(target.title, "Target");
    assert_eq!(
        target.committed_url.as_deref(),
        Some("https://example.org/target")
    );
    // The original document's tab/page is untouched and still selectable.
    let original_tab = h.tab("main", &lease, &original).unwrap();
    assert_eq!(original_tab.phase, TabPhase::Ready);
    assert_eq!(original_tab.title, "Doc");
    let selected = h.apply(
        "main",
        &lease,
        BrowserAction::Select {
            tab_id: original.clone(),
        },
    );
    assert!(selected.accepted);
    assert_eq!(
        h.snapshot("main", &lease).group.active_tab_id.as_deref(),
        Some(original.as_str())
    );

    let remount = h.open("main", "mount-main-2");
    let new_lease = LeaseRef::from_mount(&remount);
    assert_eq!(records_for(&h, &tab_id).len(), 1);
    assert_eq!(
        h.tab("main", &new_lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
}

#[test]
fn request_open_on_mounted_detached_window_loads_once() {
    let h = Harness::new();
    enable_test_engine(&h);
    let detached = "browser-22222222-2222-4222-8222-222222222222";
    let mount = h.open(detached, "mount-det");
    let lease = LeaseRef::from_mount(&mount);
    let measured = h.apply(detached, &lease, layout(900.0, 600.0, 1));
    assert!(measured.accepted);
    h.events();

    // Main has no open group; the mounted, visible detached window receives it.
    let result = open_web(&h, "main", "r06-det", "https://example.org/detached");
    assert_eq!(result.disposition, OpenDisposition::Focused);
    let tab_id = result.tab_id.clone().expect("tab");
    let records = records_for(&h, &tab_id);
    assert_eq!(
        records.len(),
        1,
        "mounted detached loads immediately once: {records:?}"
    );
    assert_eq!(records[0].origin, "request-open");
    assert_eq!(records[0].url, "https://example.org/detached");
    assert_eq!(records[0].request_id, "r06-det");
    assert_eq!(records[0].operation_id, result.operation_id);
    assert_eq!(records[0].source_window, "main");
    assert_eq!(logical_tab_count(&h, &tab_id), 1);

    let snapshot = h.snapshot(detached, &lease);
    assert_eq!(snapshot.group.window_label, detached);
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(tab_id.as_str())
    );
    assert!(
        snapshot
            .group
            .tabs
            .iter()
            .any(|tab| tab.id == tab_id && tab.phase == TabPhase::Loading)
    );
    let events = h.events();
    assert!(
        events.iter().all(|event| event.target == detached),
        "only the owning detached window receives events: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://open-request"
                && event.target == detached
                && event.payload["operationId"] == result.operation_id.as_str())
    );
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://focus" && event.target == detached)
    );

    h.finish_load(&tab_id, "https://example.org/detached", "Detached");
    let tab = h.tab(detached, &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(
        tab.committed_url.as_deref(),
        Some("https://example.org/detached")
    );
    assert_eq!(tab.title, "Detached");
    // A remount does not load the tab again.
    let remount = h.open(detached, "mount-det-2");
    let new_lease = LeaseRef::from_mount(&remount);
    assert_eq!(records_for(&h, &tab_id).len(), 1);
    assert_eq!(
        h.tab(detached, &new_lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
}

#[test]
fn link_during_transfer_loads_once_in_source_and_commits_moved_tab() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&lease, "https://example.org/one", "One");
    let t2 = h.open_url(&lease, "https://example.org/two", "Two");
    let (transfer_id, target_window) = prepare_detached_transfer(&h, &lease, vec![t2.clone()]);
    h.events();

    // Link arrives while t2 is transfer-locked: the new tab is not part of the
    // transfer set, loads immediately once in main and stays there.
    let result = open_web(&h, "main", "r06-during-xfer", "https://example.org/during");
    let tab_id = result.tab_id.clone().expect("tab");
    // request_open caller is main; main still owns tabs -> main target even
    // though another transfer is staged.
    let records = records_for(&h, &tab_id);
    assert_eq!(
        records.len(),
        1,
        "during-transfer link loads once: {records:?}"
    );
    assert_eq!(records[0].origin, "request-open");
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(
        snapshot
            .group
            .tabs
            .iter()
            .filter(|tab| tab.id == tab_id)
            .count(),
        1
    );
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(tab_id.as_str())
    );

    // Mount and measure the target so the transfer commits.
    let target_mount = h.open_window(&target_window, "mount-det", Some(&transfer_id));
    let target_lease = LeaseRef::from_mount(&target_mount);
    let measured = h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1));
    assert!(measured.accepted);
    let main_ids: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert!(main_ids.contains(&tab_id));
    assert!(main_ids.contains(&t1));
    assert!(!main_ids.contains(&t2));
    assert!(h.tab(&target_window, &target_lease, &t2).is_some());
    assert_eq!(logical_tab_count(&h, &tab_id), 1);
    assert_eq!(records_for(&h, &tab_id).len(), 1);

    h.finish_load(&tab_id, "https://example.org/during", "During");
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(tab.title, "During");
    assert_eq!(records_for(&h, &tab_id).len(), 1);
}

#[test]
fn duplicate_request_before_deferred_execution_loads_once() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/keep", "Keep");
    defer_loads(&h);

    let first = open_web(&h, "main", "r06-dup", "https://example.org/dup");
    let tab_id = first.tab_id.clone().expect("tab");
    assert!(records_for(&h, &tab_id).is_empty());
    let second = open_web(&h, "main", "r06-dup", "https://example.org/dup");
    assert_eq!(second.operation_id, first.operation_id);
    assert_eq!(second.tab_id.as_deref(), Some(tab_id.as_str()));
    {
        let inner = h.service.lock();
        assert_eq!(inner.session.load_schedule.queue.len(), 1);
        assert_eq!(
            inner
                .session
                .load_schedule
                .claims
                .iter()
                .filter(|claim| claim.tab_id == tab_id)
                .count(),
            1
        );
    }
    // A mount while the immediate job is queued must not double-load it.
    let remount = h.open("main", "mount-main-2");
    let new_lease = LeaseRef::from_mount(&remount);
    assert!(
        records_for(&h, &tab_id).is_empty(),
        "mount defers to queued claim"
    );
    h.service.run_scheduled_loads_for_test(None);
    let records = records_for(&h, &tab_id);
    assert_eq!(
        records.len(),
        1,
        "duplicate request + mount loads exactly once: {records:?}"
    );
    assert_eq!(records[0].origin, "request-open");
    assert_eq!(
        h.snapshot("main", &new_lease)
            .group
            .tabs
            .iter()
            .filter(|tab| tab.id == tab_id)
            .count(),
        1
    );
    assert_eq!(logical_tab_count(&h, &tab_id), 1);
}

#[test]
fn closed_tab_cancels_queued_load_before_execution() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/keep", "Keep");
    defer_loads(&h);

    let result = open_web(&h, "main", "r06-close", "https://example.org/closed");
    let tab_id = result.tab_id.expect("tab");
    assert!(records_for(&h, &tab_id).is_empty());
    let closed = h.apply(
        "main",
        &lease,
        BrowserAction::Close {
            tab_id: tab_id.clone(),
        },
    );
    assert!(closed.accepted);
    h.service.run_scheduled_loads_for_test(None);
    assert!(
        records_for(&h, &tab_id).is_empty(),
        "closed tab must not load late"
    );
    assert!(h.tab("main", &lease, &tab_id).is_none());
    let remount = h.open("main", "mount-main-2");
    let new_lease = LeaseRef::from_mount(&remount);
    assert!(h.tab("main", &new_lease, &tab_id).is_none());
    assert!(records_for(&h, &tab_id).is_empty());
}

#[test]
fn transferred_tab_cancels_queued_load_before_execution() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let kept = h.open_url(&lease, "https://example.org/kept", "Kept");
    defer_loads(&h);

    let result = open_web(&h, "main", "r06-move", "https://example.org/moving");
    let moving = result.tab_id.expect("tab");
    assert!(records_for(&h, &moving).is_empty());
    let (transfer_id, target_window) = prepare_detached_transfer(&h, &lease, vec![moving.clone()]);
    let target_mount = h.open_window(&target_window, "mount-det", Some(&transfer_id));
    let target_lease = LeaseRef::from_mount(&target_mount);
    let measured = h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1));
    assert!(measured.accepted);
    // Ownership committed before the old queued job ran. The commit path owns
    // the single load in the final owner; the stale job must not load old/main.
    h.service.run_scheduled_loads_for_test(None);
    assert_eq!(logical_tab_count(&h, &moving), 1);
    assert!(h.tab("main", &lease, &moving).is_none());
    let records = records_for(&h, &moving);
    assert_eq!(
        records.len(),
        1,
        "exactly one load in final owner: {records:?}"
    );
    assert_eq!(records[0].origin, "pending-mount");
    let tab = h.tab(&target_window, &target_lease, &moving).unwrap();
    assert_eq!(tab.phase, TabPhase::Loading);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/moving")
    );
    assert!(h.tab("main", &lease, &kept).is_some());
}

#[test]
fn expired_open_request_cancels_late_load_and_keeps_retry_target() {
    // (a) A queued ready job expires before phase-2 execution.
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/keep", "Keep");
    defer_loads(&h);
    let result = open_web(&h, "main", "r06-expire", "https://example.org/late");
    let tab_id = result.tab_id.expect("tab");
    assert!(records_for(&h, &tab_id).is_empty());
    set_load_clock(&h, Some(now_ms() + OPEN_REQUEST_TIMEOUT_MS + 1));
    h.events();
    h.service.run_scheduled_loads_for_test(None);
    assert!(
        records_for(&h, &tab_id).is_empty(),
        "expired job must not load"
    );
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let error = tab.error.clone().expect("expired error");
    assert_eq!(error.code, ErrorCode::Timeout);
    assert!(error.retryable);
    assert_eq!(error.detail_id.as_deref(), Some("open-request-expired"));
    assert_eq!(tab.pending_url.as_deref(), Some("https://example.org/late"));
    assert!(tab.committed_url.is_none());
    let events = h.events();
    assert!(events.iter().any(|event| event.payload["kind"] == "notice"
        && event.target == "main"
        && event.payload["delta"]["code"] == "TIMEOUT"
        && event.payload["delta"]["detailId"] == "open-request-expired"
        && event.payload["delta"]["action"] == "retry"));

    // Explicit user retry of the kept pending target loads once.
    set_load_clock(&h, None);
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/late".into(),
        },
    );
    assert!(retried.accepted);
    let after = records_for(&h, &tab_id);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].origin, "direct");
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Loading
    );

    // (b) A request waiting for a mount expires before the late mount.
    let h2 = Harness::new();
    enable_test_engine(&h2);
    let result = open_web(
        &h2,
        "main",
        "r06-wait-expire",
        "https://example.org/unmounted",
    );
    let waiting_tab = result.tab_id.expect("tab");
    assert!(records_for(&h2, &waiting_tab).is_empty());
    h2.events();
    h2.service
        .expire_open_loads_at(now_ms() + OPEN_REQUEST_TIMEOUT_MS + 1);
    let events = h2.events();
    assert!(events.iter().any(|event| event.payload["kind"] == "notice"
        && event.target == "main"
        && event.payload["delta"]["code"] == "TIMEOUT"));
    let mount = h2.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(
        records_for(&h2, &waiting_tab).is_empty(),
        "late mount must not load expired request"
    );
    let tab = h2.tab("main", &lease, &waiting_tab).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.error.unwrap().code, ErrorCode::Timeout);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/unmounted")
    );
}

#[test]
fn vault_lock_cancels_queued_load_before_execution() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/visible", "Visible");
    defer_loads(&h);
    let result = open_web(&h, "main", "r06-locked", "https://example.org/locked");
    let tab_id = result.tab_id.expect("tab");
    assert!(records_for(&h, &tab_id).is_empty());
    h.service.on_vault_locked();
    h.service.run_scheduled_loads_for_test(None);
    assert!(
        records_for(&h, &tab_id).is_empty(),
        "vault lock must cancel late load"
    );
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let error = tab.error.clone().expect("vault-locked error");
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("vault-locked"));
    assert!(error.retryable);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/locked")
    );
    assert!(tab.committed_url.is_none());
}

#[test]
fn blocked_route_fails_closed_and_keeps_retry_target() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/keep", "Keep");
    defer_loads(&h);
    let result = open_web(&h, "main", "r06-proxy", "https://example.org/proxied");
    let tab_id = result.tab_id.clone().expect("tab");
    assert!(records_for(&h, &tab_id).is_empty());
    // Real preference flow: an incomplete custom proxy saves but leaves the
    // route failed/unresolved (fail closed, never direct fallback).
    fail_proxy_route(&h);
    h.service.run_scheduled_loads_for_test(None);
    assert!(
        records_for(&h, &tab_id).is_empty(),
        "failed route must not load"
    );
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let error = tab.error.clone().expect("proxy error");
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert!(error.retryable);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/proxied")
    );

    // A fresh request opened while the route is already blocked still returns
    // dispatch success (Opened) but fails closed without a driver load.
    h.service.lock().session.load_schedule.defer_execution = false;
    let blocked = open_web(&h, "main", "r06-blocked", "https://example.org/blocked");
    assert_eq!(blocked.disposition, OpenDisposition::Opened);
    let blocked_tab = blocked.tab_id.expect("tab");
    assert!(records_for(&h, &blocked_tab).is_empty());
    let tab = h.tab("main", &lease, &blocked_tab).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.error.unwrap().code, ErrorCode::ProxyFailed);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/blocked")
    );

    // A request waiting for its first mount also fails closed at mount when the
    // route is blocked: no driver call, retry target kept.
    let h3 = Harness::new();
    enable_test_engine(&h3);
    fail_proxy_route(&h3);
    let waiting = open_web(
        &h3,
        "main",
        "r06-blocked-mount",
        "https://example.org/mount-blocked",
    );
    let waiting_tab = waiting.tab_id.expect("tab");
    assert!(records_for(&h3, &waiting_tab).is_empty());
    let mount = h3.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(
        records_for(&h3, &waiting_tab).is_empty(),
        "blocked mount must not load"
    );
    let tab = h3.tab("main", &lease, &waiting_tab).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let error = tab.error.clone().expect("proxy error");
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert!(error.retryable);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/mount-blocked")
    );
}

#[test]
fn load_failure_keeps_retry_target_and_explicit_retry_loads() {
    let h = Harness::new();
    enable_test_engine(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/keep", "Keep");
    let failure = BrowserError::new(ErrorCode::Timeout, true)
        .detail("driver-timeout")
        .message("load failed");
    h.service.lock().session.load_schedule.test_fail_next = Some(failure);

    let result = open_web(&h, "main", "r06-fail", "https://example.org/retry");
    // Dispatch still succeeds; the page error is reported through tab state.
    assert_eq!(result.disposition, OpenDisposition::Opened);
    let tab_id = result.tab_id.expect("tab");
    let records = records_for(&h, &tab_id);
    assert_eq!(records.len(), 1, "one attempted load: {records:?}");
    assert_eq!(records[0].origin, "request-open");
    assert_eq!(records[0].url, "https://example.org/retry");

    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.error.as_ref().unwrap().code, ErrorCode::Timeout);
    assert_eq!(
        tab.error.as_ref().unwrap().detail_id.as_deref(),
        Some("driver-timeout")
    );
    assert!(tab.error.as_ref().unwrap().retryable);
    assert_eq!(
        tab.pending_url.as_deref(),
        Some("https://example.org/retry")
    );
    assert!(
        tab.committed_url.is_none(),
        "failed load must not mark the page loaded"
    );

    // Remount does not auto-retry a failed tab.
    let remount = h.open("main", "mount-main-2");
    let new_lease = LeaseRef::from_mount(&remount);
    assert_eq!(records_for(&h, &tab_id).len(), 1);
    assert_eq!(
        h.tab("main", &new_lease, &tab_id).unwrap().phase,
        TabPhase::Failed
    );

    // Explicit user retry navigates to the kept pending target (the same action
    // the error view triggers) and loads once; driver completion marks Ready.
    let retried = h.apply(
        "main",
        &new_lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/retry".into(),
        },
    );
    assert!(retried.accepted);
    let after = records_for(&h, &tab_id);
    assert_eq!(after.len(), 2, "retry performs one more load: {after:?}");
    assert_eq!(after[1].origin, "direct");
    assert_eq!(
        h.tab("main", &new_lease, &tab_id).unwrap().phase,
        TabPhase::Loading
    );
    h.finish_load(&tab_id, "https://example.org/retry", "Retry");
    let tab = h.tab("main", &new_lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(tab.title, "Retry");
}

mod queued_presentation;
