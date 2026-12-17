//! Shared helpers for R02/R05 browser guard and transfer Core tests.
#![allow(dead_code)]

use super::harness::{Harness, LeaseRef};
use crate::browser::close_guard::with_guards;
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;
use crate::browser::session::TabState;
use crate::browser::view_transport::{MockTransport, install_test_transport};
use std::sync::Arc;

pub(crate) fn layout(width: f64, height: f64, seq: u64) -> BrowserAction {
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

pub(crate) fn doc(
    tab_id: &str,
    path: &str,
    edit_version: u64,
    dirty: bool,
    read_only: bool,
) -> LocalDocSnapshot {
    LocalDocSnapshot {
        tab_id: tab_id.to_string(),
        path: path.to_string(),
        edit_version,
        dirty,
        read_only,
        decision: None,
    }
}

pub(crate) fn clean_doc(tab_id: &str, path: &str) -> Vec<LocalDocSnapshot> {
    vec![doc(tab_id, path, 0, false, false)]
}

pub(crate) fn decision(tab_id: &str, edit_version: u64, decision: &str) -> LocalDocDecision {
    LocalDocDecision {
        tab_id: tab_id.to_string(),
        edit_version,
        decision: decision.to_string(),
    }
}

pub(crate) struct LocalFixture {
    pub id: String,
    pub path: String,
}

pub(crate) fn main_with_mock(live: bool) -> (Harness, LeaseRef, Arc<MockTransport>) {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let mock = MockTransport::new(live);
    install_test_transport(&h.service, mock.clone());
    (h, lease, mock)
}

pub(crate) fn request_and_open_local(
    h: &Harness,
    lease: &LeaseRef,
    grant: &BrowserLocalGrant,
    request_id: &str,
) -> LocalFixture {
    h.events();
    let opened = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: request_id.to_string(),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: grant.grant_id.clone(),
                },
            },
        )
        .unwrap();
    let tab_id = opened.tab_id.expect("local tab id");
    let opened = h.apply(
        "main",
        lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(tab_id.clone()),
            grant_id: grant.grant_id.clone(),
            request_id: None,
        }),
    );
    assert!(opened.accepted, "local open failed: {opened:?}");
    let tab = h.tab("main", lease, &tab_id).expect("local tab");
    let local = tab.local.expect("local state");
    LocalFixture {
        id: tab_id,
        path: local.path,
    }
}

pub(crate) fn open_local(h: &Harness, lease: &LeaseRef, name: &str, content: &str) -> LocalFixture {
    let grant = h.grant_local("main", name, content);
    request_and_open_local(h, lease, &grant, &format!("local-req-{name}"))
}

/// Create and open a read-only temp-copy local tab. Returns the fixture, its
/// first preview token and the backing owned temp path.
pub(crate) fn open_temp_local(
    h: &Harness,
    lease: &LeaseRef,
    name: &str,
    content: &str,
) -> (LocalFixture, String, String) {
    let temp = crate::viewer::create_temp(name, content.as_bytes()).unwrap();
    let grant = h
        .service
        .local_grant(
            "main",
            &temp.path,
            "mail-attachment",
            Some("mail-attachment"),
            Some("temp-grant"),
        )
        .unwrap();
    let fixture = request_and_open_local(h, lease, &grant, &format!("temp-req-{name}"));
    let tab = h.tab("main", lease, &fixture.id).expect("temp local tab");
    let token = tab
        .local
        .and_then(|local| local.preview)
        .expect("temp preview")
        .token;
    (fixture, token, temp.path)
}

pub(crate) fn group_tab_ids(h: &Harness, lease: &LeaseRef) -> Vec<String> {
    ids_of(h, "main", lease)
}

