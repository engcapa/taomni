//! Core view-epoch idempotence: repeated ensure/load for the same navigation
//! generation preserves the epoch and already queued current events.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;

#[test]
fn idempotent_load_tab_view_keeps_epoch_and_queued_current_events() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/same".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let epoch = h.view_epoch(&tab_id);
    h.drive_from(
        Some(epoch),
        DriverEvent::LoadStarted {
            tab_id: tab_id.clone(),
            url: "https://example.org/same".into(),
            is_main_frame: true,
            method: Some("GET".into()),
            user_gesture: true,
            is_redirect: false,
        },
    );
    // A duplicate ensure/load for the same navigation generation must not
    // allocate a new epoch or discard queued current events.
    let loaded = {
        let mut inner = h.service.lock();
        crate::browser::session_tab_support::load_tab_view(&mut inner, None, &tab_id)
    };
    assert!(loaded);
    assert_eq!(h.view_epoch(&tab_id), epoch);
    h.drive_from(
        Some(epoch),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/same".into(),
        },
    );
    h.drive_from(
        Some(epoch),
        DriverEvent::LoadFinished {
            tab_id: tab_id.clone(),
            url: "https://example.org/same".into(),
        },
    );
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(
        tab.committed_url.as_deref(),
        Some("https://example.org/same")
    );
}
