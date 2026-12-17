//! S04 service-layer tests: view preservation vs confirmed rebuild on user
//! proxy switches, rollback accuracy, vault-lock immediacy with deferred pages
//! and method-aware retry targets.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::{Driver, DriverEvent};
use crate::browser::model::*;
use crate::browser::preferences;
use crate::browser::service::RouteState;
use crate::browser::service_prefs::PreferencesConfirmation;
use crate::browser::view_transport::{MockTransport, TransportCall, install_test_transport};
use std::path::PathBuf;
use std::sync::Arc;

const URL_A: &str = "https://example.org/a";
const URL_B: &str = "https://example.org/b";

fn attach_driver(h: &Harness) {
    h.service.lock().driver = Some(Arc::new(Driver::new(h.paths.clone())));
}

fn app_proxy_config_path(h: &Harness) -> PathBuf {
    let path = h.dir.path().join("config").join("proxy.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    h.service.lock().app_proxy_path = Some(path.clone());
    path
}

fn custom_network() -> BrowserNetworkPreferences {
    let mut network = BrowserNetworkPreferences::default();
    network.mode = "custom".into();
    network.custom.host = "127.0.0.1".into();
    network.custom.port = 3128;
    network.custom.password_ref.clear();
    network
}

fn incomplete_custom_network() -> BrowserNetworkPreferences {
    let mut network = custom_network();
    network.custom.host.clear();
    network
}

fn route_is_ready(h: &Harness) -> bool {
    let inner = h.service.lock();
    inner.route_applied_version == inner.network_version
        && matches!(inner.route, RouteState::Ready(_))
}

fn route_version(h: &Harness) -> String {
    match &h.service.lock().route {
        RouteState::Ready(route) => route.version.clone(),
        other => panic!("expected ready route, got {other:?}"),
    }
}

fn notices(h: &Harness) -> Vec<(String, String, Option<String>)> {
    h.events()
        .iter()
        .filter(|event| event.name == "browser://change" && event.payload["kind"] == "notice")
        .map(|event| {
            (
                event.target.clone(),
                event.payload["delta"]["code"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                event.payload["delta"]["detailId"]
                    .as_str()
                    .map(str::to_string),
            )
        })
        .collect()
}

fn test_control(h: &Harness) -> std::sync::MutexGuard<'_, crate::browser::service::TestControl> {
    h.service.test.lock().unwrap()
}

fn restart_required_failures(h: &Harness, count: usize) {
    let mut control = test_control(h);
    for _ in 0..count {
        control.proxy_apply_failures.push_back(
            BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-restart-required"),
        );
    }
}

fn setup_with_view(h: &Harness) -> (LeaseRef, String, Arc<MockTransport>) {
    attach_driver(h);
    let _app_path = app_proxy_config_path(h);
    let mock = MockTransport::new(true);
    install_test_transport(&h.service, mock.clone());
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, URL_A, "A");
    mock.hold(&[tab_id.as_str()]);
    (lease, tab_id, mock)
}

fn switch_to(
    h: &Harness,
    network: BrowserNetworkPreferences,
    confirmation: &PreferencesConfirmation,
) -> Result<BrowserPreferencesWriteResult, BrowserError> {
    let current = preferences::read_preferences(&h.db).unwrap();
    let mut next = current.clone();
    next.network = network;
    h.service.write_preferences_flow_confirmed(
        None,
        &h.db,
        &h.vault,
        current.revision,
        &next,
        confirmation,
    )
}

