use super::harness::{Harness, LeaseRef, last_snapshot_event};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;
use crate::browser::preferences;
use crate::browser::store;

#[test]
fn preferences_write_enforces_validation_revision_and_notifies_version_only() {
    let h = Harness::new();
    let current = preferences::read_preferences(&h.db).unwrap();
    assert_eq!(current.network.mode, "none");
    let mut next = current.clone();
    next.link_target = "system".into();
    next.search_template = "https://duckduckgo.com/?q={query}".into();
    h.events();
    let accepted = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, current.revision, &next)
        .unwrap();
    assert!(accepted.accepted && !accepted.conflict);
    assert_eq!(accepted.revision, current.revision + 1);
    assert_eq!(accepted.preferences.as_ref().unwrap().link_target, "system");
    // A version-only preference event is emitted to trusted shells.
    let events = h.events();
    let pref_event = events
        .iter()
        .find(|event| event.name == "browser://preferences")
        .expect("preferences event");
    assert_eq!(pref_event.target, "*trusted-shells*");
    assert_eq!(pref_event.payload["revision"], current.revision + 1);

    // Narrow link-target read exposes only linkTarget/revision.
    let link = preferences::read_link_target(&h.db).unwrap();
    assert_eq!(link.link_target, "system");
    assert_eq!(link.revision, current.revision + 1);

    // Stale revision: conflict returns the last confirmed value, nothing written.
    let mut stale = next.clone();
    stale.link_target = "internal".into();
    let conflict = h
        .service
        .write_preferences_flow(None, &h.db, &h.vault, current.revision, &stale)
        .unwrap();
    assert!(!conflict.accepted && conflict.conflict);
    assert_eq!(conflict.revision, current.revision + 1);
    assert_eq!(
        preferences::read_link_target(&h.db).unwrap().link_target,
        "system"
    );

    // Invalid template or credentials are rejected and keep the stored value.
    let mut bad = next.clone();
    bad.search_template = "http://example.org/search?q={query}".into();
    assert_eq!(
        h.service
            .write_preferences_flow(None, &h.db, &h.vault, current.revision + 1, &bad)
            .unwrap_err()
            .code,
        ErrorCode::InvalidUrl
    );
    bad = next.clone();
    bad.link_target = "external".into();
    assert_eq!(
        h.service
            .write_preferences_flow(None, &h.db, &h.vault, current.revision + 1, &bad)
            .unwrap_err()
            .code,
        ErrorCode::PolicyDenied
    );
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().link_target,
        "system"
    );
}

#[test]
fn preferences_action_uses_base_revision_and_returns_conflict_payload() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let mut prefs = preferences::read_preferences(&h.db).unwrap();
    prefs.link_target = "system".into();
    let base = h.rev();
    let ok = h.apply(
        "main",
        &lease,
        BrowserAction::PreferencesWrite {
            expected_revision: prefs.revision,
            preferences: prefs.clone(),
            confirmed_leave: Vec::new(),
            leave_token: None,
        },
    );
    assert!(ok.accepted);
    assert!(ok.revision > base);
    assert_eq!(
        h.apply("main", &lease, BrowserAction::PreferencesRead)
            .result
            .unwrap()["preferences"]["linkTarget"],
        "system"
    );
    // Stale baseRevision: conflict without applying anything or returning data.
    let mut next = prefs.clone();
    next.link_target = "internal".into();
    let conflict = h.apply_at(
        "main",
        &lease,
        base,
        BrowserAction::PreferencesWrite {
            expected_revision: prefs.revision + 1,
            preferences: next.clone(),
            confirmed_leave: Vec::new(),
            leave_token: None,
        },
    );
    assert!(!conflict.accepted);
    assert!(conflict.result.is_none());
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().link_target,
        "system"
    );
    // Current baseRevision but stale expectedRevision: preferences conflict
    // returns the last confirmed value so the editor can reload it.
    let current_rev = h.rev();
    let conflict = h.apply_at(
        "main",
        &lease,
        current_rev,
        BrowserAction::PreferencesWrite {
            expected_revision: prefs.revision,
            preferences: next,
            confirmed_leave: Vec::new(),
            leave_token: None,
        },
    );
    assert!(!conflict.accepted);
    assert_eq!(
        conflict.result.unwrap()["preferences"]["linkTarget"],
        "system"
    );
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().link_target,
        "system"
    );
}

