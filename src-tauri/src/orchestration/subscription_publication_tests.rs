use super::*;

fn staged(label: &str) -> SubscriptionSnapshot {
    SubscriptionSnapshot {
        subscription_id: format!("s-{label}"),
        window_label: label.to_owned(),
        generation: "g".to_owned(),
        annotations: json!([]),
        capabilities: vec![],
        watermark_seq: "8".into(),
        runs: json!([]),
        tasks: json!([]),
        approvals: json!([]),
        questions: json!([]),
        settings: json!({}),
    }
}

#[test]
fn r2621_lock_during_projection_publishes_neither_the_snapshot_nor_its_handle() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let requested = service.request_authority.load(Ordering::Acquire);
    let mut snapshot = staged("main");
    snapshot.capabilities.push("race.select".into());
    snapshot.tasks = json!([{"dispatchGate":{"taskId":"private"}}]);
    service.on_vault_locked(now_ms()).unwrap();
    let error = service
        .publish_subscription(requested, snapshot)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::VaultLocked);
    assert!(error.retryable);
    assert!(!service.has_subscription("s-main"));
}

#[test]
fn r2622_relock_and_unlock_cannot_rescue_an_old_snapshot() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let before = service.request_authority.load(Ordering::Acquire);
    service.on_vault_locked(now_ms()).unwrap();
    let locked = service.request_authority.load(Ordering::Acquire);
    service.on_vault_unlocked();
    let after = service.request_authority.load(Ordering::Acquire);
    assert_ne!(before, after);
    assert_eq!(locked & !VAULT_LOCKED_BIT, after);
    for stale in [before, locked] {
        let error = service
            .publish_subscription(stale, staged("main"))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::VaultLocked);
        assert!(!service.has_subscription("s-main"));
    }
    service.publish_subscription(after, staged("main")).unwrap();
    assert!(service.has_subscription("s-main"));
}

#[test]
fn r2623_stable_locked_snapshot_and_public_observers_stay_available() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let before = service.request_authority.load(Ordering::Acquire);
    service.on_vault_locked(now_ms()).unwrap();
    let locked = service.request_authority.load(Ordering::Acquire);
    service
        .publish_subscription(locked, staged("main"))
        .unwrap();
    service
        .publish_subscription(before, staged("other"))
        .unwrap();
    assert!(service.has_subscription("s-main"));
    assert!(service.has_subscription("s-other"));
}

#[test]
fn r2624_shutdown_cannot_be_undone_by_late_registration() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let before = service.request_authority.load(Ordering::Acquire);
    service.shutdown();
    for label in ["main", "other"] {
        assert!(service.publish_subscription(before, staged(label)).is_err());
        assert!(!service.has_subscription(&format!("s-{label}")));
    }
}

#[test]
fn r2625_buffered_events_start_after_the_numeric_snapshot_watermark() {
    let mut event = OrchestrationEvent {
        seq: "9".into(),
        generation: "g".into(),
        run_id: None,
        entity_id: "t".into(),
        revision: "1".into(),
        event_type: "gate.opened".into(),
        projection: serde_json::Value::Null,
        created_at_ms: 1,
    };
    assert!(!event.follows_snapshot("g", 9));
    assert!(!event.follows_snapshot("g", 10));
    event.seq = "10".into();
    assert!(event.follows_snapshot("g", 9));
    assert!(!event.follows_snapshot("other", 9));
    event.seq = "9007199254740993".into();
    assert!(event.follows_snapshot("g", 9007199254740992));
    event.seq = "invalid".into();
    assert!(!event.follows_snapshot("g", 0));
}

#[test]
fn r2625_real_subscription_observes_a_commit_before_the_first_read() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let (snapshot, mut receiver) = service.subscribe_with_events("main").unwrap();
    let watermark = snapshot.watermark_seq.parse::<u64>().unwrap();
    let seq = service
        .commit(|s| {
            s.append_event(None, "task", 1, "task.ready", &json!({}), now_ms())
                .map_err(|e| crate::orchestration::scheduler::store_msg_err(&e))
        })
        .unwrap();
    let event = receiver.try_recv().unwrap();
    assert_eq!(event.seq, seq.to_string());
    assert!(event.follows_snapshot(&snapshot.generation, watermark));
    service.on_vault_locked(now_ms()).unwrap();
    let locked = service.subscribe("main").unwrap();
    assert!(
        !locked
            .capabilities
            .iter()
            .any(|c| matches!(c.as_str(), "gate.create" | "race.select"))
    );
    assert!(locked.settings.get("slotReview").is_none());
    assert!(service.has_subscription(&locked.subscription_id));
}