#[test]
fn live_proxy_switch_preserves_views_form_state_and_does_not_destroy() {
    let h = Harness::new();
    let (lease, tab_id, mock) = setup_with_view(&h);
    assert!(route_is_ready(&h));
    h.events();
    test_control(&h).apply_calls.clear();

    let accepted = switch_to(&h, custom_network(), &PreferencesConfirmation::default()).unwrap();
    assert!(accepted.accepted && !accepted.conflict);
    assert!(accepted.leave_required.is_none());
    assert!(route_is_ready(&h));
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        "custom"
    );

    // The previously loaded page (with any form input/scroll state) stays in
    // place: no probe, no block, no destroy, no failed/reload transition.
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(tab.committed_url.as_deref(), Some(URL_A));
    assert_eq!(tab.pending_url, None);
    assert!(tab.error.is_none());
    assert!(tab.retry.is_none());
    assert!(mock.calls().is_empty(), "live switch must not touch views");
    let control = test_control(&h);
    assert_eq!(control.block_calls, 0);
    assert!(control.destroy_calls.is_empty());
    assert_eq!(
        control.apply_calls.len(),
        1,
        "only the new route is applied"
    );
    drop(control);
    assert!(notices(&h).is_empty());
}

#[test]
fn rebuild_proxy_switch_requires_unknown_impact_confirmation_and_cancel_keeps_state() {
    let h = Harness::new();
    let (lease, tab_id, mock) = setup_with_view(&h);
    *mock.leave_supported.lock().unwrap() = false;
    let before = preferences::read_preferences(&h.db).unwrap();
    let before_version = route_version(&h);
    h.events();
    restart_required_failures(&h, 2);

    // First write: driver reports that live switching requires a rebuild and
    // the platform cannot probe leave -> Core asks for explicit impact
    // confirmation and mutates nothing.
    let first = switch_to(&h, custom_network(), &PreferencesConfirmation::default()).unwrap();
    assert!(!first.accepted && !first.conflict);
    let requirement = first.leave_required.clone().expect("leave required");
    assert_eq!(requirement.state, "unknown");
    assert!(!requirement.platform_leave_supported);
    assert_eq!(requirement.rebuild_views, vec![tab_id.clone()]);
    assert_eq!(requirement.items.len(), 1);
    assert_eq!(requirement.items[0].tab_id, tab_id);
    assert!(!requirement.token.is_empty());
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().revision,
        before.revision
    );
    assert_eq!(route_version(&h), before_version);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert!(
        mock.calls().iter().all(|call| !matches!(
            call,
            TransportCall::DestroyView(_) | TransportCall::HideWindow(_)
        )),
        "unconfirmed switch must not destroy or cover views"
    );
    assert_eq!(test_control(&h).block_calls, 0);
    assert!(test_control(&h).destroy_calls.is_empty());
    // Unconfirmed write did not notify a route failure or touch the gate.
    assert!(notices(&h).is_empty());

    // Confirmed retry binds to the same views/token and performs the rebuild.
    let confirmed = PreferencesConfirmation {
        confirmed_leave: vec![tab_id.clone()],
        leave_token: Some(requirement.token.clone()),
    };
    let accepted = switch_to(&h, custom_network(), &confirmed).unwrap();
    assert!(accepted.accepted && !accepted.conflict);
    assert!(route_is_ready(&h));
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        "custom"
    );
    assert!(
        mock.calls()
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(id) if id == &tab_id))
    );
    assert_eq!(
        mock.calls()
            .iter()
            .filter(|call| matches!(call, TransportCall::DestroyView(_)))
            .count(),
        1
    );
    let control = test_control(&h);
    assert!(control.block_calls >= 1);
    assert!(control.destroy_calls.contains(&tab_id));
    drop(control);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    let retry = tab.retry.expect("failed tab retains a retry target");
    assert_eq!(retry.method.as_deref(), Some("GET"));
    assert!(retry.replayable);
}