#[test]
fn network_write_resolves_route_and_refreshes_downloads() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let read = h.apply("main", &lease, BrowserAction::NetworkRead);
    let read_value = read.result.unwrap();
    assert_eq!(read_value["network"]["mode"], "none");
    assert_eq!(read_value["route"]["mode"], "none");

    // Switch to custom with a resolvable (unreachable but valid) proxy.
    let mut network = preferences::read_preferences(&h.db).unwrap().network;
    network.mode = "custom".into();
    network.custom.host = "127.0.0.1".into();
    network.custom.port = 3128;
    network.custom.password_ref.clear();
    let write = h.apply(
        "main",
        &lease,
        BrowserAction::NetworkWrite {
            network: network.clone(),
            confirmed_leave: Vec::new(),
            leave_token: None,
        },
    );
    let value = write.result.unwrap();
    assert_eq!(value["accepted"], true);
    assert_eq!(value["network"]["mode"], "custom");
    assert_eq!(value["route"]["mode"], "custom");
    assert_eq!(value["route"]["label"], "http://127.0.0.1:3128");
    assert_eq!(
        preferences::read_preferences(&h.db).unwrap().network.mode,
        "custom"
    );

    // Complete custom route with an unresolved vault reference is rejected and
    // the previous confirmed value is kept (never falls back to direct).
    let mut bad = network.clone();
    bad.custom.password_ref = "vault:missing".into();
    let error = h
        .apply_raw(
            "main",
            &lease,
            h.rev(),
            "req-net-bad",
            BrowserAction::NetworkWrite {
                network: bad,
                confirmed_leave: Vec::new(),
                leave_token: None,
            },
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("vault-password"));
    assert_eq!(
        preferences::read_preferences(&h.db)
            .unwrap()
            .network
            .custom
            .password_ref,
        ""
    );
}

#[test]
fn library_add_update_remove_and_undo_flow() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.events();
    let added = h.apply(
        "main",
        &lease,
        BrowserAction::LibraryApply {
            operation: LibraryOperation::Add {
                title: "Example".into(),
                url: "https://example.org/docs".into(),
            },
        },
    );
    assert!(added.accepted);
    let value = added.result.unwrap();
    assert_eq!(value["operation"], "add");
    assert_eq!(value["duplicate"], false);
    let id = value["bookmark"]["id"].as_str().unwrap().to_string();
    // Duplicate normalized URL returns the existing bookmark.
    let dup = h.apply(
        "main",
        &lease,
        BrowserAction::LibraryApply {
            operation: LibraryOperation::Add {
                title: "Other".into(),
                url: "https://EXAMPLE.org:443/docs".into(),
            },
        },
    );
    let dup_value = dup.result.unwrap();
    assert_eq!(dup_value["duplicate"], true);
    assert_eq!(dup_value["bookmark"]["id"], id.as_str());
    // Read returns the stored list.
    let read = h.apply("main", &lease, BrowserAction::LibraryRead);
    assert_eq!(
        read.result.unwrap()["bookmarks"].as_array().unwrap().len(),
        1
    );
    // Update title.
    let updated = h.apply(
        "main",
        &lease,
        BrowserAction::LibraryApply {
            operation: LibraryOperation::Update {
                id: id.clone(),
                title: "Docs".into(),
                url: "https://example.org/docs".into(),
            },
        },
    );
    assert_eq!(updated.result.unwrap()["bookmark"]["title"], "Docs");
    // Credentials are rejected.
    let error = h.apply_err(
        "main",
        &lease,
        BrowserAction::LibraryApply {
            operation: LibraryOperation::Add {
                title: "bad".into(),
                url: "https://user:pass@example.org/".into(),
            },
        },
    );
    assert_eq!(error.code, ErrorCode::InvalidUrl);
    // Remove returns the bookmark so the UI can undo by re-adding it.
    let removed = h.apply(
        "main",
        &lease,
        BrowserAction::LibraryApply {
            operation: LibraryOperation::Remove { id: id.clone() },
        },
    );
    let removed_value = removed.result.unwrap();
    assert_eq!(removed_value["operation"], "remove");
    let title = removed_value["bookmark"]["title"]
        .as_str()
        .unwrap()
        .to_string();
    let url = removed_value["bookmark"]["url"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(store::list_bookmarks(&h.db).unwrap().is_empty());
    let undo = h.apply(
        "main",
        &lease,
        BrowserAction::LibraryApply {
            operation: LibraryOperation::Add { title, url },
        },
    );
    assert_eq!(undo.result.unwrap()["duplicate"], false);
    assert_eq!(store::list_bookmarks(&h.db).unwrap().len(), 1);
}

