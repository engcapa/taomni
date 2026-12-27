//! P1-REVIEW-2 regressions: sticky quarantine view epochs and exact
//! open-request replay/conflict boundaries (headless transport, no native).

use super::harness::{Harness, LeaseRef};
use crate::browser::driver::DriverEvent;
use crate::browser::model::*;

#[test]
fn rejected_view_epoch_retires_stale_callbacks_and_rebuild_keeps_token_scoped() {
    use crate::browser::view_transport::{MockTransport, TransportCall, install_test_transport};
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/page".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let epoch1 = h.view_epoch(&tab_id);
    assert!(epoch1 >= 1);
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadStarted {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
            is_main_frame: true,
            method: Some("GET".into()),
            user_gesture: true,
            is_redirect: false,
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadFinished {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::TitleChanged {
            tab_id: tab_id.clone(),
            title: "Original".into(),
        },
    );
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );

    let transport = MockTransport::new(true);
    transport.hold(&[&tab_id]);
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 7);
    transport.fail_next_destroy("main-thread-timeout");
    install_test_transport(&h.service, transport.clone());

    // A cleanup dispatch error/timeout must not fall back to unconditional
    // destroy: the rejected view stays held and Core fails closed.
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    assert!(!transport.held.lock().unwrap().is_empty());
    assert!(
        !transport
            .calls()
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(_)))
    );
    let failed = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(failed.phase, TabPhase::Failed);
    assert_eq!(
        failed.error.unwrap().detail_id.as_deref(),
        Some("navigation-blocked")
    );
    let epoch2 = h.view_epoch(&tab_id);
    assert!(epoch2 > epoch1);

    // Late callbacks from the rejected view generation cannot change the
    // failed state or crash it.
    h.drive_from(
        Some(epoch1),
        DriverEvent::ProcessTerminated {
            tab_id: tab_id.clone(),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/late".into(),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadFailed {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
            is_main_frame: true,
            error: BrowserError::unavailable("late"),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::TitleChanged {
            tab_id: tab_id.clone(),
            title: "Untrusted".into(),
        },
    );
    let still_failed = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(still_failed.phase, TabPhase::Failed);
    assert_eq!(still_failed.error.unwrap().code, ErrorCode::PolicyDenied);
    assert_eq!(
        still_failed.committed_url.as_deref(),
        Some("https://example.org/page")
    );
    assert_ne!(still_failed.title, "Untrusted");

    // Explicit retry starts a fresh Core view generation and keeps the user's
    // safe target; queued events from old generations are discarded.
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    assert!(retried.accepted);
    let epoch3 = h.view_epoch(&tab_id);
    assert!(epoch3 > epoch2);
    h.drive_from(
        Some(epoch2),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadFailed {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
            is_main_frame: true,
            error: BrowserError::new(ErrorCode::Timeout, true).detail("old-view"),
        },
    );
    h.drive_from(
        Some(epoch2),
        DriverEvent::TitleChanged {
            tab_id: tab_id.clone(),
            title: "Stale".into(),
        },
    );
    let loading = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(loading.phase, TabPhase::Loading);
    assert_eq!(
        loading.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert!(loading.error.is_none());

    // The old rejection token cannot destroy the successor view even if a
    // late rejection event carries the current epoch.
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 8);
    h.drive_from(
        Some(epoch3),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    assert!(
        !transport
            .calls()
            .iter()
            .any(|call| matches!(call, TransportCall::DestroyView(_)))
    );
    assert!(transport.held.lock().unwrap().contains(&tab_id));
    assert_eq!(h.view_epoch(&tab_id), epoch3);
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Loading
    );

    // The new view generation commits normally.
    h.drive_from(
        Some(epoch3),
        DriverEvent::LoadStarted {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
            is_main_frame: true,
            method: Some("GET".into()),
            user_gesture: true,
            is_redirect: false,
        },
    );
    h.drive_from(
        Some(epoch3),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    h.drive_from(
        Some(epoch3),
        DriverEvent::LoadFinished {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    h.drive_from(
        Some(epoch3),
        DriverEvent::TitleChanged {
            tab_id: tab_id.clone(),
            title: "Safe".into(),
        },
    );
    let ready = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(ready.phase, TabPhase::Ready);
    assert_eq!(
        ready.committed_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert_eq!(ready.title, "Safe");

    // Retired view callbacks cannot regress the ready successor.
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadFailed {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
            is_main_frame: true,
            error: BrowserError::unavailable("stale"),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    let final_tab = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(final_tab.phase, TabPhase::Ready);
    assert_eq!(final_tab.title, "Safe");
}

#[test]
fn open_request_replay_conflict_preserves_grants_and_owner_binding() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let caller = "plugin-mail";
    let temp_a = crate::viewer::create_temp("mail-a.html", b"<p>mail a</p>").unwrap();
    let temp_b = crate::viewer::create_temp("mail-b.html", b"<p>mail b</p>").unwrap();
    let request_id = "mail-open";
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
    let grant_b = h
        .service
        .local_grant(
            caller,
            &temp_b.path,
            "mail-attachment",
            None,
            Some("mail-open-2"),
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
    let transferred_a = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .unwrap()
        .payload["resource"]["grantId"]
        .as_str()
        .unwrap()
        .to_string();
    let local = h.service.local_service();
    assert!(local.peek_grant(&grant_a.grant_id, caller).is_err());
    assert_eq!(
        local.peek_grant(&transferred_a, "main").unwrap().path,
        grant_a.path
    );

    let rev_before = h.rev();
    let tabs_before = h.snapshot("main", &lease).group.tabs.len();
    h.events();
    // Same request id with a different attachment grant must be rejected
    // before peeking/consuming the new grant or touching session state.
    let conflict_grant = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            request("local-html", &grant_b.grant_id),
        )
        .unwrap_err();
    assert_eq!(conflict_grant.code, ErrorCode::PolicyDenied);
    assert_eq!(
        conflict_grant.detail_id.as_deref(),
        Some("request-conflict")
    );
    // Same original token but different source content is also a conflict.
    let conflict_source = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            request("local-html-other", &grant_a.grant_id),
        )
        .unwrap_err();
    assert_eq!(
        conflict_source.detail_id.as_deref(),
        Some("request-conflict")
    );
    // Same request id but different resource kind is a conflict.
    let conflict_resource = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            BrowserOpenRequest {
                request_id: request_id.into(),
                source: "local-html".into(),
                resource: OpenResource::Web {
                    url: "https://example.org/other".into(),
                },
            },
        )
        .unwrap_err();
    assert_eq!(
        conflict_resource.detail_id.as_deref(),
        Some("request-conflict")
    );
    assert_eq!(h.rev(), rev_before);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), tabs_before);
    assert!(h.events().is_empty());
    // The conflicting new grant was neither consumed nor rebound.
    assert_eq!(
        local.peek_grant(&grant_b.grant_id, caller).unwrap().path,
        grant_b.path
    );
    assert_eq!(
        local.peek_grant(&transferred_a, "main").unwrap().path,
        grant_a.path
    );

    // Exact replay of the original request still returns the original result
    // without consuming/rebinding anything or adding a tab.
    let replay = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            request("local-html", &grant_a.grant_id),
        )
        .unwrap();
    assert_eq!(replay.operation_id, first.operation_id);
    assert_eq!(replay.tab_id.as_deref(), Some(first_tab.as_str()));
    assert_eq!(h.rev(), rev_before);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), tabs_before);

    // The untouched second grant can still be used by a fresh request id and
    // remains a read-only, owner-bound mail attachment handoff.
    let second = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            caller,
            BrowserOpenRequest {
                request_id: "mail-open-2".into(),
                source: "local-html".into(),
                resource: OpenResource::Local {
                    grant_id: grant_b.grant_id.clone(),
                },
            },
        )
        .unwrap();
    let second_tab = second.tab_id.clone().unwrap();
    let events = h.events();
    let transferred_b = events
        .iter()
        .find(|event| event.name == "browser://open-request")
        .unwrap()
        .payload["resource"]["grantId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(local.peek_grant(&grant_b.grant_id, caller).is_err());
    let bound = local.peek_grant(&transferred_b, "main").unwrap();
    assert_eq!(bound.path, grant_b.path);
    assert_eq!(bound.read_only_reason.as_deref(), Some("mail-attachment"));
    assert_eq!(bound.source, "mail-attachment");
    let tab = h.tab("main", &lease, &second_tab).unwrap();
    let local_state = tab.local.unwrap();
    assert_eq!(
        local_state.read_only_reason.as_deref(),
        Some("mail-attachment")
    );
    assert!(!local_state.allow_network);
    assert!(h.tab("main", &lease, &first_tab).is_some());
    drop(h);
    let _ = crate::viewer::release_temp(&temp_a.path);
    let _ = crate::viewer::release_temp(&temp_b.path);
}

