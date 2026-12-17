//! R03/R10 service-layer tests: global app-proxy policy changes fail closed for
//! browser egress while dedicated browser routes stay independent.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::Driver;
use crate::browser::model::*;
use crate::browser::network::EgressMode;
use crate::browser::preferences::{self, PreferencesWriteOutcome};
use crate::browser::service::{RouteState, TestEvent};
use crate::browser::view_transport::{MockTransport, TransportCall, install_test_transport};
use crate::proxy::AppProxyConfig;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const URL_A: &str = "https://example.org/a";

fn attach_driver(h: &Harness) {
    h.service.lock().driver = Some(Arc::new(Driver::new(h.paths.clone())));
}

fn app_proxy_config_path(h: &Harness) -> PathBuf {
    let path = h.dir.path().join("config").join("proxy.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    h.service.lock().app_proxy_path = Some(path.clone());
    path
}

fn write_app_proxy(path: &Path, config: &AppProxyConfig) {
    let path = path.to_path_buf();
    config.save(&path).unwrap();
}

fn app_proxy_direct() -> AppProxyConfig {
    AppProxyConfig::default()
}

fn app_proxy_manual(port: u16) -> AppProxyConfig {
    AppProxyConfig {
        enabled: true,
        mode: "manual".into(),
        kind: "http".into(),
        host: "127.0.0.1".into(),
        port,
        ..Default::default()
    }
}

fn write_prefs_direct(
    h: &Harness,
    mutate: impl FnOnce(&mut BrowserPreferences),
) -> BrowserPreferences {
    let mut prefs = preferences::read_preferences(&h.db).unwrap();
    mutate(&mut prefs);
    let outcome = preferences::write_preferences(&h.db, prefs.revision, &prefs).unwrap();
    match outcome {
        PreferencesWriteOutcome::Accepted(saved) => saved,
        PreferencesWriteOutcome::Conflict(_) => panic!("preferences setup conflicted"),
    }
}

fn route_is_ready(h: &Harness) -> bool {
    let inner = h.service.lock();
    inner.route_applied_version == inner.network_version
        && matches!(inner.route, RouteState::Ready(_))
}

fn admit_error(h: &Harness) -> Option<BrowserError> {
    h.service.lock().admit_network().err()
}

fn notices(events: &[TestEvent]) -> Vec<(String, String, Option<String>)> {
    events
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

#[test]
fn app_proxy_failure_with_open_page_blocks_egress_and_recovers_on_explicit_retry() {
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    write_app_proxy(&app_path, &app_proxy_direct());
    write_prefs_direct(&h, |prefs| {
        prefs.network.mode = "app".into();
        prefs.local_html.network.mode = "app".into();
    });
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, URL_A, "A");
    assert!(route_is_ready(&h));
    h.events();

    // Global app proxy becomes invalid (e.g. enabled session with no session).
    std::fs::write(&app_path, "not json").unwrap();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);

    // Gate closed immediately for direct egress too; old page view torn down.
    let error = admit_error(&h).expect("gate must be closed after app proxy failure");
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("app-proxy-config"));
    assert!(matches!(h.service.lock().route, RouteState::Failed(_)));
    {
        let control = test_control(&h);
        assert!(control.block_calls >= 1, "native network must be blocked");
        assert!(
            control.destroy_calls.contains(&tab_id),
            "old view must be destroyed"
        );
    }
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    let tab_error = tab.error.expect("tab error");
    assert_eq!(tab_error.code, ErrorCode::ProxyFailed);
    assert_eq!(tab_error.detail_id.as_deref(), Some("app-proxy-config"));
    assert!(tab_error.retryable);
    let events = h.events();
    let notice = notices(&events)
        .into_iter()
        .find(|(_, code, _)| code == "PROXY_FAILED")
        .expect("PROXY_FAILED notice");
    assert_eq!(notice.0, "main");
    assert_eq!(notice.2.as_deref(), Some("app-proxy-config"));
    assert!(h.service.download_proxy().is_err());

    // New navigation/retry stays fail-closed while the policy is invalid.
    let err = h.apply_err(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_A.into(),
        },
    );
    assert_eq!(err.code, ErrorCode::ProxyFailed);
    assert_eq!(err.detail_id.as_deref(), Some("app-proxy-config"));
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Failed
    );

    // Fix the config (valid app proxy): the route becomes Ready only after
    // the driver confirms it, but nothing reloads automatically.
    write_app_proxy(&app_path, &app_proxy_manual(9));
    h.events();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    assert!(admit_error(&h).is_none());
    match &h.service.lock().route {
        RouteState::Ready(route) => {
            assert_eq!(route.mode, EgressMode::App);
            assert_eq!(route.label, "http://127.0.0.1:9");
        }
        other => panic!("expected ready app proxy route, got {other:?}"),
    }
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(
        tab.phase,
        TabPhase::Failed,
        "no silent replay after recovery"
    );
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    assert!(
        notices(&h.events()).is_empty(),
        "successful recovery must not notify failure"
    );

    // Explicit user retry goes through the newly confirmed route.
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_A.into(),
        },
    );
    assert!(retried.accepted, "explicit retry should be admitted");
    assert_ne!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Failed
    );
}