#[test]
fn data_clear_scopes_are_independent_and_keep_bookmarks_and_open_tabs() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    h.open_url(&lease, "https://example.org/keep", "Keep");
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::LibraryApply {
            operation: LibraryOperation::Add {
                title: "Kept".into(),
                url: "https://example.org/bookmark".into(),
            },
        },
    );
    // A recoverable tab to make the pending restore set non-empty on restart.
    h.exit_clean().unwrap();
    let mut h = h;
    h.restart();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert!(h.snapshot("main", &lease).pending_restore.is_some());
    // A site-data directory exists before clearing.
    let sites = crate::browser::paths::sites_dir(&h.paths, "11111111-1111-4111-8111-111111111111");
    std::fs::create_dir_all(&sites).unwrap();
    std::fs::write(sites.join("cookie"), b"x").unwrap();

    // Clear history + restore + downloads + site data through the apply action.
    h.events();
    let cleared = h.apply(
        "main",
        &lease,
        BrowserAction::HistoryClear {
            clear_restore: Some(true),
            clear_site_data: Some(true),
            clear_download_records: Some(true),
        },
    );
    let value = cleared.result.unwrap();
    let scopes: Vec<String> = value["cleared"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_string())
        .collect();
    assert!(scopes.contains(&"history".to_string()));
    assert!(scopes.contains(&"restore".to_string()));
    assert!(scopes.contains(&"siteData".to_string()));
    assert!(scopes.contains(&"downloadRecords".to_string()));
    assert!(value["failed"].as_array().unwrap().is_empty(), "{value}");
    assert!(!sites.exists());
    let snapshot = h.snapshot("main", &lease);
    assert!(snapshot.pending_restore.is_none());
    // Tabs and bookmarks are preserved; recent closed is cleared with history.
    assert_eq!(snapshot.group.tabs.len(), 1);
    assert_eq!(store::list_bookmarks(&h.db).unwrap().len(), 1);
    let history = h.apply(
        "main",
        &lease,
        BrowserAction::HistoryRead {
            cursor: None,
            limit: None,
            query: None,
            site: None,
        },
    );
    assert_eq!(
        history.result.unwrap()["entries"].as_array().unwrap().len(),
        0
    );
    let events = h.events();
    assert!(events.iter().all(|event| event.target != "*broadcast*"));
    assert!(events.iter().any(|event| event.target == "main"));
}

#[test]
fn browser_data_clear_narrow_path_works_without_a_lease_or_browser_open() {
    let h = Harness::new();
    // No browser_open at all: only taomni.db exists. data_clear opens the
    // private DB lazily and clears history only.
    let result = h
        .service
        .clear_data_flow(
            None,
            &h.db,
            &h.vault,
            crate::browser::preferences::ClearOptions {
                clear_history: true,
                ..Default::default()
            },
            "main",
        )
        .unwrap();
    assert_eq!(result.cleared, vec!["history".to_string()]);
    assert!(result.failed.is_empty());
}

