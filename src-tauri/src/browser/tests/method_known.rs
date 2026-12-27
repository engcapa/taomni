//! E2 method-known Core regressions: only trusted GET is replayable/restorable,
//! redirects never downgrade method, and frame events do not own top-level state.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;

fn create_blank(h: &Harness, lease: &LeaseRef) -> String {
    h.apply(
        "main",
        lease,
        BrowserAction::Create {
            url: None,
            active: Some(true),
            pinned: None,
            background: None,
        },
    )
    .result
    .unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string()
}

fn history_len(h: &Harness, lease: &LeaseRef) -> usize {
    h.apply(
        "main",
        lease,
        BrowserAction::HistoryRead {
            cursor: None,
            limit: None,
            query: None,
            site: None,
        },
    )
    .result
    .unwrap()["entries"]
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn unknown_method_never_records_history_or_replayable_retry_while_known_get_does() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = create_blank(&h, &lease);

    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/unknown".into(),
        is_main_frame: true,
        method: None,
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadCommitted {
        tab_id: tab_id.clone(),
        url: "https://example.org/unknown".into(),
    });
    h.drive(DriverEvent::LoadFinished {
        tab_id: tab_id.clone(),
        url: "https://example.org/unknown".into(),
    });
    assert_eq!(history_len(&h, &lease), 0);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);

    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/get".into(),
        is_main_frame: true,
        method: Some("GET".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadCommitted {
        tab_id: tab_id.clone(),
        url: "https://example.org/get".into(),
    });
    h.drive(DriverEvent::LoadFinished {
        tab_id: tab_id.clone(),
        url: "https://example.org/get".into(),
    });
    assert_eq!(history_len(&h, &lease), 1);

    // A failed trusted GET keeps a replayable retry target.
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/get-fail".into(),
        is_main_frame: true,
        method: Some("GET".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: tab_id.clone(),
        url: "https://example.org/get-fail".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Timeout, true).detail("timeout"),
    });
    let retry = h
        .tab("main", &lease, &tab_id)
        .unwrap()
        .retry
        .expect("retry target");
    assert!(retry.replayable);
    assert_eq!(retry.method.as_deref(), Some("GET"));
}

#[test]
fn post_unknown_redirect_and_frame_events_never_become_replayable_get() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = create_blank(&h, &lease);

    // A subframe POST/GET event is ignored by top-level attribution.
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/frame".into(),
        is_main_frame: false,
        method: Some("POST".into()),
        user_gesture: true,
        is_redirect: false,
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Blank);

    // Unknown top-level navigation followed by a redirect claiming GET stays
    // Unknown (never downgraded to a replayable GET).
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/start".into(),
        is_main_frame: true,
        method: None,
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/redirected".into(),
        is_main_frame: true,
        method: Some("GET".into()),
        user_gesture: true,
        is_redirect: true,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: tab_id.clone(),
        url: "https://example.org/redirected".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Timeout, true).detail("timeout"),
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    let retry = tab.retry.expect("retry target");
    assert!(!retry.replayable);
    assert_eq!(retry.method, None);

    // POST redirect stays POST, never a GET.
    let post_tab = create_blank(&h, &lease);
    h.drive(DriverEvent::LoadStarted {
        tab_id: post_tab.clone(),
        url: "https://example.org/post".into(),
        is_main_frame: true,
        method: Some("POST".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadStarted {
        tab_id: post_tab.clone(),
        url: "https://example.org/post-redirected".into(),
        is_main_frame: true,
        method: Some("GET".into()),
        user_gesture: true,
        is_redirect: true,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: post_tab.clone(),
        url: "https://example.org/post-redirected".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Timeout, true).detail("timeout"),
    });
    let tab = h.tab("main", &lease, &post_tab).unwrap();
    let retry = tab.retry.expect("retry target");
    assert!(!retry.replayable);
    assert_eq!(retry.method.as_deref(), Some("POST"));
}

#[test]
fn explicit_unknown_same_pending_clears_prior_known_get() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = create_blank(&h, &lease);
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/conflict".into(),
        is_main_frame: true,
        method: Some("GET".into()),
        user_gesture: true,
        is_redirect: false,
    });
    // Method conflict on the same pending target must clear the earlier known GET.
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/conflict".into(),
        is_main_frame: true,
        method: Some("UNKNOWN".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: tab_id.clone(),
        url: "https://example.org/conflict".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Timeout, true).detail("timeout"),
    });
    let retry = h
        .tab("main", &lease, &tab_id)
        .unwrap()
        .retry
        .expect("retry");
    assert!(!retry.replayable);
}

#[test]
fn actual_commit_method_unknown_does_not_keep_prior_get() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = create_blank(&h, &lease);
    let url = "https://example.org/commit-conflict".to_string();
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: url.clone(),
        is_main_frame: true,
        method: Some("GET".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadCommittedWithMethod {
        tab_id: tab_id.clone(),
        url: url.clone(),
        method: None,
    });
    h.drive(DriverEvent::LoadFinished {
        tab_id: tab_id.clone(),
        url,
    });
    let inner = h.service.lock();
    let tab = inner.session.tab(&tab_id).unwrap();
    assert!(!tab.committed_method_known);
    assert!(!crate::browser::transfer_ops::is_safe_get(tab));
}
