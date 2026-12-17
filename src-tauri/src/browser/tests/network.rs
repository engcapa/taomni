//! R03/R10/R04 service-layer tests: network gate versioning, fail-closed
//! revocation, preference fault handling and persistent site-data cleanup.
//!
//! The harness runs headless. Native driver calls are injected through
//! `BrowserService::test` (`set_proxy`/`block_network`/`clear_site_data` faults
//! and call observation) so failures never touch real WebKit, while the
//! service state machine, events, locks and download manager are real.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::Driver;
use crate::browser::model::*;
use crate::browser::network::{EgressMode, ResolvedEgress};
use crate::browser::platform::site::SitePaths;
use crate::browser::preferences::{self, PreferencesWriteOutcome};
use crate::browser::service::{RouteState, TestEvent};
use crate::proxy::AppProxyConfig;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BOUNDED: Duration = Duration::from_secs(10);
const URL_A: &str = "https://example.org/a";
const URL_B: &str = "https://example.org/b";

fn run_bounded<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("browser-net-test".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .unwrap();
    rx.recv_timeout(BOUNDED)
        .expect("browser network operation did not return within the bounded deadline")
}

fn direct_route() -> ResolvedEgress {
    ResolvedEgress::direct(EgressMode::None)
}

fn attach_driver(h: &Harness) {
    h.service.lock().driver = Some(Arc::new(Driver::new(h.paths.clone())));
}

/// Configure an isolated application proxy config path for this harness so
/// tests never read or write the user's real `proxy.json`.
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
fn app_proxy_preference_read_failure_returns_bounded_and_releases_locks() {
    // R10: the old `on_app_proxy_changed` error branch held the service lock
    // while calling `flush()` (which re-locks) and deadlocked while the caller
    // still held the main DB lock. The error path must return within the test
    // deadline and leave both locks/DB usable.
    let (mut h, elapsed) = run_bounded(|| {
        let mut h = Harness::new();
        let _path = app_proxy_config_path(&h);
        h.db.execute(
            "UPDATE browser_preferences SET schema_version = 8 WHERE id = 1",
            [],
        )
        .unwrap();
        let started = Instant::now();
        // No browser_open: never-opened case must take the same fail-closed path.
        h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
        let elapsed = started.elapsed();
        (h, elapsed)
    });
    assert!(
        elapsed < Duration::from_secs(2),
        "error path took {elapsed:?}"
    );

    // Service lock is reacquirable and the gate is closed with the error kept.
    {
        let inner = h.service.lock();
        match &inner.route {
            RouteState::Failed(error) => {
                assert_eq!(error.code, ErrorCode::Unsupported);
                assert_eq!(error.detail_id.as_deref(), Some("preferences-schema"));
            }
            other => panic!("expected failed route, got {other:?}"),
        }
        assert!(inner.admit_network().is_err());
    }
    // The main DB connection is still usable: the bad schema fails read, and
    // fixing the row restores read/write.
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap_err().code,
        ErrorCode::Unsupported
    );
    h.db.execute(
        "UPDATE browser_preferences SET schema_version = 1 WHERE id = 1",
        [],
    )
    .unwrap();
    let prefs = preferences::read_preferences(&h.db).unwrap();
    let mut fixed = prefs.clone();
    fixed.link_target = "system".into();
    assert!(matches!(
        preferences::write_preferences(&h.db, prefs.revision, &fixed).unwrap(),
        PreferencesWriteOutcome::Accepted(_)
    ));

    // The failure surfaces as a retryable notice instead of being swallowed.
    let events = h.events();
    let notice = notices(&events)
        .into_iter()
        .find(|(_, code, _)| code == "PROXY_FAILED")
        .expect("PROXY_FAILED notice");
    assert_eq!(notice.0, "main");
    assert_eq!(notice.2.as_deref(), Some("preferences-schema"));

    // After the config is fixed, a valid update/resolve reopens the gate.
    write_prefs_direct(&h, |prefs| {
        prefs.network.mode = "app".into();
        prefs.local_html.network.mode = "app".into();
    });
    let app_path = app_proxy_config_path(&h);
    write_app_proxy(&app_path, &app_proxy_direct());
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    assert!(admit_error(&h).is_none());
    let lease = LeaseRef::from_mount(&h.open_main());
    let accepted = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some(URL_A.into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    assert!(
        accepted.accepted,
        "navigation after recovery should be admitted"
    );
}

