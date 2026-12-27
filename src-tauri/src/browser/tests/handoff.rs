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
    assert!(pending(&main.lease_id).is_empty());
    assert!(!ack("stale"));
    assert!(!h.service.lock().closing_windows.contains(&label));
    assert!(ack(&child.lease_id));
    assert!(read(&label, id, &child.lease_id, child.epoch, &child.group_id).is_none());
    assert!(h.service.lock().closing_windows.contains(&label));
    assert!(!ack(&child.lease_id));
    assert_eq!(pending(&main.lease_id), [id]);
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
    assert!(pending(&main.lease_id).is_empty());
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
