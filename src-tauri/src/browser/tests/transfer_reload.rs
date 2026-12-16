//! R05 non-live (destructive rebuild) transfer test: reload-impact
//! confirmation, POST stays in source, deferred tabs stay unloaded.

use super::guard_support::*;
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;
use crate::browser::view_transport::TransportCall;

#[test]
fn non_live_transfer_waits_for_reload_confirm_keeps_post_and_reloads_only_safe_get() {
    let (h, main_lease, mock) = main_with_mock(false);
    let t0 = ids_of(&h, "main", &main_lease)[0].clone();
    let a = h.open_url(&main_lease, "https://example.org/a", "A");
    h.service.lock().session.tab_mut(&a).unwrap().view_ready = true;
    mock.hold(&[a.as_str()]);
    let post = {
        let created = h.apply(
            "main",
            &main_lease,
            BrowserAction::Create {
                url: Some("https://example.org/post".into()),
                active: Some(false),
                pinned: None,
                background: None,
            },
        );
        let id = created.result.unwrap()["tabId"]
            .as_str()
            .unwrap()
            .to_string();
        h.drive(DriverEvent::LoadStarted {
            tab_id: id.clone(),
            url: "https://example.org/post".into(),
            is_main_frame: true,
            method: Some("POST".into()),
            user_gesture: true,
            is_redirect: false,
        });
        h.drive(DriverEvent::LoadCommitted {
            tab_id: id.clone(),
            url: "https://example.org/post".into(),
        });
        h.drive(DriverEvent::LoadFinished {
            tab_id: id.clone(),
            url: "https://example.org/post".into(),
        });
        h.service.lock().session.tab_mut(&id).unwrap().view_ready = true;
        mock.hold(&[id.as_str()]);
        id
    };
    let local_b = open_local(&h, &main_lease, "b.html", "<p>b</p>");
    let b = local_b.id;
    let b_path = local_b.path;
    let c = create_blank(&h, &main_lease);
    let d = "tab-deferred-d".to_string();
    push_deferred(&h, "main", &d, "https://example.org/d");
    assert!(
        h.apply(
            "main",
            &main_lease,
            BrowserAction::Select { tab_id: a.clone() }
        )
        .accepted
    );
    assert_eq!(
        ids_of(&h, "main", &main_lease),
        vec![
            t0.clone(),
            a.clone(),
            post.clone(),
            b.clone(),
            c.clone(),
            d.clone()
        ]
    );

    let prepared = prepare_main_transfer(
        &h,
        &main_lease,
        vec![a.clone(), post.clone(), b.clone(), c.clone(), d.clone()],
        "detached",
        vec![doc(&b, &b_path, 0, false, false)],
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let value = prepared.result.clone().unwrap();
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    assert_eq!(value["requiresReloadConfirm"], true);
    assert_eq!(value["destructive"], true);
    assert_eq!(
        value["reloadTabIds"].as_array().unwrap(),
        &vec![serde_json::Value::String(a.clone())]
    );
    assert_eq!(
        value["stayTabIds"].as_array().unwrap(),
        &vec![serde_json::Value::String(post.clone())]
    );
    assert_eq!(value["platformLeaveSupported"], true);
    let old_active_nav = h.service.lock().session.tab(&a).unwrap().nav_id;
    h.service.lock().session.load_schedule.test_loads.clear();

    // Target measures, but nothing is destroyed or moved until the shell
    // confirms the reload impact.
    let (target_window, target_lease) = mount_and_measure(&h, &value, "mount-nonlive");
    assert!(h.service.lock().session.transfer(&transfer_id).is_some());
    assert_eq!(ids_of(&h, "main", &main_lease).len(), 6);
    assert_eq!(
        h.snapshot("main", &main_lease)
            .group
            .active_tab_id
            .as_deref(),
        Some(a.as_str())
    );
    assert!(
        h.snapshot(&target_window, &target_lease)
            .group
            .tabs
            .is_empty()
    );
    let calls = mock.calls();
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(_)))
    );
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, TransportCall::MoveViews { .. }))
    );
    assert!(h.service.lock().session.tab(&a).unwrap().view_ready);

    // A newly blocked leave page at confirm time returns a structured blocked
    // result without mutating anything.
    mock.block_leave(&a, "example.org");
    let blocked = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferConfirm {
            transfer_id: transfer_id.clone(),
            confirmed_leave: vec![],
        },
    );
    let blocked_value = blocked.result.unwrap();
    assert_eq!(blocked_value["blocked"], true);
    assert_eq!(blocked_value["confirmed"], false);
    assert_eq!(blocked_value["leave"][0]["tabId"], a.as_str());
    assert!(h.service.lock().session.transfer(&transfer_id).is_some());
    assert!(h.service.lock().session.tab(&a).unwrap().view_ready);
    assert_eq!(ids_of(&h, "main", &main_lease).len(), 6);

    let confirmed = h.apply(
        "main",
        &main_lease,
        BrowserAction::TransferConfirm {
            transfer_id: transfer_id.clone(),
            confirmed_leave: vec![a.clone()],
        },
    );
    assert!(confirmed.accepted, "confirm: {confirmed:?}");
    assert_eq!(confirmed.result.unwrap()["committed"], true);
    assert!(h.service.lock().session.transfer(&transfer_id).is_none());
    assert_eq!(pending_transfer_guards(&h), 0);

    let main_snapshot = h.snapshot("main", &main_lease);
    assert_eq!(
        main_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![t0.as_str(), post.as_str()]
    );
    assert_eq!(
        main_snapshot.group.active_tab_id.as_deref(),
        Some(post.as_str())
    );
    let kept_post = main_snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.id == post)
        .unwrap();
    assert_eq!(kept_post.phase, TabPhase::Ready);
    assert_eq!(
        kept_post.committed_url.as_deref(),
        Some("https://example.org/post")
    );
    let target_snapshot = h.snapshot(&target_window, &target_lease);
    assert_eq!(
        target_snapshot
            .group
            .tabs
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec![a.as_str(), b.as_str(), c.as_str(), d.as_str()]
    );
    assert_eq!(
        target_snapshot.group.active_tab_id.as_deref(),
        Some(a.as_str())
    );
    let reloaded_a = target_snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.id == a)
        .unwrap();
    assert_eq!(reloaded_a.phase, TabPhase::Loading);
    assert_eq!(
        reloaded_a.pending_url.as_deref(),
        Some("https://example.org/a")
    );
    assert_eq!(reloaded_a.nav_id, old_active_nav + 1);
    let deferred_d = target_snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.id == d)
        .unwrap();
    assert_eq!(deferred_d.phase, TabPhase::Deferred);
    assert_eq!(deferred_d.nav_id, 1);
    for id in [&t0, &post] {
        assert_single_owner(&h, id, "main");
    }
    for id in [&a, &b, &c, &d] {
        assert_single_owner(&h, id.as_str(), &target_window);
    }
    let calls = mock.calls();
    let destroyed: Vec<&String> = calls
        .iter()
        .filter_map(|call| match call {
            TransportCall::DestroyView(id) => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(
        destroyed,
        vec![&a],
        "only safe GET A is rebuilt; POST stays"
    );
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, TransportCall::MoveViews { .. }))
    );
    for call in &calls {
        if let TransportCall::ProbeLeave { tab_ids } = call {
            assert_eq!(tab_ids, &vec![a.clone()]);
        }
    }
    let inner = h.service.lock();
    let post_tab = inner.session.tab(&post).unwrap();
    assert!(post_tab.view_ready);
    assert_eq!(post_tab.committed_method.as_deref(), Some("POST"));
    let a_tab = inner.session.tab(&a).unwrap();
    assert!(!a_tab.view_ready);
    assert_eq!(a_tab.phase, TabPhase::Loading);
    assert!(!inner.session.tab(&d).unwrap().view_ready);
    assert!(
        inner.session.load_schedule.test_loads.is_empty(),
        "no loads execute without an engine/test override; D stays deferred"
    );
    drop(inner);
    assert_eq!(active_local_sessions(&h), 0);
}