#[test]
fn uncommitted_custom_proxy_edits_keep_confirmed_route_and_driver_refusal_restores_it() {
    let h = Harness::new();
    attach_driver(&h);
    let _app_path = app_proxy_config_path(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, URL_A, "A");
    assert!(route_is_ready(&h));
    let confirmed_prefs = preferences::read_preferences(&h.db).unwrap();
    let confirmed_version = match &h.service.lock().route {
        RouteState::Ready(route) => route.version.clone(),
        other => panic!("expected ready route, got {other:?}"),
    };
    h.events();

    // Complete custom proxy with an unresolved vault reference: the edit is
    // rejected before any gate close; old config/route/old egress stay intact.
    let mut unresolved = confirmed_prefs.clone();
    unresolved.network.mode = "custom".into();
    unresolved.network.custom.host = "127.0.0.1".into();
    unresolved.network.custom.port = 3128;
    unresolved.network.custom.password_ref = "vault:missing".into();
    let err = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, confirmed_prefs.revision, &unresolved)
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ProxyFailed);
    assert_eq!(err.detail_id.as_deref(), Some("vault-password"));
    assert!(route_is_ready(&h));
    assert_eq!(
        match &h.service.lock().route {
            RouteState::Ready(route) => route.version.clone(),
            other => panic!("route changed on rejected edit: {other:?}"),
        },
        confirmed_version
    );
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
    assert_eq!(test_control(&h).block_calls, 0);
    assert!(test_control(&h).destroy_calls.is_empty());
    assert!(notices(&h.events()).is_empty());
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        confirmed_prefs.network.mode
    );

    // Stale revision (uncommitted edit): conflict without closing old egress.
    let mut stale_edit = confirmed_prefs.clone();
    stale_edit.network.mode = "custom".into();
    stale_edit.network.custom.host = "127.0.0.1".into();
    stale_edit.network.custom.port = 3128;
    stale_edit.network.custom.password_ref.clear();
    let conflict = h
        .service
        .write_preferences_flow(
            None,
            &h.db,
            &h.vault,
            confirmed_prefs.revision.saturating_sub(1),
            &stale_edit,
        )
        .unwrap();
    assert!(!conflict.accepted && conflict.conflict);
    assert!(route_is_ready(&h));
    assert_eq!(test_control(&h).block_calls, 0);
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );

    // Driver refuses a valid new route: the save fails, the old route is
    // restored and the stored preferences stay unchanged.
    test_control(&h)
        .proxy_apply_failures
        .push_back(BrowserError::new(ErrorCode::ProxyFailed, true).detail("driver-refused"));
    let outcome = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, confirmed_prefs.revision, &stale_edit)
        .unwrap_err();
    assert_eq!(outcome.detail_id.as_deref(), Some("driver-refused"));
    assert!(route_is_ready(&h), "old confirmed route must be restored");
    assert_eq!(
        match &h.service.lock().route {
            RouteState::Ready(route) => route.version.clone(),
            other => panic!("expected restored route, got {other:?}"),
        },
        confirmed_version
    );
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        confirmed_prefs.network.mode
    );
    // S04: a refused live route change restores the old route without
    // destroying views or losing the loaded page.
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    assert_eq!(tab.committed_url.as_deref(), Some(URL_A));
    assert_eq!(tab.pending_url, None);
    assert!(tab.error.is_none());
    assert!(test_control(&h).destroy_calls.is_empty());
    assert_eq!(test_control(&h).block_calls, 0);
    let events = h.events();
    assert!(
        notices(&events)
            .iter()
            .any(|(_, code, detail)| code == "PROXY_FAILED"
                && detail.as_deref() == Some("driver-refused"))
    );

    // Retry through the restored old route succeeds (no direct fallback).
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_A.into(),
        },
    );
    assert!(retried.accepted);
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Loading
    );
}

