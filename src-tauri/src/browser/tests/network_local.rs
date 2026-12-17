//! R03 service-layer tests: local HTML keeps its own proxy scope while global
//! app-proxy changes fail closed for browser egress and revoke only active
//! local transports in `app` mode.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::Driver;
use crate::browser::model::*;
use crate::browser::preferences::{self, PreferencesWriteOutcome};
use crate::browser::service::RouteState;
use crate::proxy::AppProxyConfig;
use std::sync::Arc;

fn attach_driver(h: &Harness) {
    h.service.lock().driver = Some(Arc::new(Driver::new(h.paths.clone())));
}

fn app_proxy_config_path(h: &Harness) -> std::path::PathBuf {
    let path = h.dir.path().join("config").join("proxy.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    h.service.lock().app_proxy_path = Some(path.clone());
    path
}

fn write_prefs(h: &Harness, mutate: impl FnOnce(&mut BrowserPreferences)) {
    let mut prefs = preferences::read_preferences(&h.db).unwrap();
    mutate(&mut prefs);
    let outcome = preferences::write_preferences(&h.db, prefs.revision, &prefs).unwrap();
    assert!(matches!(outcome, PreferencesWriteOutcome::Accepted(_)));
}

fn open_local_tab(h: &Harness, lease: &LeaseRef, name: &str) -> String {
    let grant = h.grant_local("main", name, "<html><body>qa</body></html>");
    let opened = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: format!("open-{name}"),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: grant.grant_id.clone(),
                },
            },
        )
        .unwrap();
    let tab_id = opened.tab_id.expect("local tab id");
    let result = h.apply(
        "main",
        lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(tab_id.clone()),
            grant_id: grant.grant_id,
            request_id: None,
        }),
    );
    assert!(result.accepted, "local open failed: {result:?}");
    tab_id
}

fn enable_local_network(h: &Harness, lease: &LeaseRef, tab_id: &str) {
    let result = h.apply(
        "main",
        lease,
        BrowserAction::LocalNetwork {
            tab_id: tab_id.to_string(),
            allow: true,
        },
    );
    assert!(result.accepted, "local network enable failed");
    let tab = h.tab("main", lease, tab_id).unwrap();
    let local = tab.local.unwrap();
    assert!(local.allow_network);
    assert!(local.preview.is_some());
}

#[test]
fn app_proxy_change_does_not_revoke_custom_local_preview_with_active_network() {
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    std::fs::write(&app_path, "not json").unwrap();
    write_prefs(&h, |prefs| {
        prefs.network.mode = "app".into();
        prefs.local_html.network.mode = "custom".into();
        prefs.local_html.network.custom.host = "127.0.0.1".into();
        prefs.local_html.network.custom.port = 3128;
        prefs.local_html.network.custom.password_ref.clear();
    });
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = open_local_tab(&h, &lease, "custom-local.html");
    enable_local_network(&h, &lease, &tab_id);

    // Global app proxy becomes unreadable/failed. Local HTML uses its own
    // custom proxy scope, so the active local preview must NOT be revoked.
    std::fs::write(&app_path, "not json").unwrap();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);

    assert!(matches!(h.service.lock().route, RouteState::Failed(_)));
    assert!(h.service.download_proxy().is_err());
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    let local = tab.local.unwrap();
    assert!(
        local.allow_network,
        "custom-scope local network stays enabled"
    );
    assert!(
        local.preview.is_some(),
        "custom-scope local preview stays mounted"
    );
}

#[test]
fn app_proxy_change_revokes_active_local_network_in_app_mode() {
    let h = Harness::new();
    attach_driver(&h);
    let app_path = app_proxy_config_path(&h);
    write_app_proxy_direct(&app_path);
    write_prefs(&h, |prefs| {
        prefs.network.mode = "app".into();
        prefs.local_html.network.mode = "app".into();
    });
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = open_local_tab(&h, &lease, "app-local.html");
    enable_local_network(&h, &lease, &tab_id);

    // The local preview follows the app proxy, so changing the global policy
    // revokes its transport (deferred, needs reopen) without losing the file;
    // no old-egress stream survives.
    std::fs::write(&app_path, "not json").unwrap();
    h.service.apply_app_proxy_changed(&h.db, &h.vault, None);

    assert!(matches!(h.service.lock().route, RouteState::Failed(_)));
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Deferred);
    let local = tab.local.expect("local state retained for reopen");
    assert!(local.needs_open, "preview must require explicit reopen");
    assert!(!local.allow_network);
    assert!(local.preview.is_none());
    assert!(
        !local.path.is_empty(),
        "file reference is kept; no file loss"
    );
}

fn write_app_proxy_direct(path: &std::path::Path) {
    let path = path.to_path_buf();
    AppProxyConfig::default().save(&path).unwrap();
}
