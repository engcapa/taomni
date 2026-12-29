use super::guard_support::{detached_window_with_tab, layout};
use super::harness::Harness;
use crate::browser::model::BrowserAction;
use crate::proxy::AppProxyConfig;
use std::collections::HashMap;

#[test]
fn app_proxy_token_binds_disk_and_browser_even_before_first_page() {
    let h = Harness::new();
    let path = h.dir.path().join("test-proxy.json");
    h.service.lock().app_proxy_path = Some(path.clone());
    let original = AppProxyConfig::default();
    let mut candidate = original.clone();
    candidate.host = "changed.invalid".into();
    let save = |token: Option<&str>| {
        h.service
            .save_app_proxy_config_approved(&h.db, &candidate, &path, token)
    };
    let preflight = || {
        h.service
            .app_proxy_change_preflight(&h.db, Some(&candidate), Some(&original))
    };
    let first = preflight().unwrap().unwrap();
    assert!(save(None).is_err());
    h.open_main();
    assert!(save(Some(&first.token)).is_err());
    assert!(!path.exists());
    let next = preflight().unwrap().unwrap();
    assert!(save(Some(&next.token)).unwrap());
    assert!(!save(None).unwrap());
    assert!(preflight().is_err());
    assert_eq!(AppProxyConfig::load_strict(&path).unwrap(), candidate);
}

#[test]
fn finalization_needs_the_current_windows_once_only_receipt() {
    let h = Harness::new();
    h.open_main();
    let value = h.service.exit_prepare(&[]).unwrap().result.unwrap();
    let id = value["operationId"].as_str().unwrap();
    h.service.exit_commit(id, &[], &[]).unwrap();
    assert!(!h.service.ack_exit_finalize("main", id, None));
    h.service.request_exit_finalize().unwrap();
    let nonce = h.service.lock().exit_finalize.as_ref().unwrap().pending["main"].clone();
    assert!(!h.service.ack_exit_finalize("main", id, Some("incorrect")));
    assert!(
        !h.service
            .ack_exit_finalize("browser-other", id, Some(&nonce))
    );
    h.service.request_exit_finalize().unwrap();
    assert!(h.service.ack_exit_finalize("main", id, Some(&nonce)));
    assert!(!h.service.ack_exit_finalize("main", id, Some(&nonce)));
}

#[test]
fn last_page_waits_for_source_and_only_target_can_claim_text() {
    let h = Harness::new();
    let (main, tab, child, label) = detached_window_with_tab(&h);
    h.apply("main", &main, layout(900.0, 600.0, 1));
    let value = h
        .apply(
            &label,
            &child,
            BrowserAction::TransferPrepare {
                tab_ids: vec![tab.clone()],
                target: "main".into(),
                docs: vec![],
            },
        )
        .result
        .unwrap();
    assert_eq!(value["status"], "committed");
    let id = value["transferId"].as_str().unwrap();
    // Simulate loss at the notification boundary, not a fabricated commit:
    // the real preceding transfer moved the tab and generated this receipt.
    let first = h
        .events()
        .into_iter()
        .find(|e| {
            e.target == label
                && e.payload["kind"] == "transfer"
                && e.payload["delta"]["transferId"] == id
                && e.payload["delta"]["status"] == "committed"
        })
        .unwrap();
    let read = |window: &str, transfer: &str, lease: &str, epoch: u64, group: &str| {
        h.service
            .pending_source_close_receipt(window, transfer, lease, epoch, group)
    };
    let receipt = read(&label, id, &child.lease_id, child.epoch, &child.group_id).unwrap();
    for key in [
        "transferId",
        "status",
        "sourceWindow",
        "sourceGroupId",
        "sourceLeaseId",
        "sourceEpoch",
        "movedTabIds",
        "stayTabIds",
    ] {
        assert_eq!(receipt[key], first.payload["delta"][key], "{key}");
    }
    assert!(read("main", id, &child.lease_id, child.epoch, &child.group_id).is_none());
    assert!(
        read(
            &label,
            "wrong",
            &child.lease_id,
            child.epoch,
            &child.group_id
        )
        .is_none()
    );
    assert!(read(&label, id, "wrong", child.epoch, &child.group_id).is_none());
    assert!(
        read(
            &label,
            id,
            &child.lease_id,
            child.epoch + 1,
            &child.group_id
        )
        .is_none()
    );
    assert!(read(&label, id, &child.lease_id, child.epoch, "other").is_none());
    assert!(h.events().is_empty()); // Reading has not acknowledged or closed anything.
    let ack = |lease: &str| {
        h.service.acknowledge_transfer(
            &label,
            id,
            lease,
            child.epoch,
            HashMap::from([(tab.clone(), "未提交".to_string())]),
        )
    };
    let pending = |lease: &str| h.service.pending_handoffs("main", &main.group_id, lease);
    let lookup = |label: &str, lease: &str, epoch: u64, group: &str, tab: &str| {
        h.service
            .pending_address_transfer(label, lease, epoch, group, tab)
    };
    let focused = || lookup("main", &main.lease_id, main.epoch, &main.group_id, &tab);
    assert_eq!(focused(), None);
    assert!(pending(&main.lease_id).is_empty());
    assert!(!ack("stale"));
    assert!(!h.service.lock().closing_windows.contains(&label));
    assert!(ack(&child.lease_id));
    assert!(read(&label, id, &child.lease_id, child.epoch, &child.group_id).is_none());
    assert!(h.service.lock().closing_windows.contains(&label));
    assert!(!ack(&child.lease_id));
    assert_eq!(pending(&main.lease_id), [id]);
    assert_eq!(focused().as_deref(), Some(id));
    assert_eq!(focused().as_deref(), Some(id));
    assert!(lookup(&label, &main.lease_id, main.epoch, &main.group_id, &tab).is_none());
    assert!(lookup("main", "stale", main.epoch, &main.group_id, &tab).is_none());
    assert!(lookup("main", &main.lease_id, main.epoch + 1, &main.group_id, &tab).is_none());
    assert!(lookup("main", &main.lease_id, main.epoch, "other", &tab).is_none());
    assert!(lookup("main", &main.lease_id, main.epoch, &main.group_id, "other").is_none());
    // A pending handoff is not proof that the user has selected that tab.
    let original = h
        .service
        .lock()
        .session
        .group_mut(&main.group_id)
        .unwrap()
        .active_tab_id
        .take();
    assert!(focused().is_none());
    h.service
        .lock()
        .session
        .group_mut(&main.group_id)
        .unwrap()
        .active_tab_id = original;
    assert!(pending("stale").is_empty());
    assert!(
        h.service
            .pending_handoffs(&label, &main.group_id, &main.lease_id)
            .is_empty()
    );
    let take = |lease: &str| {
        h.service
            .take_transfer_drafts("main", lease, main.epoch, id)
    };
    assert!(take("stale").is_none());
    assert_eq!(take(&main.lease_id).unwrap()[&tab], "未提交");
    assert!(take(&main.lease_id).is_none());
    assert!(focused().is_none());
    assert!(pending(&main.lease_id).is_empty());
}