#[test]
fn dedicated_browser_proxy_not_overwritten_by_global_app_proxy_change() {
    // Opened case: browser follows a dedicated custom proxy while the global
    // app proxy changes (even to an invalid config). The confirmed browser
    // route and its open tab must stay untouched.
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    write_app_proxy(&app_path, &app_proxy_direct());
    let custom = write_prefs_direct(&h, |prefs| {
        prefs.network.mode = "custom".into();
        prefs.network.custom.host = "127.0.0.1".into();
        prefs.network.custom.port = 3128;
        prefs.network.custom.password_ref.clear();
        prefs.local_html.network.mode = "none".into();
    });
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, URL_A, "A");
    assert!(route_is_ready(&h));
    let route_version = match &h.service.lock().route {
        RouteState::Ready(route) => route.version.clone(),
        other => panic!("expected ready custom route, got {other:?}"),
    };
    h.events();

    std::fs::write(&app_path, "not json").unwrap();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);

    match &h.service.lock().route {
        RouteState::Ready(route) => assert_eq!(route.version, route_version),
        other => panic!("global app change overwrote dedicated route: {other:?}"),
    }
    assert!(admit_error(&h).is_none());
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert!(notices(&h.events()).is_empty());
    {
        let control = test_control(&h);
        assert_eq!(control.block_calls, 0);
        assert!(control.destroy_calls.is_empty());
    }
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        custom.network.mode
    );

    // Never-opened case: a global app change must not create a failed gate or
    // notice for a dedicated browser route; it stays lazily unresolved.
    let h2 = Harness::new();
    let app_path2 = app_proxy_config_path(&h2);
    std::fs::write(&app_path2, "not json").unwrap();
    write_prefs_direct(&h2, |prefs| {
        prefs.network.mode = "custom".into();
        prefs.network.custom.host = "127.0.0.1".into();
        prefs.network.custom.port = 3128;
        prefs.network.custom.password_ref.clear();
    });
    h2.events();
    h2.service.apply_app_proxy_changed(&h2.db, &h2.vault, None);
    assert!(matches!(h2.service.lock().route, RouteState::Unresolved));
    assert!(notices(&h2.events()).is_empty());
    // Explicit resolution still uses the dedicated custom route (not app proxy).
    let route = h2.service.prepare_route(&h2.db, &h2.vault).unwrap();
    assert_eq!(route.mode, EgressMode::Custom);
    assert_eq!(route.label, "http://127.0.0.1:3128");
}

#[test]
fn app_proxy_block_failure_stays_failed_and_preserves_deferred_page() {
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    write_app_proxy(&app_path, &app_proxy_direct());
    write_prefs_direct(&h, |prefs| {
        prefs.network.mode = "app".into();
        prefs.local_html.network.mode = "app".into();
    });
    let mock = MockTransport::new(true);
    install_test_transport(&h.service, mock.clone());
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let active_id = h.open_url(&lease, URL_A, "A");
    mock.hold(&[active_id.as_str()]);
    // A restored-but-not-selected deferred page with its pending target.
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
        tab.pending_url = Some("https://example.org/deferred".into());
        tab.nav_method_known = true;
        tab.phase = TabPhase::Deferred;
        tab.view_ready = false;
    }
    h.events();
    test_control(&h).block_error =
        Some(BrowserError::new(ErrorCode::Unavailable, true).detail("network-block-failed"));
    test_control(&h).apply_calls.clear();

    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);

    // Block failure keeps the gate closed; the new route is never applied on
    // top of unconfirmed old egress, and the failure is reported.
    let error = admit_error(&h).expect("blocked gate");
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("network-block-failed"));
    assert!(matches!(h.service.lock().route, RouteState::Failed(_)));
    assert!(test_control(&h).apply_calls.is_empty());
    {
        let control = test_control(&h);
        assert!(control.block_calls >= 1);
        assert!(control.destroy_calls.contains(&active_id));
        assert!(!control.destroy_calls.contains(&deferred_id));
    }
    let events = h.events();
    assert!(
        notices(&events)
            .iter()
            .any(|(_, code, detail)| code == "PROXY_FAILED"
                && detail.as_deref() == Some("network-block-failed"))
    );
    let active = h.tab("main", &lease, &active_id).unwrap();
    assert_eq!(active.phase, TabPhase::Failed);
    assert_eq!(active.pending_url.as_deref(), Some(URL_A));
    let deferred = h.tab("main", &lease, &deferred_id).unwrap();
    assert_eq!(deferred.phase, TabPhase::Deferred);
    assert_eq!(
        deferred.pending_url.as_deref(),
        Some("https://example.org/deferred")
    );
    assert!(deferred.retry.is_none());
    assert!(mock.calls().iter().any(
        |call| matches!(call, TransportCall::HideWindow(window) if window.as_str() == "main")
    ));

    // Once the native block succeeds, a later policy re-check resolves and
    // applies the route, but neither the failed nor the deferred page replays.
    test_control(&h).block_error = None;
    h.events();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    assert_eq!(
        h.tab("main", &lease, &active_id).unwrap().phase,
        TabPhase::Failed
    );
    let deferred = h.tab("main", &lease, &deferred_id).unwrap();
    assert_eq!(deferred.phase, TabPhase::Deferred);
    assert_eq!(
        deferred.pending_url.as_deref(),
        Some("https://example.org/deferred")
    );
}
