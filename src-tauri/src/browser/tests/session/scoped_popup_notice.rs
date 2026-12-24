//! The trusted passive popup message may not turn an already denied destination
//! into an external-open, retry, navigation, new tab, or exposed address.
use super::*;
use crate::browser::driver::DriverEvent;

#[test]
fn passive_window_refusal_keeps_scope_and_does_not_publish_a_destination() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab = h.open_url(&lease, "https://example.org/reading", "Reading");
    let epoch = h.service.lock().session.tab(&tab).unwrap().view_epoch;
    let before = h.snapshot("main", &lease).group;
    h.events();
    h.service.on_driver_event_from(
        Some(epoch),
        DriverEvent::PermissionDenied {
            tab_id: tab.clone(),
            kind: "local-address-scope".into(),
        },
    );
    h.service.on_driver_event_from(
        Some(epoch),
        DriverEvent::NewWindowBlocked {
            tab_id: tab.clone(),
            url: String::new(),
            reason: "popup".into(),
        },
    );
    let updates = h.events();
    let notices = updates
        .iter()
        .filter(|e| e.target == "main" && e.payload["kind"] == "notice")
        .collect::<Vec<_>>();
    assert!(
        notices
            .iter()
            .any(|e| e.payload["delta"]["code"] == "local-address-scope")
    );
    let popup = notices
        .iter()
        .find(|e| e.payload["delta"]["code"] == "popup-blocked")
        .unwrap();
    assert!(popup.payload["delta"]["url"].is_null());
    assert!(popup.payload["delta"]["action"].is_null());
    let after = h.snapshot("main", &lease).group;
    assert_eq!(after.active_tab_id, before.active_tab_id);
    assert_eq!(after.tabs.len(), before.tabs.len());
    h.service.on_driver_event_from(
        Some(epoch.wrapping_add(1)),
        DriverEvent::NewWindowBlocked {
            tab_id: tab,
            url: String::new(),
            reason: "popup".into(),
        },
    );
    assert!(!h.events().iter().any(|e| e.payload["kind"] == "notice"));
}