#[test]
fn open_request_replay_cache_is_caller_generation_and_window_scoped() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let open_web = |caller: &str, request_id: &str, url: &str, source: &str| {
        h.service
            .request_open(
                None,
                &h.db,
                &h.vault,
                caller,
                BrowserOpenRequest {
                    request_id: request_id.into(),
                    source: source.into(),
                    resource: OpenResource::Web { url: url.into() },
                },
            )
            .unwrap()
    };
    let first = open_web("main", "web-open", "https://example.org/one", "markdown");
    let first_tab = first.tab_id.clone().unwrap();
    let rev = h.rev();
    let tabs = h.snapshot("main", &lease).group.tabs.len();
    h.events();
    let conflict_url = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "web-open".into(),
                source: "markdown".into(),
                resource: OpenResource::Web {
                    url: "https://example.org/two".into(),
                },
            },
        )
        .unwrap_err();
    assert_eq!(conflict_url.detail_id.as_deref(), Some("request-conflict"));
    let conflict_source = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "web-open".into(),
                source: "markdown-other".into(),
                resource: OpenResource::Web {
                    url: "https://example.org/one".into(),
                },
            },
        )
        .unwrap_err();
    assert_eq!(
        conflict_source.detail_id.as_deref(),
        Some("request-conflict")
    );
    let conflict_home = h
        .service
        .request_open(
            None,
            &h.db,
            &h.vault,
            "main",
            BrowserOpenRequest {
                request_id: "web-open".into(),
                source: "markdown".into(),
                resource: OpenResource::Home,
            },
        )
        .unwrap_err();
    assert_eq!(conflict_home.detail_id.as_deref(), Some("request-conflict"));
    assert_eq!(h.rev(), rev);
    assert_eq!(h.snapshot("main", &lease).group.tabs.len(), tabs);
    assert!(h.events().is_empty());
    // Another caller using the same request id does not receive main's cache.
    let other = open_web(
        "browser-other",
        "web-open",
        "https://example.org/one",
        "markdown",
    );
    assert_ne!(other.operation_id, first.operation_id);
    assert_ne!(other.tab_id.as_deref(), Some(first_tab.as_str()));

    // Closing the target window invalidates cached results for that window.
    {
        let mut inner = h.service.lock();
        h.service.handle_window_destroyed(&mut inner, None, "main");
    }
    let remount = h.open_main();
    let lease = LeaseRef::from_mount(&remount);
    let after_close = open_web("main", "web-open", "https://example.org/one", "markdown");
    assert_ne!(after_close.operation_id, first.operation_id);
    assert_ne!(after_close.tab_id.as_deref(), Some(first_tab.as_str()));
    assert!(
        h.snapshot("main", &lease)
            .group
            .tabs
            .iter()
            .any(|tab| tab.id == after_close.tab_id.clone().unwrap())
    );

    // A profile generation change clears the cache as well.
    h.service
        .invalidate_generation(&format!("{}-next", h.generation));
    assert!(h.service.lock().open_requests.is_empty());
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let after_generation = open_web("main", "web-open", "https://example.org/one", "markdown");
    assert_ne!(after_generation.operation_id, after_close.operation_id);
    assert_ne!(after_generation.tab_id, after_close.tab_id);
    assert!(
        h.snapshot("main", &lease)
            .group
            .tabs
            .iter()
            .any(|tab| tab.id == after_generation.tab_id.clone().unwrap())
    );
}

