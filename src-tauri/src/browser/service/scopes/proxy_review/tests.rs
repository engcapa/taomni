use super::*;
use crate::{browser::tests::harness::Harness, proxy::editor::Area};
use std::cell::Cell;

fn selection() -> AppProxyConfig {
    AppProxyConfig {
        enabled: true,
        host: "127.0.0.1".into(),
        port: 8891,
        ..Default::default()
    }
}

#[test]
fn no_consumer_means_no_identity_no_browser_storage_and_no_legacy_approval() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let path = h.paths.config.join("taomni/proxy.json");
    let next = selection();
    {
        let _guard = rt.proxy_transition();
        assert!(rt.application_editor_locked("main", &h.generation).unwrap());
        assert!(
            rt.application_editor_locked("browser-unused", &h.generation)
                .is_err()
        );
        assert!(
            rt.application_editor_locked("plugin-mail", &h.generation)
                .is_err()
        );
        assert!(
            rt.application_editor_locked("main", "foreign-generation")
                .is_err()
        );
        assert!(!h.paths.data.join("browser").exists());
    }
    assert!(
        rt.with_editor::<()>("main", &h.db, Area::Application, true, |_, _, _, _| {
            panic!("legacy actor must never own application configuration")
        })
        .is_err()
    );
    assert!(
        rt.proxy_preflight_all(
            "main",
            &h.db,
            Some(&next),
            Some(&AppProxyConfig::default()),
            &path
        )
        .unwrap()
        .is_none()
    );
    assert!(
        rt.save_proxy_all("main", &h.db, &next, &path, Some("retired-scope"))
            .is_err()
    );
    assert!(!path.exists());
    assert!(
        rt.save_proxy_all("main", &h.db, &next, &path, None)
            .unwrap()
    );
    assert_eq!(AppProxyConfig::load_strict(&path).unwrap(), next);
    assert!(rt.peek_service().is_none());
    assert!(rt.all_services().is_empty());
    assert!(!h.paths.data.join("browser").exists());
}

#[test]
fn consumer_appearing_after_empty_preflight_vetoes_before_core_side_effects() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let path = h.paths.data.join("test-proxy.json");
    let next = selection();
    assert!(
        rt.proxy_preflight_all("main", &h.db, Some(&next), None, &path)
            .unwrap()
            .is_none()
    );
    rt.open_window(None, &h.db, &h.vault, "main", "physical", None, None, None)
        .unwrap();
    let _transition = rt.proxy_transition();
    let published = Cell::new(false);
    let result = rt.with_proxy_review_locked("main", &h.db, &next, &path, "edit", None, || {
        published.set(true);
        Ok(())
    });
    assert_eq!(result.unwrap_err(), "proxy-preflight-stale");
    assert!(!published.get() && !path.exists());
}

#[test]
fn matching_consumers_cannot_reuse_other_edits_or_replay_a_consumed_approval() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let path = h.paths.data.join("test-proxy.json");
    let next = selection();
    rt.open_window(None, &h.db, &h.vault, "main", "physical", None, None, None)
        .unwrap();
    let _transition = rt.proxy_transition();
    let review = |edit| {
        rt.proxy_preflight_locked("main", &h.db, Some(&next), None, &path, edit)
            .unwrap()
            .unwrap()
            .token
    };
    let original = review("original");
    assert_eq!(review("original"), original);
    assert_ne!(review("other"), original);
    let attempts = Cell::new(0);
    let publish = |edit| {
        rt.with_proxy_review_locked("main", &h.db, &next, &path, edit, Some(&original), || {
            attempts.set(attempts.get() + 1);
            Err::<(), _>("fixture-write-failed".into())
        })
    };
    assert_eq!(publish("other").unwrap_err(), "proxy-preflight-stale");
    assert_eq!(attempts.get(), 0);
    assert_eq!(publish("original").unwrap_err(), "fixture-write-failed");
    assert_eq!(publish("original").unwrap_err(), "proxy-preflight-stale");
    assert_eq!(attempts.get(), 1);
}

#[test]
fn a_vault_or_shutdown_veto_cannot_be_overridden_by_a_saved_review() {
    let h = Harness::new();
    let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
    let path = h.paths.data.join("test-proxy.json");
    rt.on_vault_locked();
    {
        let _transition = rt.proxy_transition();
        assert!(!rt.application_editor_locked("main", &h.generation).unwrap());
    }
    assert!(
        rt.proxy_preflight_all("main", &h.db, Some(&selection()), None, &path)
            .is_err()
    );
    assert!(
        rt.save_proxy_all("main", &h.db, &selection(), &path, None)
            .is_err()
    );
    {
        let mut registry = rt.registry.lock().unwrap();
        registry.vault_locked = false;
        registry.shutting_down = true;
    }
    assert!(
        rt.proxy_preflight_all("main", &h.db, Some(&selection()), None, &path)
            .is_err()
    );
    assert!(
        rt.save_proxy_all("main", &h.db, &selection(), &path, None)
            .is_err()
    );
    assert!(!path.exists() && rt.all_services().is_empty());
}
