//! Caller-window lifecycle invalidation for open-request replay cache (B4).

use super::harness::{Harness, LeaseRef};
use crate::browser::model::*;

#[test]
fn caller_window_destroy_invalidates_caller_cache_without_target_state_change() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let caller = "plugin-mail";
    let request_id = "reuse-mail-attachment";
    let temp_a = crate::viewer::create_temp("mail-a.html", b"<p>mail a</p>").unwrap();
    let temp_b = crate::viewer::create_temp("mail-b.html", b"<p>mail b</p>").unwrap();
    let grant_a = h
        .service
        .local_grant(
            caller,
            &temp_a.path,
            "mail-attachment",
            None,
            Some(request_id),
        )
        .unwrap();
    let request = |source: &str, grant_id: &str| BrowserOpenRequest {
        request_id: request_id.into(),
        source: source.into(),
        resource: OpenResource::Local {
            grant_id: grant_id.into(),
        },
    };

    h.events();
    let first = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            request("local-html", &grant_a.grant_id),
        )
        .unwrap();
    let first_tab = first.tab_id.clone().unwrap();
    let events = h.events();
    let open = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .unwrap();
    assert_eq!(open.target, "main");
    let transferred_a = open.payload["resource"]["grantId"]
        .as_str()
        .unwrap()
        .to_string();
    let local = h.service.local_service();
    assert_eq!(
        local.peek_grant(&transferred_a, "main").unwrap().path,
        grant_a.path
    );

    let tabs_before: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    let rev_before = h.rev();

    // Destroy the caller window label only; the browser target window (main)
    // and its session/tabs stay alive and untouched.
    h.service.invalidate_open_request_caller(caller);
    assert_eq!(h.rev(), rev_before);
    let tabs_after: Vec<String> = h
        .snapshot("main", &lease)
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect();
    assert_eq!(tabs_after, tabs_before);
    assert!(h.tab("main", &lease, &first_tab).is_some());
    assert!(
        h.service
            .lock()
            .open_requests
            .iter()
            .all(|record| record.caller != caller)
    );

    // Recreate the same deterministic caller label with a new read-only Mail
    // attachment grant and the same request id: it must be a new operation,
    // not the destroyed caller instance's cached result.
    let grant_b = h
        .service
        .local_grant(
            caller,
            &temp_b.path,
            "mail-attachment",
            None,
            Some(request_id),
        )
        .unwrap();
    h.events();
    let second = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            request("local-html", &grant_b.grant_id),
        )
        .unwrap();
    assert_ne!(second.operation_id, first.operation_id);
    assert_ne!(second.tab_id.as_deref(), Some(first_tab.as_str()));
    let second_tab = second.tab_id.clone().unwrap();
    let events = h.events();
    let open = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .unwrap();
    assert_eq!(open.target, "main");
    let transferred_b = open.payload["resource"]["grantId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        local.peek_grant(&transferred_b, "main").unwrap().path,
        grant_b.path
    );
    assert_eq!(
        local
            .peek_grant(&transferred_b, "main")
            .unwrap()
            .read_only_reason
            .as_deref(),
        Some("mail-attachment")
    );
    assert!(local.peek_grant(&transferred_b, caller).is_err());
    assert!(local.peek_grant(&grant_b.grant_id, caller).is_err());
    let tab = h.tab("main", &lease, &second_tab).unwrap();
    let local_tab = tab.local.unwrap();
    assert_eq!(local_tab.source, "mail-attachment");
    assert_eq!(
        local_tab.read_only_reason.as_deref(),
        Some("mail-attachment")
    );
    assert!(!local_tab.allow_network);
    // The old target tab remains; the new operation did not overwrite it.
    assert!(h.tab("main", &lease, &first_tab).is_some());
    assert_eq!(
        local.peek_grant(&transferred_a, "main").unwrap().path,
        grant_a.path
    );

    // Exact replay for the new caller instance is still idempotent.
    let replay = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            request("local-html", &grant_b.grant_id),
        )
        .unwrap();
    assert_eq!(replay.operation_id, second.operation_id);
    assert_eq!(replay.tab_id, second.tab_id);

    // Old/foreign token payload for the same request id is a conflict and
    // changes no state; the old token is not resurrected.
    let tabs_now = h.snapshot("main", &lease).group.tabs.len();
    let rev_now = h.rev();
    let conflict = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            request("local-html", &transferred_a),
        )
        .unwrap_err();
    assert_eq!(conflict.code, ErrorCode::PolicyDenied);
    assert_eq!(conflict.detail_id.as_deref(), Some("request-conflict"));
    assert_eq!(h.rev(), rev_now);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), tabs_now);
    assert!(local.peek_grant(&transferred_a, "main").is_ok());

    drop(h);
    let _ = crate::viewer::release_temp(&temp_a.path);
    let _ = crate::viewer::release_temp(&temp_b.path);
}

#[test]
fn shell_handoff_moves_original_grant_and_rejects_a_changed_file_on_consume() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let caller = "browser-detached";
    let local = h.service.local_service();
    for round in 0..2 {
        let grant = h.grant_local(caller, "shell.htm", "<h1>authorized</h1>");
        let original = local.peek_grant(&grant.grant_id, caller).unwrap();
        let path = h.paths.data.join("fixtures").join("shell.htm");
        std::fs::rename(&path, path.with_extension(format!("old-{round}"))).unwrap();
        std::fs::write(&path, "<h1>different file at the same path</h1>").unwrap();
        let request = BrowserOpenRequest {
            request_id: format!("route-{round}"),
            source: "local-html".into(),
            resource: OpenResource::Local {
                grant_id: grant.grant_id.clone(),
            },
        };
        h.events();
        let route = || {
            h.service
                .request_open(None, &h.db, &h.vault, caller, request.clone())
                .unwrap()
        };
        let opened = route();
        let events = h.events();
        let event = events
            .iter()
            .find(|e| e.name == "browser://open-request")
            .unwrap();
        assert_eq!(event.target, "main");
        let token = event.payload["resource"]["grantId"].as_str().unwrap();
        assert_ne!(token, grant.grant_id);
        let received = local.peek_grant(token, "main").unwrap();
        assert_eq!(received.identity_key, original.identity_key);
        assert_eq!(received.expires_at, original.expires_at);
        assert!(local.peek_grant(&grant.grant_id, caller).is_err());
        assert!(local.peek_grant(token, caller).is_err());
        assert_eq!(route(), opened);
        assert!(h.events().is_empty());
        let failure = local
            .consume_grant(token, "main")
            .err()
            .expect("source changed");
        assert_eq!(failure.code, ErrorCode::SourceChanged);
        assert!(local.peek_grant(token, "main").is_err());
        let tabs = h.snapshot("main", &lease).group.tabs;
        assert_eq!(tabs.iter().filter(|t| t.kind == TabKind::Local).count(), 1);
        let tab = tabs.iter().find(|t| t.kind == TabKind::Local).unwrap();
        assert!(tab.local.as_ref().unwrap().preview.is_none());
    }
}