#[test]
fn rebuild_proxy_switch_respects_leave_guard_and_stale_confirmation() {
    let h = Harness::new();
    let (lease, tab_id, mock) = setup_with_view(&h);
    mock.block_leave(&tab_id, "https://example.org");
    h.events();
    restart_required_failures(&h, 3);

    let first = switch_to(&h, custom_network(), &PreferencesConfirmation::default()).unwrap();
    assert!(!first.accepted);
    let requirement = first.leave_required.clone().expect("leave required");
    assert_eq!(requirement.state, "needs-confirm");
    assert!(requirement.platform_leave_supported);
    assert_eq!(requirement.items[0].source, "https://example.org");
    assert!(
        mock.calls()
            .iter()
            .all(|call| !matches!(call, TransportCall::DestroyView(_)))
    );

    // A token from a different probe/request must not authorize the rebuild.
    let stale = PreferencesConfirmation {
        confirmed_leave: vec![tab_id.clone()],
        leave_token: Some("0000000000000000".into()),
    };
    let again = switch_to(&h, custom_network(), &stale).unwrap();
    assert!(!again.accepted);
    assert!(again.leave_required.is_some());
    assert_eq!(test_control(&h).block_calls, 0);
    assert!(test_control(&h).destroy_calls.is_empty());

    let confirmed = PreferencesConfirmation {
        confirmed_leave: vec![tab_id.clone()],
        leave_token: Some(requirement.token.clone()),
    };
    let accepted = switch_to(&h, custom_network(), &confirmed).unwrap();
    assert!(accepted.accepted);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    assert!(
        mock.calls()
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(id) if id == &tab_id))
    );
}

#[test]
fn incomplete_custom_proxy_save_failure_keeps_views_and_old_route() {
    let h = Harness::new();
    let (_lease, tab_id, mock) = setup_with_view(&h);
    let before_version = route_version(&h);
    h.events();
    // Allowed leave probe: no confirmation needed, but preference persistence
    // fails before any block/destroy (S04: failed persist must not lose forms).
    h.db.execute_batch(
        "CREATE TRIGGER block_browser_prefs_update BEFORE UPDATE ON browser_preferences \
         BEGIN SELECT RAISE(ABORT, 'injected-prefs-failure'); END;",
    )
    .unwrap();
    let error = switch_to(
        &h,
        incomplete_custom_network(),
        &PreferencesConfirmation::default(),
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageFailed);
    assert_eq!(route_version(&h), before_version);
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        "none"
    );
    assert_eq!(test_control(&h).block_calls, 0);
    assert!(test_control(&h).destroy_calls.is_empty());
    assert!(
        mock.calls()
            .iter()
            .all(|call| !matches!(call, TransportCall::DestroyView(_)))
    );
    let tab = h.tab("main", &_lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(tab.committed_url.as_deref(), Some(URL_A));
    assert!(tab.error.is_none());

    // Once persistence works the incomplete custom proxy saves and fails
    // closed: old egress is blocked and the view is rebuilt/destroyed.
    h.db.execute_batch("DROP TRIGGER block_browser_prefs_update;")
        .unwrap();
    let accepted = switch_to(
        &h,
        incomplete_custom_network(),
        &PreferencesConfirmation::default(),
    )
    .unwrap();
    assert!(accepted.accepted);
    assert!(!route_is_ready(&h));
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        "custom"
    );
    assert!(test_control(&h).block_calls >= 1);
    assert!(test_control(&h).destroy_calls.contains(&tab_id));
    let tab = h.tab("main", &_lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    assert_eq!(tab.error.unwrap().detail_id.as_deref(), Some("proxy-host"));
    assert!(
        notices(&h)
            .iter()
            .any(|(_, code, detail)| code == "PROXY_FAILED"
                && detail.as_deref() == Some("proxy-host"))
    );
}

#[test]
fn rebuild_route_apply_failure_restores_old_route_and_reports_accurate_state() {
    let h = Harness::new();
    let (lease, tab_id, mock) = setup_with_view(&h);
    let before_version = route_version(&h);
    h.events();
    {
        let mut control = test_control(&h);
        control.proxy_apply_failures.push_back(
            BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-restart-required"),
        );
        control
            .proxy_apply_failures
            .push_back(BrowserError::new(ErrorCode::ProxyFailed, true).detail("driver-refused"));
        // Third call restores the previous route.
    }
    // Allowed leave probe => rebuild proceeds without a prompt; the new route
    // is refused after the confirmed rebuild, so Core restores the old route.
    let error = switch_to(&h, custom_network(), &PreferencesConfirmation::default()).unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("driver-refused"));
    assert!(route_is_ready(&h));
    assert_eq!(route_version(&h), before_version);
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        "none"
    );
    assert!(test_control(&h).block_calls >= 1);
    assert!(test_control(&h).destroy_calls.contains(&tab_id));
    assert!(
        mock.calls()
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(id) if id == &tab_id))
    );
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    assert_eq!(
        tab.error.unwrap().detail_id.as_deref(),
        Some("driver-refused")
    );
    assert!(tab.retry.is_some_and(|retry| retry.replayable));
    assert!(
        notices(&h)
            .iter()
            .any(|(_, code, detail)| code == "PROXY_FAILED"
                && detail.as_deref() == Some("driver-refused"))
    );
}