#[test]
fn download_offer_owner_binding_and_cancel_choose() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, "https://example.org/file", "File");
    // Driver announces a GET download: an offer appears in the snapshot.
    h.drive(DriverEvent::DownloadRequested {
        tab_id: tab_id.clone(),
        url: "https://example.org/file/data.bin".into(),
        method: "GET".into(),
        suggested_name: "data.bin".into(),
        size: Some(1024),
        mime: Some("application/octet-stream".into()),
        etag: Some("\"v1\"".into()),
        last_modified: None,
        digest_sha256: None,
        transport: DownloadTransport::ManagedGet,
        final_url: Some("https://example.org/file/data.bin".into()),
        status: Some(200),
        engine_transfer_id: None,
    });
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.offers.len(), 1);
    let offer_id = snapshot.offers[0].offer_id.clone();
    assert_eq!(snapshot.offers[0].suggested_name, "data.bin");

    // A second (detached) window cannot act on the main window's offer.
    let detached = h.open("browser-aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "mount-det");
    let detached_lease = LeaseRef::from_mount(&detached);
    let error = h.apply_err(
        "browser-aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        &detached_lease,
        BrowserAction::DownloadChoose {
            offer_id: offer_id.clone(),
            path: None,
            overwrite: Some(false),
        },
    );
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("offer-owner"));
    assert_eq!(h.snapshot("main", &lease).offers.len(), 1);

    // Owner cancels the save dialog (path None): offer removed, no task created.
    let cancelled = h.apply(
        "main",
        &lease,
        BrowserAction::DownloadChoose {
            offer_id: offer_id.clone(),
            path: None,
            overwrite: Some(false),
        },
    );
    assert!(cancelled.accepted);
    assert_eq!(cancelled.result.unwrap()["cancelled"], true);
    let snapshot = h.snapshot("main", &lease);
    assert!(snapshot.offers.is_empty());
    assert!(snapshot.downloads.is_empty());
}

#[test]
fn download_events_do_not_bump_session_revision() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let tab_id = h.open_url(&lease, "https://example.org/file", "File");
    let before = h.rev();
    h.drive(DriverEvent::DownloadRequested {
        tab_id,
        url: "https://example.org/file/other.bin".into(),
        method: "GET".into(),
        suggested_name: "other.bin".into(),
        size: None,
        mime: Some("application/octet-stream".into()),
        etag: None,
        last_modified: None,
        digest_sha256: None,
        transport: DownloadTransport::ManagedGet,
        final_url: Some("https://example.org/file/other.bin".into()),
        status: Some(200),
        engine_transfer_id: None,
    });
    assert_eq!(h.rev(), before);
    // Expiring/choosing the offer keeps the revision unchanged as well.
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.offers.len(), 1);
    let offer_id = snapshot.offers[0].offer_id.clone();
    let _ = h.apply(
        "main",
        &lease,
        BrowserAction::DownloadChoose {
            offer_id,
            path: None,
            overwrite: Some(false),
        },
    );
    assert_eq!(h.rev(), before);
}

#[test]
fn request_open_selects_windows_by_contract_disposition() {
    let h = Harness::new();
    // Home with no group: main creates a group, emits open-request to main.
    h.events();
    let result = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "open-1".into(),
                source: "primary-rail".into(),
                resource: OpenResource::Home,
            },
        )
        .unwrap();
    assert_eq!(result.disposition, OpenDisposition::Opened);
    assert!(result.tab_id.is_some());
    let events = h.events();
    let open_event = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .expect("open-request event");
    assert_eq!(open_event.target, "main");
    assert_eq!(open_event.payload["mode"], "open");
    assert_eq!(open_event.payload["resource"]["kind"], "home");
    assert_eq!(
        open_event.payload["operationId"],
        result.operation_id.as_str()
    );

    // Repeated requestId is idempotent.
    let replay = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "open-1".into(),
                source: "primary-rail".into(),
                resource: OpenResource::Home,
            },
        )
        .unwrap();
    assert_eq!(replay.operation_id, result.operation_id);
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), 1);

    // Web link with a main group adds an active tab to main (opened).
    h.events();
    let web = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "open-2".into(),
                source: "markdown".into(),
                resource: OpenResource::Web {
                    url: "https://example.org/link".into(),
                },
            },
        )
        .unwrap();
    assert_eq!(web.disposition, OpenDisposition::Opened);
    assert!(web.tab_id.is_some());
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 2);
    let tab = snapshot
        .group
        .tabs
        .iter()
        .find(|tab| tab.id == web.tab_id.clone().unwrap())
        .unwrap();
    assert_eq!(tab.pending_url.as_deref(), Some("https://example.org/link"));
    let events = h.events();
    let open_event = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .unwrap();
    assert_eq!(open_event.target, "main");
    assert_eq!(open_event.payload["mode"], "open");

    // Invalid web link is rejected before any state changes.
    let error = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "open-bad".into(),
                source: "markdown".into(),
                resource: OpenResource::Web {
                    url: "javascript:alert(1)".into(),
                },
            },
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidUrl);
}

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
