use super::*;

fn main_owner() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", 1)
}

#[test]
fn r2641_locked_event_request_cannot_inherit_an_unlock() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    service.on_vault_locked(now_ms()).unwrap();
    let locked = service.capture_request_epoch("events.since").unwrap();
    // Public status and stop requests still carry their ordinary epoch.
    assert_eq!(
        service.capture_request_epoch("worker.stop").unwrap(),
        service.vault_epoch()
    );
    assert_eq!(
        service.capture_request_epoch("run.list").unwrap(),
        service.vault_epoch()
    );
    service.on_vault_unlocked();
    let fresh = service.capture_request_epoch("events.since").unwrap();
    assert_ne!(locked, fresh);
    assert_eq!(fresh, service.vault_epoch());
}

#[test]
fn r2642_only_an_unchanged_main_identity_can_release_private_events() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let captured = service.capture_request_epoch("events.since").unwrap();
    let main = main_owner();
    let page = json!({"events":[{"eventType":"gate.opened","seq":"9007199254740993"}]});
    let seq = 9007199254740993;
    assert!(service.can_read_private_events(&main, captured));
    let accepted =
        service.publish_private_events(&main, captured, "page".into(), seq, page.clone());
    assert_eq!(accepted.seq.as_deref(), Some("9007199254740993"));
    assert_eq!(accepted.result.as_ref(), Some(&page));
    let mut changed = main.clone();
    changed.device_id = None;
    for actor in [changed, AuthenticatedPrincipal::desktop_human("second", 1)] {
        assert!(!service.can_read_private_events(&actor, captured));
        let lost =
            service.publish_private_events(&actor, captured, "page".into(), seq, page.clone());
        assert_eq!(lost.error.unwrap().code, ErrorCode::ResyncRequired);
        assert!(lost.result.is_none() && lost.seq.is_none());
    }
}

#[test]
fn r2643_a_projected_private_page_cannot_survive_revocation_or_shutdown() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let main = main_owner();
    let old = service.capture_request_epoch("events.since").unwrap();
    let reject = |epoch| {
        assert!(!service.can_read_private_events(&main, epoch));
        let response = service.publish_private_events(
            &main,
            epoch,
            "read".into(),
            42,
            json!({"private":"path"}),
        );
        assert_eq!(response.request_id, "read");
        assert!(!response.ok && response.result.is_none() && response.seq.is_none());
        assert_eq!(
            response.error.as_ref().unwrap().code,
            ErrorCode::ResyncRequired
        );
        assert!(response.error.unwrap().retryable);
    };
    service.on_vault_locked(now_ms()).unwrap();
    let locked = service.capture_request_epoch("events.since").unwrap();
    reject(old);
    reject(locked);
    service.on_vault_unlocked();
    reject(old);
    reject(locked);
    let fresh = service.capture_request_epoch("events.since").unwrap();
    assert!(service.can_read_private_events(&main, fresh));
    service.shutdown();
    reject(fresh);
}

#[test]
fn r2644_notifications_carry_only_a_refresh_hint_or_the_budget_warning() {
    let mut event = crate::orchestration::contract::OrchestrationEvent {
        seq: "11".into(),
        generation: "g".into(),
        run_id: Some("run".into()),
        entity_id: "private".into(),
        revision: "2".into(),
        event_type: "budget.warning_80".into(),
        projection: json!({"private":"path"}),
        created_at_ms: 10,
    };
    assert_eq!(event.notification_kind(), "budget.warning_80");
    for name in [
        "race.winner_selected",
        "gate.opened",
        "domain.session.operation",
        "future.action",
        "budget.warning_80.extra",
    ] {
        event.event_type = name.into();
        assert_eq!(event.notification_kind(), "projection.invalidated");
    }
}

#[test]
fn r2645_queued_deltas_keep_public_order_without_inheriting_new_owner_authority() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let main = main_owner();
    let before = service.capture_request_epoch("events.since").unwrap();
    service.on_vault_locked(now_ms()).unwrap();
    let locked = service.capture_request_epoch("events.since").unwrap();
    service.on_vault_unlocked();
    let (a, b) = service
        .commit(|store| {
            let a = store
                .append_event(Some("run"), "task", 1, "task.ready", &json!({}), 4)
                .map_err(|e| crate::orchestration::scheduler::store_msg_err(&e))?;
            let b = store
                .append_event(
                    Some("run"),
                    "contest",
                    2,
                    "race.winner_selected",
                    &json!({"private":"path"}),
                    5,
                )
                .map_err(|e| crate::orchestration::scheduler::store_msg_err(&e))?;
            Ok((a, b))
        })
        .unwrap();
    let request = || OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "delta".into(),
        command: "events.since".into(),
        params: json!({"generation":"g","afterSeq":(a-1).to_string()}),
    };
    let current = service.capture_request_epoch("events.since").unwrap();
    for (actor, epoch) in [
        (&main, before),
        (&main, locked),
        (&AuthenticatedPrincipal::desktop_human("second", 1), current),
    ] {
        let page = service.execute_at_epoch(actor, request(), Ok(None), epoch);
        assert!(page.ok, "{:?}", page.error);
        let events = &page.result.unwrap()["events"];
        assert_eq!(events[0]["eventType"], "task.ready");
        assert_eq!(events[0]["seq"], a.to_string());
        assert_eq!(events[1]["seq"], b.to_string());
        assert_eq!(events[1]["eventType"], "projection.invalidated");
        assert_eq!(events[1]["entityId"], "");
        assert!(events[1]["projection"].is_null());
    }
    let current_page = service.execute(&main, request());
    assert_eq!(
        current_page.result.unwrap()["events"][1]["eventType"],
        "race.winner_selected"
    );
}