#[test]
fn incomplete_custom_proxy_save_blocks_old_direct_egress_and_retry_uses_new_route() {
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    write_app_proxy(&app_path, &app_proxy_direct());
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, URL_A, "A");
    assert!(route_is_ready(&h));
    h.events();

    // Save an incomplete custom proxy through the same write flow used by
    // `browser_apply preferences.write`: the config is accepted, old direct
    // egress is closed, and the route stays Failed (never interpreted as
    // direct because the proxy fields are empty).
    let current = preferences::read_preferences(&h.db).unwrap();
    let mut incomplete = current.clone();
    incomplete.network.mode = "custom".into();
    incomplete.network.custom.host.clear();
    incomplete.network.custom.port = 3128;
    incomplete.network.custom.password_ref.clear();
    let accepted = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, current.revision, &incomplete)
        .unwrap();
    assert!(accepted.accepted);
    let error = admit_error(&h).expect("empty custom proxy must stay blocked");
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("proxy-host"));
    assert!(matches!(h.service.lock().route, RouteState::Failed(_)));
    {
        let control = test_control(&h);
        assert!(control.block_calls >= 1);
        assert!(control.destroy_calls.contains(&tab_id));
    }
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    assert_eq!(tab.error.unwrap().detail_id.as_deref(), Some("proxy-host"));
    let events = h.events();
    assert!(
        notices(&events)
            .iter()
            .any(|(_, code, detail)| code == "PROXY_FAILED"
                && detail.as_deref() == Some("proxy-host"))
    );
    assert_eq!(
        preferences::read_preferences(&h.db)
            .unwrap()
            .network
            .custom
            .host,
        ""
    );

    // Fix the custom proxy: route is applied and only then becomes Ready; the
    // failed tab is not auto-reloaded. Explicit retry loads via the new route.
    let fixed_revision = preferences::read_preferences(&h.db).unwrap().revision;
    let mut fixed = incomplete.clone();
    fixed.revision = fixed_revision;
    fixed.network.custom.host = "127.0.0.1".into();
    fixed.network.custom.port = 3128;
    let accepted = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, fixed_revision, &fixed)
        .unwrap();
    assert!(accepted.accepted);
    assert!(route_is_ready(&h));
    match &h.service.lock().route {
        RouteState::Ready(route) => {
            assert_eq!(route.mode, EgressMode::Custom);
            assert_eq!(route.label, "http://127.0.0.1:3128");
        }
        other => panic!("expected ready custom route, got {other:?}"),
    }
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(
        tab.phase,
        TabPhase::Failed,
        "no auto reload after route recovery"
    );
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_A.into(),
        },
    );
    assert!(retried.accepted);
}

#[test]
fn initial_route_failure_never_marks_ready_and_recovers_via_valid_update() {
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    write_app_proxy(&app_path, &app_proxy_direct());
    write_prefs_direct(&h, |prefs| {
        prefs.network.mode = "app".into();
        prefs.local_html.network.mode = "app".into();
    });
    // Driver refuses the very first route application.
    test_control(&h)
        .proxy_apply_failures
        .push_back(BrowserError::new(ErrorCode::ProxyFailed, true).detail("driver-refused"));
    let error = h.service.prepare_route(&h.db, &h.vault).unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("driver-refused"));
    assert!(
        !route_is_ready(&h),
        "must not mark Ready before driver confirms"
    );
    assert_eq!(
        admit_error(&h).unwrap().detail_id.as_deref(),
        Some("driver-refused")
    );
    assert!(
        test_control(&h).block_calls >= 1,
        "failed apply must block native egress"
    );

    // Preference-read failure during lazy resolution also fails closed and is
    // recorded, never silently treated as direct.
    h.db.execute(
        "UPDATE browser_preferences SET schema_version = 9 WHERE id = 1",
        [],
    )
    .unwrap();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(!route_is_ready(&h));
    assert_eq!(
        admit_error(&h).unwrap().detail_id.as_deref(),
        Some("preferences-schema")
    );
    h.db.execute(
        "UPDATE browser_preferences SET schema_version = 1 WHERE id = 1",
        [],
    )
    .unwrap();

    // A valid policy update later resolves and confirms a Ready route.
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    assert!(admit_error(&h).is_none());
}

#[test]
fn stale_route_results_cannot_overwrite_newer_lock_or_route() {
    let h = Harness::new();
    attach_driver(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, URL_A, "A");
    assert!(route_is_ready(&h));
    let ready_network_version = h.service.lock().network_version;

    // In-flight successful apply for version V...
    let stale_version = {
        let mut inner = h.service.lock();
        h.service.begin_route_apply_locked(&mut inner)
    };
    assert_eq!(
        admit_error(&h).unwrap().detail_id.as_deref(),
        Some("route-pending"),
        "Pending must block admission"
    );
    // ...a newer vault lock supersedes it.
    h.service.on_vault_locked();
    assert_eq!(
        admit_error(&h).unwrap().detail_id.as_deref(),
        Some("vault-locked")
    );
    // The stale success callback must not overwrite the lock with Ready.
    let committed = {
        let mut inner = h.service.lock();
        h.service
            .commit_route_apply_locked(&mut inner, stale_version, Ok(direct_route()))
    };
    assert!(committed.is_err());
    assert!(matches!(h.service.lock().route, RouteState::Failed(_)));
    assert_eq!(
        admit_error(&h).unwrap().detail_id.as_deref(),
        Some("vault-locked")
    );
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Failed
    );
    assert!(test_control(&h).block_calls >= 1);

    // Unlock re-checks policy and restores a new Ready route; a stale failure
    // from the old attempt must not overwrite it.
    h.service.apply_vault_unlocked(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    let newer_route = match &h.service.lock().route {
        RouteState::Ready(route) => route.clone(),
        other => panic!("expected ready route after unlock, got {other:?}"),
    };
    let newer_network_version = h.service.lock().network_version;
    assert!(newer_network_version > ready_network_version);
    let stale_failure = {
        let mut inner = h.service.lock();
        h.service.commit_route_apply_locked(
            &mut inner,
            stale_version,
            Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("stale-failure")),
        )
    };
    assert!(
        stale_failure.is_ok(),
        "stale failure must not overwrite newer Ready route"
    );
    match &h.service.lock().route {
        RouteState::Ready(route) => assert_eq!(route.version, newer_route.version),
        other => panic!("stale failure overwrote route: {other:?}"),
    }
    assert!(admit_error(&h).is_none());
}