#[test]
fn vault_lock_blocks_immediately_keeps_deferred_page_and_never_replays_on_unlock() {
    let h = Harness::new();
    let (lease, active_id, mock) = setup_with_view(&h);
    // A restored-but-not-selected page: deferred with its pending target.
    let deferred_id = h
        .apply(
            "main",
            &lease,
            BrowserAction::Create {
                url: None,
                active: Some(false),
                pinned: None,
                background: None,
            },
        )
        .result
        .unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    h.apply(
        "main",
        &lease,
        BrowserAction::Select {
            tab_id: active_id.clone(),
        },
    );
    {
        let mut inner = h.service.lock();
        let tab = inner.session.tab_mut(&deferred_id).unwrap();
        tab.pending_url = Some(URL_B.into());
        tab.nav_method = None;
        tab.nav_method_known = true;
        tab.phase = TabPhase::Deferred;
        tab.view_ready = false;
    }
    h.events();
    h.service.lock().session.load_schedule.test_loads.clear();
    test_control(&h).block_error =
        Some(BrowserError::new(ErrorCode::Unavailable, true).detail("network-block-failed"));

    h.service.on_vault_locked();
    assert!(matches!(h.service.lock().route, RouteState::Failed(_)));
    assert_eq!(
        h.service
            .lock()
            .admit_network()
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("vault-locked")
    );
    let control = test_control(&h);
    assert!(control.block_calls >= 1);
    assert!(control.destroy_calls.contains(&active_id));
    assert!(!control.destroy_calls.contains(&deferred_id));
    assert!(
        mock.calls()
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(id) if id == &active_id))
    );
    assert!(
        mock.calls()
            .iter()
            .any(|call| matches!(call, TransportCall::HideWindow(_)))
    );
    drop(control);
    // Block failure keeps the gate Failed and explicitly reports it.
    assert!(
        notices(&h)
            .iter()
            .any(|(_, code, detail)| code == "PROXY_FAILED"
                && detail.as_deref() == Some("network-block-failed"))
    );
    let active = h.tab("main", &lease, &active_id).unwrap();
    assert_eq!(active.phase, TabPhase::Failed);
    assert_eq!(
        active.error.unwrap().detail_id.as_deref(),
        Some("vault-locked")
    );
    assert_eq!(active.pending_url.as_deref(), Some(URL_A));
    let deferred = h.tab("main", &lease, &deferred_id).unwrap();
    assert_eq!(deferred.phase, TabPhase::Deferred);
    assert_eq!(deferred.pending_url.as_deref(), Some(URL_B));
    assert!(deferred.retry.is_none());
    assert!(h.service.lock().session.load_schedule.test_loads.is_empty());

    // Unlock re-validates the route but never replays the failed or deferred
    // pages. The deferred page loads only on explicit selection.
    test_control(&h).block_error = None;
    h.service.apply_vault_unlocked(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    assert_eq!(
        h.tab("main", &lease, &active_id).unwrap().phase,
        TabPhase::Failed
    );
    let deferred = h.tab("main", &lease, &deferred_id).unwrap();
    assert_eq!(deferred.phase, TabPhase::Deferred);
    assert_eq!(deferred.pending_url.as_deref(), Some(URL_B));
    assert!(h.service.lock().session.load_schedule.test_loads.is_empty());

    h.apply(
        "main",
        &lease,
        BrowserAction::Select {
            tab_id: deferred_id.clone(),
        },
    );
    let deferred = h.tab("main", &lease, &deferred_id).unwrap();
    assert_ne!(deferred.phase, TabPhase::Deferred);
    let loads = h.service.lock().session.load_schedule.test_loads.clone();
    assert_eq!(loads.len(), 1, "only the selected deferred page loads");
    assert_eq!(loads[0].tab_id, deferred_id);
}