pub(crate) fn ids_of(h: &Harness, caller: &str, lease: &LeaseRef) -> Vec<String> {
    h.snapshot(caller, lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect()
}

pub(crate) fn owners(h: &Harness, tab_id: &str) -> Vec<String> {
    let inner = h.service.lock();
    inner
        .session
        .groups
        .iter()
        .filter(|group| group.tabs.iter().any(|tab| tab.id == tab_id))
        .map(|group| group.window_label.clone())
        .collect()
}

pub(crate) fn assert_single_owner(h: &Harness, tab_id: &str, window: &str) {
    assert_eq!(
        owners(h, tab_id),
        vec![window.to_string()],
        "tab {tab_id} must have exactly one owner"
    );
}

pub(crate) fn pop_recent_closed(h: &Harness) -> Option<String> {
    h.service
        .lock()
        .history
        .as_mut()
        .unwrap()
        .pop_recent_closed()
        .unwrap()
        .map(|entry| entry.url)
}

pub(crate) fn active_local_sessions(h: &Harness) -> usize {
    h.service
        .lock()
        .local
        .clone()
        .map(|local| local.active_tabs())
        .unwrap_or(0)
}

pub(crate) fn pending_transfer_guards(h: &Harness) -> usize {
    with_guards(&h.service, |store| store.transfer_guards.len())
}

pub(crate) fn create_post_tab(h: &Harness, lease: &LeaseRef, url: &str) -> String {
    let created = h.apply(
        "main",
        lease,
        BrowserAction::Create {
            url: Some(url.to_string()),
            active: Some(false),
            pinned: None,
            background: None,
        },
    );
    assert!(created.accepted, "create post tab: {created:?}");
    let tab_id = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: url.to_string(),
        is_main_frame: true,
        method: Some("POST".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadCommitted {
        tab_id: tab_id.clone(),
        url: url.to_string(),
    });
    h.drive(DriverEvent::LoadFinished {
        tab_id: tab_id.clone(),
        url: url.to_string(),
    });
    let tab = h.tab("main", lease, &tab_id).expect("post tab");
    assert_eq!(tab.phase, TabPhase::Ready);
    tab_id
}

pub(crate) fn push_deferred(h: &Harness, group_window: &str, tab_id: &str, url: &str) {
    let mut inner = h.service.lock();
    let group_index = inner
        .session
        .groups
        .iter()
        .position(|group| group.window_label == group_window)
        .expect("main group");
    let mut tab = TabState::web(
        Some(url.to_string()),
        "Deferred".into(),
        TabPhase::Deferred,
        false,
        1.0,
    );
    tab.id = tab_id.to_string();
    tab.pending_url = Some(url.to_string());
    tab.nav_id = 1;
    inner.session.groups[group_index].tabs.push(tab);
    inner.session.bump();
}

pub(crate) fn create_blank(h: &Harness, lease: &LeaseRef) -> String {
    let created = h.apply(
        "main",
        lease,
        BrowserAction::Create {
            url: None,
            active: Some(false),
            pinned: None,
            background: None,
        },
    );
    assert!(created.accepted);
    created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string()
}

/// Mount the transfer's target window and report its measured layout, which
/// triggers the guarded commit.
pub(crate) fn mount_and_measure(
    h: &Harness,
    value: &serde_json::Value,
    mount_id: &str,
) -> (String, LeaseRef) {
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let mount = h.open_window(&target_window, mount_id, Some(&transfer_id));
    let lease = LeaseRef::from_mount(&mount);
    assert!(
        h.apply(&target_window, &lease, layout(900.0, 600.0, 1))
            .accepted
    );
    (target_window, lease)
}

pub(crate) fn prepare_main_transfer(
    h: &Harness,
    lease: &LeaseRef,
    tab_ids: Vec<String>,
    target: &str,
    docs: Vec<LocalDocSnapshot>,
) -> BrowserApplyResult {
    h.apply(
        "main",
        lease,
        BrowserAction::TransferPrepare {
            tab_ids,
            target: target.to_string(),
            docs,
        },
    )
}

/// Create a detached window containing one web tab (moved here for reuse by close tests).
pub(crate) fn detached_window_with_tab(h: &Harness) -> (LeaseRef, String, LeaseRef, String) {
    let mount = h.open_main();
    let main_lease = LeaseRef::from_mount(&mount);
    let t1 = h.open_url(&main_lease, "https://example.org/one", "One");
    let prepared = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![t1.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    assert!(prepared.accepted, "prepare transfer: {prepared:?}");
    let value = prepared.result.unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let target_window = value["targetWindow"].as_str().unwrap().to_string();
    let target_mount = h.open_window(&target_window, "mount-det", Some(&transfer_id));
    let target_lease = LeaseRef::from_mount(&target_mount);
    assert!(
        h.apply(&target_window, &target_lease, layout(900.0, 600.0, 1))
            .accepted
    );
    (main_lease, t1, target_lease, target_window)
}