#[test]
fn stale_rejection_epoch_still_token_cleans_old_view_without_polluting_successor() {
    use crate::browser::view_transport::{MockTransport, TransportCall, install_test_transport};
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let created = h.apply(
        "main",
        &lease,
        BrowserAction::Create {
            url: Some("https://example.org/page".into()),
            active: Some(true),
            pinned: None,
            background: None,
        },
    );
    let tab_id = created.result.unwrap()["tabId"]
        .as_str()
        .unwrap()
        .to_string();
    let epoch1 = h.view_epoch(&tab_id);
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadStarted {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
            is_main_frame: true,
            method: Some("GET".into()),
            user_gesture: true,
            is_redirect: false,
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadCommitted {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
        },
    );
    h.drive_from(
        Some(epoch1),
        DriverEvent::LoadFinished {
            tab_id: tab_id.clone(),
            url: "https://example.org/page".into(),
        },
    );
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Ready
    );

    let transport = MockTransport::new(true);
    transport.hold(&[&tab_id]);
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 7);
    install_test_transport(&h.service, transport.clone());

    // Old rejection is still queued/native while Core supersedes with a safe
    // explicit navigation before the driver reaches the new native view.
    let navigated = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/safe".into(),
        },
    );
    assert!(navigated.accepted);
    let epoch2 = h.view_epoch(&tab_id);
    assert!(epoch2 > epoch1);
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Loading
    );

    // The stale rejection still atomically destroys its own held old view via
    // the token, but cannot mutate the new request/UI state.
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    assert!(
        transport
            .calls()
            .contains(&TransportCall::DestroyView(tab_id.clone()))
    );
    assert!(!transport.held.lock().unwrap().contains(&tab_id));
    let loading = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(loading.phase, TabPhase::Loading);
    assert_eq!(
        loading.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert!(loading.error.is_none());
    assert_eq!(h.view_epoch(&tab_id), epoch2);

    // A late stale rejection whose token belongs to the successor view does
    // not destroy it.
    transport.hold(&[&tab_id]);
    transport.rejected.lock().unwrap().insert(tab_id.clone(), 8);
    let destroys = transport
        .calls()
        .iter()
        .filter(|call| matches!(call, TransportCall::DestroyView(_)))
        .count();
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 7,
        },
    );
    assert_eq!(
        transport
            .calls()
            .iter()
            .filter(|call| matches!(call, TransportCall::DestroyView(_)))
            .count(),
        destroys
    );
    assert!(transport.held.lock().unwrap().contains(&tab_id));
    assert_eq!(
        h.tab("main", &lease, &tab_id).unwrap().phase,
        TabPhase::Loading
    );

    // A stale-epoch cleanup timeout fails closed too: it cannot mutate the
    // successor request or destroy its view without a matching token result.
    transport.fail_next_destroy("ui-thread-timeout");
    h.drive_from(
        Some(epoch1),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 8,
        },
    );
    let after_stale_timeout = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(after_stale_timeout.phase, TabPhase::Loading);
    assert_eq!(
        after_stale_timeout.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    assert!(after_stale_timeout.error.is_none());
    assert_eq!(h.view_epoch(&tab_id), epoch2);
    assert!(transport.held.lock().unwrap().contains(&tab_id));

    // Current cleanup timeout fails closed, preserves the new retry target
    // (never reverts to the old request), and a later explicit retry works.
    transport.fail_next_destroy("ui-thread-timeout");
    h.drive_from(
        Some(epoch2),
        DriverEvent::DocumentRejected {
            tab_id: tab_id.clone(),
            token: 8,
        },
    );
    assert!(transport.held.lock().unwrap().contains(&tab_id));
    let failed = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(failed.phase, TabPhase::Failed);
    assert_eq!(
        failed
            .error
            .as_ref()
            .and_then(|error| error.detail_id.as_deref()),
        Some("navigation-blocked")
    );
    assert_eq!(
        failed.pending_url.as_deref(),
        Some("https://example.org/safe")
    );
    let epoch3 = h.view_epoch(&tab_id);
    assert!(epoch3 > epoch2);
    let retried = h.apply(
        "main",
        &lease,
        BrowserAction::Navigate {
            tab_id: tab_id.clone(),
            url: "https://example.org/retry".into(),
        },
    );
    assert!(retried.accepted);
    let retrying = h.tab("main", &lease, &tab_id).unwrap();
    assert_eq!(retrying.phase, TabPhase::Loading);
    assert_eq!(
        retrying.pending_url.as_deref(),
        Some("https://example.org/retry")
    );
    assert!(retrying.error.is_none());
    assert!(h.view_epoch(&tab_id) > epoch3);
}