#[test]
fn restored_deferred_page_stays_deferred_across_proxy_switch_and_lock() {
    let mut h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let first = h.open_url(&lease, URL_A, "A");
    let second = h.open_url(&lease, URL_B, "B");
    h.apply(
        "main",
        &lease,
        BrowserAction::Select {
            tab_id: first.clone(),
        },
    );
    h.exit_clean().unwrap();
    h.restart();
    attach_driver(&h);
    let _app_path = app_proxy_config_path(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let restored = h.apply(
        "main",
        &lease,
        BrowserAction::SessionRestore { generation: None },
    );
    assert!(restored.accepted);
    h.finish_load(&first, URL_A, "A");
    assert_eq!(
        h.tab("main", &lease, &first).unwrap().phase,
        TabPhase::Ready
    );
    let deferred = h.tab("main", &lease, &second).unwrap();
    assert_eq!(deferred.phase, TabPhase::Deferred);
    assert_eq!(deferred.pending_url.as_deref(), Some(URL_B));
    let loads_before = h.service.lock().session.load_schedule.test_loads.len();
    assert_eq!(loads_before, 1, "only the restored active page loads");

    // A live proxy switch preserves the active view and never wakes deferred.
    let accepted = switch_to(&h, custom_network(), &PreferencesConfirmation::default()).unwrap();
    assert!(accepted.accepted);
    assert_eq!(
        h.tab("main", &lease, &first).unwrap().phase,
        TabPhase::Ready
    );
    let deferred = h.tab("main", &lease, &second).unwrap();
    assert_eq!(deferred.phase, TabPhase::Deferred);
    assert_eq!(deferred.pending_url.as_deref(), Some(URL_B));
    assert_eq!(
        h.service.lock().session.load_schedule.test_loads.len(),
        loads_before
    );

    // Lock/unlock also keeps the deferred page unloaded and not replayed.
    h.service.on_vault_locked();
    assert_eq!(
        h.tab("main", &lease, &second).unwrap().phase,
        TabPhase::Deferred
    );
    assert_eq!(
        h.service.lock().session.load_schedule.test_loads.len(),
        loads_before
    );
    h.service.apply_vault_unlocked(&h.db, &h.vault, None);
    let deferred = h.tab("main", &lease, &second).unwrap();
    assert_eq!(deferred.phase, TabPhase::Deferred);
    assert_eq!(deferred.pending_url.as_deref(), Some(URL_B));
    assert!(deferred.retry.is_none());
    assert_eq!(
        h.service.lock().session.load_schedule.test_loads.len(),
        loads_before
    );
}

#[test]
fn retry_target_is_method_aware_for_get_post_and_unknown() {
    let h = Harness::new();
    attach_driver(&h);
    let _app_path = app_proxy_config_path(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);

    // GET: Create issued a known GET; a failed load keeps a replayable target.
    let get_tab = h.open_url(&lease, URL_A, "A");
    h.drive(DriverEvent::LoadStarted {
        tab_id: get_tab.clone(),
        url: "https://example.org/get-fail".into(),
        is_main_frame: true,
        method: Some("GET".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: get_tab.clone(),
        url: "https://example.org/get-fail".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Timeout, true).detail("timeout"),
    });
    let tab = h.tab("main", &lease, &get_tab).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let retry = tab.retry.clone().expect("GET retry target");
    assert_eq!(retry.url, "https://example.org/get-fail");
    assert_eq!(retry.method.as_deref(), Some("GET"));
    assert!(retry.replayable);

    // POST: form submission failure records POST and is never replayed as GET.
    let post_tab = h
        .apply(
            "main",
            &lease,
            BrowserAction::Create {
                url: None,
                active: Some(false),
                pinned: None,
                background: None,
            },
        )
        .result
        .unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    h.drive(DriverEvent::LoadStarted {
        tab_id: post_tab.clone(),
        url: "https://example.org/checkout".into(),
        is_main_frame: true,
        method: Some("POST".into()),
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: post_tab.clone(),
        url: "https://example.org/checkout".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Timeout, true).detail("timeout"),
    });
    let tab = h.tab("main", &lease, &post_tab).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let retry = tab.retry.clone().expect("POST target present for UI note");
    assert_eq!(retry.method.as_deref(), Some("POST"));
    assert!(!retry.replayable);
    // Rebuilding/retrying the POST target through Reload must not silently send
    // a fresh GET.
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::Reload {
            tab_id: post_tab.clone(),
        },
    );
    assert_eq!(error.detail_id.as_deref(), Some("replay-method"));
    assert_eq!(
        h.tab("main", &lease, &post_tab).unwrap().phase,
        TabPhase::Failed
    );

    // Unknown method (engine did not report one): no safe replay either.
    let unknown_tab = h
        .apply(
            "main",
            &lease,
            BrowserAction::Create {
                url: None,
                active: Some(false),
                pinned: None,
                background: None,
            },
        )
        .result
        .unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    h.drive(DriverEvent::LoadStarted {
        tab_id: unknown_tab.clone(),
        url: "https://example.org/unknown".into(),
        is_main_frame: true,
        method: None,
        user_gesture: false,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: unknown_tab.clone(),
        url: "https://example.org/unknown".into(),
        is_main_frame: true,
        error: BrowserError::new(ErrorCode::Unavailable, true).detail("network"),
    });
    let tab = h.tab("main", &lease, &unknown_tab).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let retry = tab
        .retry
        .clone()
        .expect("unknown target present for UI note");
    assert_eq!(retry.method, None);
    assert!(!retry.replayable);
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::Reload {
            tab_id: unknown_tab.clone(),
        },
    );
    assert_eq!(error.detail_id.as_deref(), Some("replay-method"));

    // A known GET failed page can be reloaded/retried.
    let reloaded = h.apply(
        "main",
        &lease,
        BrowserAction::Reload {
            tab_id: get_tab.clone(),
        },
    );
    assert!(reloaded.accepted);
    assert_ne!(
        h.tab("main", &lease, &get_tab).unwrap().phase,
        TabPhase::Failed
    );
}