#[test]
fn vault_lock_blocks_direct_egress_and_unlock_requires_explicit_retry() {
    let h = Harness::new();
    attach_driver(&h);
    let _app_path = app_proxy_config_path(&h);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, URL_A, "A");
    assert!(route_is_ready(&h));
    h.events();

    // Lock while egress is explicit direct (`none`): all background egress is
    // revoked regardless of route type.
    h.service.on_vault_locked();
    let error = admit_error(&h).expect("vault lock must close admission");
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("vault-locked"));
    assert!(error.retryable);
    assert!(h.service.download_proxy().is_err());
    let retry = h.service.prepare_route(&h.db, &h.vault).unwrap_err();
    assert_eq!(retry.detail_id.as_deref(), Some("vault-locked"));
    {
        let control = test_control(&h);
        assert!(control.block_calls >= 1);
        assert!(control.destroy_calls.contains(&tab_id));
    }
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));
    assert_eq!(
        tab.error.unwrap().detail_id.as_deref(),
        Some("vault-locked")
    );
    let events = h.events();
    assert!(
        events
            .iter()
            .any(|event| event.name == "browser://change" && event.payload["kind"] == "tab")
    );
    // New navigation/create while locked are rejected; closing remains allowed.
    let err = h.apply_err(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_B.into(),
        },
    );
    assert_eq!(err.detail_id.as_deref(), Some("vault-locked"));
    let err = h.apply_err(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some(URL_B.into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    assert_eq!(err.detail_id.as_deref(), Some("vault-locked"));

    // Unlock re-validates the policy and reopens the gate for user retries,
    // without auto-reloading or re-showing the old page.
    let applies_before = test_control(&h).apply_calls.len();
    h.service.apply_vault_unlocked(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    assert!(admit_error(&h).is_none());
    assert!(test_control(&h).apply_calls.len() > applies_before);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed, "unlock must not auto-replay");
    assert_eq!(tab.pending_url.as_deref(), Some(URL_A));

    // Explicit retry succeeds through the re-validated direct route.
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_A.into(),
        },
    );
    assert!(retried.accepted);
}

#[test]
fn vault_unlock_recheck_failure_keeps_gate_closed_until_policy_fixed() {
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

    h.service.on_vault_locked();
    assert!(admit_error(&h).is_some());
    // The proxy config becomes unreadable while locked.
    std::fs::write(&app_path, "not json").unwrap();
    h.events();
    h.service.apply_vault_unlocked(&h.db, &h.vault, None);

    // Unlock re-check failed: still closed, with the real error, not direct.
    let error = admit_error(&h).expect("unlock re-check failure must stay closed");
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("app-proxy-config"));
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let tab_error = tab.error.unwrap();
    assert_eq!(tab_error.detail_id.as_deref(), Some("app-proxy-config"));
    assert!(tab_error.retryable);
    let events = h.events();
    assert!(
        notices(&events)
            .iter()
            .any(|(_, code, detail)| code == "PROXY_FAILED"
                && detail.as_deref() == Some("app-proxy-config"))
    );
    let err = h.apply_err(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_A.into(),
        },
    );
    assert_eq!(err.detail_id.as_deref(), Some("app-proxy-config"));

    // Fixing the policy reopens the gate; retry then loads via the new route.
    write_app_proxy(&app_path, &app_proxy_direct());
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);
    assert!(route_is_ready(&h));
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: URL_A.into(),
        },
    );
    assert!(retried.accepted);
}
