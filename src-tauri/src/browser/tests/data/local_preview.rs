//! Local preview resource, network and owner lifetimes through the service.

use super::*;

#[test]
fn local_html_open_reload_network_and_reuse_flow() {
    let h = Harness::new();
    let grant = h.grant_local("main", "index.html", "<html><body>v1</body></html>");
    // request_open(local) routes to main and returns the authoritative tab id,
    // without consuming the grant.
    h.events();
    let opened = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "local-open-1".into(),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: grant.grant_id.clone(),
                },
            },
        )
        .unwrap();
    assert_eq!(opened.disposition, OpenDisposition::Opened);
    let tab_id = opened.tab_id.clone().expect("tab id");
    let events = h.events();
    let open_event = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .unwrap();
    assert_eq!(open_event.target, "main");
    assert_eq!(
        open_event.payload["resource"]["grantId"],
        grant.grant_id.as_str()
    );
    assert_eq!(open_event.payload["mode"], "open");

    // The tab exists as a local needsOpen entry; opening from the wrong window
    // does not consume the grant.
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.kind, TabKind::Local);
    assert!(tab.local.as_ref().unwrap().needs_open);
    assert!(tab.local.as_ref().unwrap().preview.is_none());

    // consume + open (tabId omitted: matched by canonical path within the caller group).
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: None,
            grant_id: grant.grant_id.clone(),
            request_id: Some("local-open-1".into()),
        }),
    );
    assert!(result.accepted);
    let value = result.result.unwrap();
    assert_eq!(value["tabId"], tab_id.as_str());
    let preview_url = value["local"]["preview"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(preview_url.contains("taomni-preview"));
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Ready);
    let local = tab.local.unwrap();
    assert!(!local.needs_open);
    assert!(!local.allow_network);
    assert!(local.allow_scripts);

    // Reuse: requesting the same file (with a fresh one-time grant) returns
    // the same tab, without a new tab.
    let fixture_path = h.paths.data.join("fixtures").join("index.html");
    let reuse_grant = h.grant_existing("main", &fixture_path);
    let again = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "local-open-2".into(),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: reuse_grant.grant_id.clone(),
                },
            },
        )
        .unwrap();
    assert_eq!(again.tab_id.as_deref(), Some(tab_id.as_str()));
    let before = h.snapshot("main", &lease).group.tabs.len();
    // request_open created the main group with the local tab, so open_main did
    // not add a blank page: reuse must not create another tab.
    assert_eq!(before, 1);
    // A consumed grant cannot be replayed.
    let replay_grant = h.grant_local("main", "index.html", "<html><body>v1</body></html>");
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(tab_id.clone()),
            grant_id: replay_grant.grant_id.clone(),
            request_id: None,
        }),
    );
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(tab_id.clone()),
            grant_id: replay_grant.grant_id.clone(),
            request_id: None,
        }),
    );
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("grant-unknown"));

    // Save + reload rotates the preview token.
    std::fs::write(
        h.paths.data.join("fixtures").join("index.html"),
        "<html><body>v2</body></html>",
    )
    .unwrap();
    let reloaded = h.apply(
        "main",
        &lease,
        BrowserAction::LocalReload {
            tab_id: tab_id.clone(),
        },
    );
    assert!(reloaded.accepted);
    let new_url = reloaded.result.unwrap()["local"]["preview"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(new_url, preview_url);

    // Enabling network uses the resolved route; disabling returns offline preview.
    let online = h.apply(
        "main",
        &lease,
        BrowserAction::LocalNetwork {
            tab_id: tab_id.clone(),
            allow: true,
        },
    );
    assert!(online.accepted);
    let local = h.tab("main", &lease, &tab_id).unwrap().local.unwrap();
    assert!(local.allow_network);
    assert!(local.preview.unwrap().allow_network);
    let offline = h.apply(
        "main",
        &lease,
        BrowserAction::LocalNetwork {
            tab_id: tab_id.clone(),
            allow: false,
        },
    );
    assert!(offline.accepted);
    let local = h.tab("main", &lease, &tab_id).unwrap().local.unwrap();
    assert!(!local.allow_network);
    assert!(!local.preview.unwrap().allow_network);
}

#[test]
fn local_network_proxy_failure_keeps_old_preview_and_notifies() {
    let h = Harness::new();
    let grant = h.grant_local("main", "index.html", "<html><body>v1</body></html>");
    let opened = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "local-open-1".into(),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: grant.grant_id.clone(),
                },
            },
        )
        .unwrap();
    let tab_id = opened.tab_id.unwrap();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(tab_id.clone()),
            grant_id: grant.grant_id.clone(),
            request_id: None,
        }),
    );
    let before = h.tab("main", &lease, &tab_id).unwrap().local.unwrap();
    // Save an incomplete custom local network route (allowed), then try to
    // enable network: must fail closed with PROXY_FAILED and keep the preview.
    let mut prefs = preferences::read_preferences(&h.db).unwrap();
    prefs.local_html.network.mode = "custom".into();
    prefs.local_html.network.custom.host = String::new();
    let _ = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, prefs.revision, &prefs)
        .unwrap();
    h.events();
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::LocalNetwork {
            tab_id: tab_id.clone(),
            allow: true,
        },
    );
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    let events = h.events();
    let notice = events
        .iter()
        .find(|event| event.payload["kind"] == "notice")
        .expect("proxy notice");
    assert_eq!(notice.target, "main");
    assert_eq!(notice.payload["delta"]["code"], "PROXY_FAILED");
    assert_eq!(notice.payload["delta"]["action"], "retry");
    let after = h.tab("main", &lease, &tab_id).unwrap().local.unwrap();
    assert!(!after.allow_network);
    assert_eq!(after.preview.unwrap().url, before.preview.unwrap().url);
}

#[test]
fn local_open_wrong_window_does_not_consume_grant() {
    let h = Harness::new();
    let grant = h.grant_local("main", "index.html", "<html><body>v1</body></html>");
    let opened = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "local-open-1".into(),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: grant.grant_id.clone(),
                },
            },
        )
        .unwrap();
    let tab_id = opened.tab_id.unwrap();
    // Detached window attempts to consume main's grant: rejected, not consumed.
    let detached = h.open("browser-bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "mount-det");
    let detached_lease = LeaseRef::from_mount(&detached);
    let error = h.apply_err(
        "browser-bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
        &detached_lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: None,
            grant_id: grant.grant_id.clone(),
            request_id: None,
        }),
    );
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("grant-owner"));
    // Main can still consume the same grant afterwards.
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let ok = h.apply(
        "main",
        &lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: Some(tab_id),
            grant_id: grant.grant_id.clone(),
            request_id: None,
        }),
    );
    assert!(ok.accepted);
    let _ = last_snapshot_event(&h.events(), "main");
}