#[test]
fn preference_save_failure_during_live_switch_restores_old_route_without_rebuild() {
    let h = Harness::new();
    let (lease, tab_id, mock) = setup_with_view(&h);
    let before_version = route_version(&h);
    h.events();
    test_control(&h).apply_calls.clear();
    h.db.execute_batch(
        "CREATE TRIGGER block_browser_prefs_update BEFORE UPDATE ON browser_preferences \
         BEGIN SELECT RAISE(ABORT, 'injected-prefs-failure'); END;",
    )
    .unwrap();
    let error = switch_to(&h, custom_network(), &PreferencesConfirmation::default()).unwrap_err();
    assert_eq!(error.code, ErrorCode::StorageFailed);
    h.db.execute_batch("DROP TRIGGER block_browser_prefs_update;")
        .unwrap();

    // Old route was restored by a driver call; no view was blocked/destroyed
    // and the loaded page stays Ready (no form/scroll loss).
    assert!(route_is_ready(&h));
    assert_eq!(route_version(&h), before_version);
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        "none"
    );
    let control = test_control(&h);
    assert_eq!(control.block_calls, 0);
    assert!(control.destroy_calls.is_empty());
    assert_eq!(
        control.apply_calls.len(),
        2,
        "new route then old route restore"
    );
    drop(control);
    assert!(mock.calls().is_empty());
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(tab.committed_url.as_deref(), Some(URL_A));
    assert!(tab.error.is_none());
}
