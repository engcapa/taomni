//! P1 browser security boundary regressions, using the observable headless transport.

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;

#[test]
fn rejected_document_fails_closed_without_replacing_history_or_other_tabs() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let result = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/page".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = result.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    h.drive(DriverEvent::LoadCommitted {
        tab_id: tab_id.clone(),
        url: "https://example.org/page".into(),
    });
    h.drive(DriverEvent::LoadFinished {
        tab_id: tab_id.clone(),
        url: "https://example.org/page".into(),
    });
    use crate::browser::view_transport::{MockTransport, TransportCall, install_test_transport};
    let transport = MockTransport::new(true);
    transport.hold(&[&tab_id]);
    {
        let mut inner = h.service.lock();
        let (group, index) = inner.session.locate_tab(&tab_id).unwrap();
        inner.session.groups[group].tabs[index].view_ready = true;
    }
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 1);
    install_test_transport(&h.service, transport.clone());
    // A stale rejection from another native view must not change a ready tab.
    h.drive(DriverEvent::DocumentRejected {
        tab_id: tab_id.clone(),
        token: 999,
    });
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );
    assert!(
        !transport
            .calls()
            .contains(&TransportCall::DestroyView(tab_id.clone()))
    );
    h.drive(DriverEvent::HistoryChanged {
        tab_id: tab_id.clone(),
        can_go_back: true,
        can_go_forward: true,
    });
    // An earlier native LoadFailed with identical detail must not skip cleanup.
    h.drive(DriverEvent::LoadStarted {
        tab_id: tab_id.clone(),
        url: "https://example.org/next".into(),
        is_main_frame: true,
        method: None,
        user_gesture: true,
        is_redirect: false,
    });
    h.drive(DriverEvent::LoadFailed {
        tab_id: tab_id.clone(),
        url: "https://example.org/next".into(),
        is_main_frame: true,
        error: BrowserError::policy_denied("navigation-blocked"),
    });
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Failed
    );
    h.drive(DriverEvent::DocumentRejected {
        tab_id: tab_id.clone(),
        token: 1,
    });
    assert!(
        transport
            .calls()
            .contains(&TransportCall::DestroyView(tab_id.clone()))
    );
    assert!(!transport.held.lock().unwrap().contains(&tab_id));
    h.drive(DriverEvent::HistoryChanged {
        tab_id: tab_id.clone(),
        can_go_back: true,
        can_go_forward: true,
    });
    h.drive(DriverEvent::TitleChanged {
        tab_id: tab_id.clone(),
        title: "Untrusted document".into(),
    });
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(tab.phase, TabPhase::Failed);
    assert_eq!(tab.error.unwrap().code, ErrorCode::PolicyDenied);
    assert_ne!(tab.title, "Untrusted document");
    assert!(!tab.can_go_back && !tab.can_go_forward);
    assert_eq!(
        tab.committed_url.as_deref(),
        Some("https://example.org/page")
    );
    assert_eq!(
        h.snapshot("main", &lease).group.tabs[0].phase,
        TabPhase::Blank
    );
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
        1
    );
}

#[test]
fn detached_plugin_can_only_handoff_owned_read_only_mail_attachment() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let caller = "plugin-mail";
    let temp = crate::viewer::create_temp("attachment.html", b"<p>mail</p>").unwrap();
    let request_id = "mail-open";
    for source in ["local", "workspace", "remote-temp"] {
        let error = h
            .service
            .local_grant(caller, &temp.path, source, None, Some(request_id))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::PolicyDenied);
    }
    assert!(
        h.service
            .local_grant(caller, &temp.path, "mail-attachment", None, None)
            .is_err()
    );
    let ordinary = h.paths.data.join("unregistered.html");
    std::fs::write(&ordinary, "<p>not an attachment</p>").unwrap();
    assert!(
        h.service
            .local_grant(
                caller,
                ordinary.to_str().unwrap(),
                "mail-attachment",
                None,
                Some(request_id)
            )
            .is_err()
    );
    let grant = h
        .service
        .local_grant(
            caller,
            &temp.path,
            "mail-attachment",
            None,
            Some(request_id),
        )
        .unwrap();
    assert_eq!(grant.read_only_reason.as_deref(), Some("mail-attachment"));
    let request = |id: &str| BrowserOpenRequest {
        request_id: id.into(),
        source: "local-html".into(),
        resource: OpenResource::Local {
            grant_id: grant.grant_id.clone(),
        },
    };
    let before = h.rev();
    assert!(
        h.service
            .request_open(None, &h.db, &h.vault, caller, request("wrong-id"))
            .is_err()
    );
    assert!(
        h.service
            .request_open(None, &h.db, &h.vault, "plugin-other", request(request_id))
            .is_err()
    );
    assert_eq!(h.rev(), before);
    h.events();
    let result = h
        .service
        .request_open(None, &h.db, &h.vault, caller, request(request_id))
        .unwrap();
    let tab_id = result.tab_id.clone().unwrap();
    let events = h.events();
    let event = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .unwrap();
    assert_eq!(event.target, "main");
    let transferred = event.payload["resource"]["grantId"].as_str().unwrap();
    assert_ne!(transferred, grant.grant_id);
    let local_service = h.service.local_service();
    assert!(local_service.peek_grant(&grant.grant_id, caller).is_err());
    assert!(local_service.peek_grant(transferred, caller).is_err());
    assert_eq!(
        local_service.peek_grant(transferred, "main").unwrap().path,
        grant.path
    );
    let accepted = h.apply(
        "main",
        &lease,
        BrowserAction::LocalOpen(LocalOpenAction {
            tab_id: None,
            grant_id: transferred.into(),
            request_id: None,
        }),
    );
    assert!(accepted.accepted);
    let tab = h.tab("main", &lease, &tab_id).unwrap();
    let local = tab.local.unwrap();
    assert_eq!(local.source, "mail-attachment");
    assert_eq!(local.read_only_reason.as_deref(), Some("mail-attachment"));
    assert!(!local.needs_open && !local.allow_network);
    let replay = h
        .service
        .request_open(None, &h.db, &h.vault, caller, request(request_id))
        .unwrap();
    assert_eq!(replay.operation_id, result.operation_id);
    assert_eq!(replay.tab_id, result.tab_id);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), 2);
    drop(h);
    let _ = crate::viewer::release_temp(&temp.path);
}
