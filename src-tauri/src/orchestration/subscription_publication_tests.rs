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

#[test]
fn r2718_png_approval_requires_the_publishing_main_subscription_and_its_unlocked_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let publish = |id: &str, label: &str, enabled: bool| {
        let mut snapshot = staged(label);
        snapshot.subscription_id = id.to_owned();
        snapshot.settings["personalOcr"] = json!(enabled);
        service
            .publish_subscription(service.request_authority.load(Ordering::Acquire), snapshot)
            .unwrap();
    };
    let check = |id: &str, epoch| service.with_png_subscription(id, epoch, || Ok(()));
    let first = service.vault_epoch();
    publish("a", "main", true);
    publish("b", "main", false);
    publish("c", "tools", true);
    assert!(check("a", first).is_ok());
    assert!(check("b", first).is_err());
    assert!(check("c", first).is_err());
    assert!(check("a", first + 1).is_err());
    // This fixture has no screenshot module. Its availability check must
    // revoke only PNG admission and preserve the original subscription.
    assert_eq!(
        service
            .private_availability("main", "g", "a", "screenshot")
            .unwrap()["enabled"],
        false
    );
    assert!(check("a", first).is_err());
    assert!(service.has_subscription("a"));
    publish("d", "main", true);
    assert!(check("d", first).is_ok());
    service.on_vault_locked(now_ms()).unwrap();
    publish("locked", "main", true);
    service.on_vault_unlocked();
    let next = service.vault_epoch();
    assert_ne!(next, first);
    assert!(check("d", first).is_err());
    for id in ["d", "locked"] {
        assert!(check(id, next).is_err());
        assert!(
            service
                .private_availability("main", "g", id, "screenshot")
                .is_err()
        );
    }
    publish("fresh", "main", true);
    assert!(check("fresh", next).is_ok());
    assert!(service.unsubscribe_window("fresh", "main"));
    assert!(check("fresh", next).is_err());
}

#[test]
fn r2736_voice_and_png_keep_separate_rights_on_the_original_unlocked_subscription() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let publish = |id: &str, label: &str, png: bool, voice: bool| {
        let mut snapshot = staged(label);
        snapshot.subscription_id = id.to_owned();
        snapshot.settings = json!({"personalOcr":png,"personalVoice":voice});
        service
            .publish_subscription(service.request_authority.load(Ordering::Acquire), snapshot)
            .unwrap();
    };
    let voice = |id: &str, epoch| service.with_voice_subscription(id, epoch, || Ok(()));
    let png = |id: &str, epoch| service.with_png_subscription(id, epoch, || Ok(()));
    let first = service.vault_epoch();
    publish("sound", "main", false, true);
    publish("image", "main", true, false);
    publish("other", "tools", true, true);
    assert!(voice("sound", first).is_ok());
    assert!(png("sound", first).is_err());
    assert!(voice("image", first).is_err());
    assert!(png("image", first).is_ok());
    assert!(voice("other", first).is_err());
    assert!(voice("sound", first + 1).is_err());

    // A fresh check against a fixture without modules only withdraws the
    // queried right. It cannot confer a different private capability.
    for (id, module) in [("both1", "ai-voice-local"), ("both2", "screenshot")] {
        publish(id, "main", true, true);
        let reply = service
            .private_availability("main", "g", id, module)
            .unwrap();
        assert_eq!(reply["enabled"], false);
        assert_eq!(voice(id, first).is_ok(), module == "screenshot");
        assert_eq!(png(id, first).is_ok(), module == "ai-voice-local");
        assert!(service.has_subscription(id));
    }

    service.on_vault_locked(now_ms()).unwrap();
    assert!(voice("sound", first).is_err());
    publish("locked", "main", true, true);
    service.on_vault_unlocked();
    let next = service.vault_epoch();
    assert_ne!(next, first);
    for id in ["sound", "locked"] {
        assert!(voice(id, first).is_err());
        assert!(voice(id, next).is_err());
        assert!(
            service
                .private_availability("main", "g", id, "ai-voice-local")
                .is_err()
        );
    }
    publish("fresh", "main", false, true);
    assert!(voice("fresh", next).is_ok());
    assert!(service.unsubscribe("fresh"));
    assert!(voice("fresh", next).is_err());
}

#[test]
fn r2785_comparison_requires_both_owner_capabilities_at_the_original_vault_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let publish = |id: &str, label: &str, capabilities: &[&str]| {
        let mut snapshot = staged(label);
        snapshot.subscription_id = id.to_owned();
        snapshot.capabilities = capabilities.iter().map(|v| v.to_string()).collect();
        let published = service
            .publish_subscription(service.request_authority.load(Ordering::Acquire), snapshot)
            .unwrap();
        let count = |name: &str| {
            published
                .capabilities
                .iter()
                .filter(|v| v.as_str() == name)
                .count()
        };
        let expected = count("race.compareArtifact");
        for capability in [
            "race.reviewBranch",
            "race.inspectFiles",
            "race.previewCommit",
            "race.saveCommit",
            "race.checkBranchResult",
        ] {
            assert_eq!(count(capability), expected);
        }
        expected
    };
    let both = ["race.select", "run.tools"];
    let epoch = service.vault_epoch();
    assert_eq!(publish("owner", "main", &both), 1);
    assert_eq!(publish("detached", "other", &both), 0);
    assert_eq!(
        publish(
            "tools",
            "main",
            &[
                "run.tools",
                "race.compareArtifact",
                "race.inspectFiles",
                "race.previewCommit",
                "race.saveCommit"
            ]
        ),
        0
    );
    assert_eq!(publish("select", "main", &["race.select"]), 0);
    assert!(service.check_race_review("owner", epoch).is_ok());
    service
        .with_winner_review("owner", epoch, |pending| {
            assert!(pending.is_none());
            *pending =
                Some(crate::orchestration::artifact_retirement::WinnerReview::pending_for_test());
            Ok(())
        })
        .unwrap();
    assert_eq!(publish("other-owner", "main", &both), 1);
    service
        .with_winner_review("other-owner", epoch, |pending| {
            assert!(pending.is_none());
            Ok(())
        })
        .unwrap();
    service
        .with_winner_review("owner", epoch, |pending| {
            assert!(pending.is_some());
            Ok(())
        })
        .unwrap();
    for id in ["tools", "select", "detached"] {
        assert!(service.check_race_review(id, epoch).is_err());
    }
    service.on_vault_locked(now_ms()).unwrap();
    assert_eq!(publish("locked", "main", &both), 0);
    service.on_vault_unlocked();
    let next = service.vault_epoch();
    for id in ["owner", "locked"] {
        assert!(service.check_race_review(id, epoch).is_err());
        assert!(service.check_race_review(id, next).is_err());
    }
    assert_eq!(publish("fresh", "main", &both), 1);
    assert!(service.check_race_review("fresh", next).is_ok());
    service
        .with_winner_review("fresh", next, |pending| {
            assert!(pending.is_none());
            Ok(())
        })
        .unwrap();
    assert!(service.unsubscribe("fresh"));
    assert!(service.check_race_review("fresh", next).is_err());
}