#[test]
fn empty_main_retirement_and_a_returning_group_choose_one_destination_lease() {
    use super::harness::LeaseRef;
    for retire_first in [true, false] {
        let h = Harness::new();
        let initial = h.open_main();
        let main = LeaseRef::from_mount(&initial);
        let tab = initial.snapshot.group.active_tab_id.unwrap();
        let retire = || {
            h.service
                .retire_empty_main(&main.lease_id, main.epoch, &main.group_id)
                .unwrap()
        };
        assert!(!retire());
        let outbound = h
            .apply(
                "main",
                &main,
                BrowserAction::TransferPrepare {
                    tab_ids: vec![tab.clone()],
                    target: "detached".into(),
                    docs: vec![],
                },
            )
            .result
            .unwrap();
        let name = outbound["targetWindow"].as_str().unwrap();
        let transfer = outbound["transferId"].as_str().unwrap();
        let child = LeaseRef::from_mount(&h.open_window(name, "child", Some(transfer)));
        h.apply(name, &child, layout(800.0, 600.0, 1));
        assert!(h.service.acknowledge_transfer(
            "main",
            transfer,
            &main.lease_id,
            main.epoch,
            HashMap::new()
        ));
        assert!(h.snapshot("main", &main).group.tabs.is_empty());
        assert!(
            !h.service
                .retire_empty_main(&child.lease_id, child.epoch, &child.group_id)
                .unwrap()
        );
        assert!(
            !h.service
                .retire_empty_main(&main.lease_id, main.epoch, "stale")
                .unwrap()
        );
        assert!(
            !h.service
                .retire_empty_main(&main.lease_id, main.epoch + 1, &main.group_id)
                .unwrap()
        );
        if retire_first {
            assert!(retire());
        }
        let inbound = h
            .apply(
                name,
                &child,
                BrowserAction::TransferPrepare {
                    tab_ids: vec![tab.clone()],
                    target: "main".into(),
                    docs: vec![],
                },
            )
            .result
            .unwrap();
        let incoming = inbound["transferId"].as_str().unwrap();
        // A delayed timer must preserve the target of an in-flight merge.
        assert!(!retire());
        let receiver = if retire_first {
            LeaseRef::from_mount(&h.open_window("main", "receiver", None))
        } else {
            main.clone()
        };
        h.apply("main", &receiver, layout(800.0, 600.0, 2));
        assert_eq!(
            h.snapshot("main", &receiver).group.active_tab_id.as_deref(),
            Some(tab.as_str())
        );
        assert!(!retire());
        assert!(h.service.acknowledge_transfer(
            name,
            incoming,
            &child.lease_id,
            child.epoch,
            HashMap::from([(tab.clone(), "draft".into())])
        ));
        let take = |lease: &LeaseRef| {
            h.service
                .take_transfer_drafts("main", &lease.lease_id, lease.epoch, incoming)
        };
        if retire_first {
            assert_ne!(receiver.lease_id, main.lease_id);
            assert!(take(&main).is_none());
        }
        assert_eq!(take(&receiver).unwrap()[&tab], "draft");
        assert!(take(&receiver).is_none());
    }
}

/// Exercise the same source response as the renderer, and retain the original
/// close assertions after verifying that no early close was sent.
pub(super) fn settle_source(h: &Harness, label: &str) -> Vec<crate::browser::service::TestEvent> {
    let mut events = h.events();
    assert!(
        !events
            .iter()
            .any(|event| event.name == "browser://close" && event.target == label)
    );
    let receipt = events
        .iter()
        .find(|event| {
            event.target == label
                && event.payload["kind"] == "transfer"
                && event.payload["delta"]["status"] == "committed"
        })
        .unwrap();
    let data = &receipt.payload["delta"];
    assert_eq!(data["sourceWindow"], label);
    assert_eq!(receipt.payload["groupId"], data["sourceGroupId"]);
    assert_eq!(receipt.payload["epoch"], data["sourceEpoch"]);
    assert!(h.service.acknowledge_transfer(
        label,
        data["transferId"].as_str().unwrap(),
        data["sourceLeaseId"].as_str().unwrap(),
        data["sourceEpoch"].as_u64().unwrap(),
        HashMap::new()
    ));
    events.extend(h.events());
    events
}
