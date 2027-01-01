use super::*;
use crate::orchestration::{
    contract::{ORCHESTRATION_PROTOCOL_V1, PrincipalRole},
    plugin_bridge::default_core_plugin_registry,
    store::{OrchestrationStore as Store, snapshot::Directory},
};

fn main_user() -> Actor {
    Actor::desktop_human("main", now_ms())
}
fn sub() -> String {
    format!("sub-{}", Uuid::new_v4().simple())
}
fn request(subscriber: &str) -> Request {
    Request {
        request_id: Uuid::new_v4().to_string(),
        command: WIRE.into(),
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        params: json!({"moduleId":ID,"pluginSlug":SLUG,"version":VERSION,"command":COMMAND,"operationKind":PERMIT,
            "action":ACTION,"operationId":Uuid::new_v4().to_string(),"phase":"review","subscriptionId":subscriber}),
    }
}

fn step(req: &Request, phase: &str) -> Request {
    let mut next = req.clone();
    next.request_id = Uuid::new_v4().to_string();
    next.params["phase"] = json!(phase);
    if phase == "confirm" {
        next.params["approved"] = json!(true);
        next.params["confirmationId"] = json!(Uuid::new_v4().to_string());
    }
    next
}

fn writer() -> (tempfile::TempDir, Owner, Arc<PluginRegistry>) {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().canonicalize().unwrap().join("profile");
    Directory::create(&data).unwrap();
    let owner = Owner::open_persistent(&data, "test-generation").unwrap();
    let registry = Arc::new(PluginRegistry::new(data.join("plugins")));
    owner.attach_live_plugin_registry(registry.clone());
    (tmp, owner, registry)
}

#[test]
fn r1186_rates_production_map_has_one_method_not_historical_plugin_aliases() {
    let mut map = default_core_plugin_registry();
    let permissions = [PERMISSION.to_string()].into();
    map.set_plugin_enabled(SLUG, true);
    let mapping = map
        .authorize_plugin_command(SLUG, COMMAND, &permissions, true)
        .unwrap();
    assert_eq!(mapping.min_plugin_version, VERSION);
    assert!(
        map.authorize_plugin_command(SLUG, COMMAND, &Default::default(), true)
            .is_err()
    );
    assert!(
        map.authorize_plugin_command(SLUG, COMMAND, &permissions, false)
            .is_err()
    );
    for (slug, method, permission) in [
        (SLUG, "calculator/preferences/read", PERMISSION),
        (SLUG, "calculator/rates/accept", PERMISSION),
        ("mail", "mail.search", "network.egress"),
        ("mail", "mail.draft", "vault.fixed-key"),
        ("mfa", "mfa.authorize_authentication", "vault.fixed-key"),
        ("ai-voice-local", "voice.transcribe", "audio.capture"),
        ("screenshot", "capture.screenshot", "desktop.input"),
        ("taoffice-excel", "viewer.read", "document.read"),
    ] {
        map.set_plugin_enabled(slug, true);
        assert!(
            map.authorize_plugin_command(slug, method, &[permission.into()].into(), true)
                .is_err()
        );
    }
    map.set_plugin_enabled(SLUG, false);
    assert!(
        map.authorize_plugin_command(SLUG, COMMAND, &permissions, true)
            .is_err()
    );
}

#[test]
fn r1186_rates_requires_the_original_main_subject_subscription_and_profile() {
    let req = request(&sub());
    let main = main_user();
    assert!(matches_request(&req));
    assert!(parse(&main, &req).is_ok());
    let mut worker = main.clone();
    worker.role = PrincipalRole::Worker;
    let mut dispatch = main.clone();
    dispatch.dispatch_id = Some("test".into());
    let mut device = main.clone();
    device.device_id = None;
    let mut other = main.clone();
    other.audience = "mobile".into();
    for actor in [
        worker,
        dispatch,
        device,
        other,
        Actor::desktop_human("other", 1),
    ] {
        assert!(parse(&actor, &req).is_err());
    }
    let service = Owner::open_in_memory("memory").unwrap();
    assert!(!service.execute(&main, req).ok);
}

#[test]
fn r1186_rates_rejects_every_caller_route_payload_or_ambiguous_approval() {
    let actor = main_user();
    let req = request(&sub());
    for (key, value) in [
        ("action", json!("plugin.list")),
        ("pluginSlug", json!("other")),
        ("version", json!("0.1.1")),
        ("version", json!("0.1.3")),
        ("version", json!("0.1.2+dev")),
        ("moduleId", json!("other")),
        ("command", json!("calculator/rates/accept")),
        ("operationKind", json!("write_data")),
        ("params", Value::Null),
        ("payload", json!({})),
        ("permissions", json!([PERMISSION])),
        ("path", json!("/")),
        ("operationId", json!("id")),
        ("subscriptionId", json!("sub-abc")),
        ("approvalId", json!("copied")),
        ("approved", json!(true)),
        ("confirmationId", Value::Null),
        ("phase", json!("approve")),
    ] {
        let mut altered = req.clone();
        altered.params[key] = value;
        assert!(parse(&actor, &altered).is_err(), "{key}");
    }
    let mut confirm = step(&req, "confirm");
    assert!(parse(&actor, &confirm).is_ok());
    confirm.params["approved"] = json!(false);
    assert!(parse(&actor, &confirm).is_err());
    confirm.params["approved"] = json!("true");
    assert!(parse(&actor, &confirm).is_err());
    confirm.params["approved"] = json!(true);
    confirm.params["confirmationId"] = json!("00000000-0000-0000-0000-000000000000");
    assert!(parse(&actor, &confirm).is_err());
}

#[test]
fn r1186_rates_projection_never_returns_rates_or_a_reusable_confirmation() {
    let id = Uuid::new_v4();
    let checked = projection(
        id,
        Summary::Stored {
            date: "2026-11-30".into(),
            currencies: 7,
        },
    );
    let mut expected = receipt(id, "checked");
    expected["snapshot"] = json!({"date":"2026-11-30","currencyCount":7,"base":"EUR"});
    assert_eq!(checked, expected);
    for field in [
        "confirmationId",
        "subscriptionId",
        "rates",
        "permission",
        "scope",
    ] {
        assert!(checked.get(field).is_none());
    }
    assert!(projection(id, Summary::Unavailable)["snapshot"].is_null());
}

#[test]
fn r1186_rates_replay_fence_survives_missing_confirmation_but_cannot_reauthorize() {
    let mut store = Store::open_in_memory("test").unwrap();
    let actor = main_user();
    let req = request(&sub());
    let confirm = step(&req, "confirm");
    let record = |store: &mut Store, r: &Request| {
        store.atomic(|s| audit::record(s, &actor, r, &parse(&actor, r)?, 1, now_ms()))
    };
    assert!(record(&mut store, &confirm).is_err());
    record(&mut store, &req).unwrap();
    assert!(record(&mut store, &req).is_err());
    assert!(record(&mut store, &step(&req, "review")).is_err());
    record(&mut store, &confirm).unwrap();
    assert!(record(&mut store, &step(&req, "confirm")).is_err());
    let text: String = store
        .conn
        .query_row(
            "SELECT group_concat(operation_id||actor||policy||decision||result) FROM audit_log",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let receipts: String = store
        .conn
        .query_row(
            "SELECT group_concat(receipt_json) FROM idempotency_keys",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for key in ["operationId", "subscriptionId", "confirmationId"] {
        let sensitive = confirm.params[key].as_str().unwrap();
        assert!(!text.contains(sensitive) && !receipts.contains(sensitive));
    }
    assert!(receipts.contains("domainReceiptRedacted"));
    let cancel = step(&req, "cancel");
    record(&mut store, &cancel).unwrap();
    let interrupted = request(&sub());
    record(&mut store, &step(&interrupted, "cancel")).unwrap();
    assert!(record(&mut store, &interrupted).is_err());
}

#[test]
fn r1186_rates_cancellation_fences_late_reviews_and_stale_requests_through_service() {
    let (_tmp, owner, _registry) = writer();
    let actor = main_user();
    let subscription = owner.subscribe("main").unwrap();
    assert!(
        subscription
            .capabilities
            .iter()
            .any(|c| c == "plugin.calculatorRates")
    );
    let req = request(&subscription.subscription_id);
    let cancel = step(&req, "cancel");
    let cancelled = owner.execute(&actor, cancel.clone());
    assert_eq!(cancelled.result.unwrap()["phase"], "cancelled");
    assert!(!owner.execute(&actor, cancel).ok);
    assert_eq!(
        owner.execute(&actor, req.clone()).error.unwrap().code,
        ErrorCode::PreviewStale
    );
    assert!(!owner.execute(&actor, step(&req, "confirm")).ok);
    let fresh = request(&subscription.subscription_id);
    // Empty registry: no optimistic response, cache or host fallback.
    let denied = owner.execute(&actor, fresh.clone()).error.unwrap();
    assert_eq!(denied.code, ErrorCode::ToolUnavailable);
    assert!(denied.details.is_none());
    assert!(owner.unsubscribe(&subscription.subscription_id));
    assert!(!owner.execute(&actor, step(&fresh, "cancel")).ok);
    let detached = owner.subscribe("other").unwrap();
    assert!(
        !detached
            .capabilities
            .iter()
            .any(|c| c == "plugin.calculatorRates")
    );
    assert!(
        !owner
            .execute(&actor, step(&request(&detached.subscription_id), "cancel"))
            .ok
    );
}

#[test]
fn r1186_rates_ticket_binds_release_to_one_epoch_registry_subscription_and_consent() {
    let (_tmp, owner, registry) = writer();
    let actor = main_user();
    let sub = owner.subscribe("main").unwrap();
    let req = request(&sub.subscription_id);
    let input = parse(&actor, &req).unwrap();
    let manager = &owner.plugin_rates;
    let epoch = owner.vault_epoch();
    let ticket = manager.reserve(&input, epoch, &registry).unwrap();
    assert!(ticket.live(&owner, &registry));
    assert!(manager.reserve(&input, epoch, &registry).is_err());
    let id = ticket.confirmation;
    assert!(manager.claim(&input, epoch, id, &registry).is_err());
    assert!(ticket.reader.set(Reader::detached_for_test()).is_ok());
    manager
        .publish(&owner, &registry, &ticket, true, || Ok(()))
        .unwrap();
    let other = Arc::new(PluginRegistry::new("unopened-other"));
    assert!(manager.claim(&input, epoch, id, &other).is_err());
    assert!(manager.claim(&input, epoch + 1, id, &registry).is_err());
    assert!(
        manager
            .claim(&input, epoch, Uuid::new_v4(), &registry)
            .is_err()
    );
    let other_req = request(&sub.subscription_id);
    let other_input = parse(&actor, &other_req).unwrap();
    assert!(manager.claim(&other_input, epoch, id, &registry).is_err());
    manager.cancel(&other_input, epoch);
    assert!(!ticket.stop.is_cancelled());
    manager.claim(&input, epoch, id, &registry).unwrap();
    assert!(manager.claim(&input, epoch, id, &registry).is_err());
    manager.cancel(&input, epoch);
    assert!(ticket.stop.is_cancelled());
    assert!(
        manager
            .publish(&owner, &registry, &ticket, false, || Ok(()))
            .is_err()
    );
    let next = manager.reserve(&other_input, epoch, &registry).unwrap();
    manager.finish(&ticket);
    assert!(next.live(&owner, &registry));
}

#[test]
fn r1186_rates_revoke_invalidates_the_original_ticket_without_transferring_approval() {
    let (_tmp, owner, registry) = writer();
    let old = owner.subscribe("main").unwrap();
    let req = request(&old.subscription_id);
    let actor = main_user();
    let input = parse(&actor, &req).unwrap();
    let epoch = owner.vault_epoch();
    let manager = &owner.plugin_rates;
    let first = manager.reserve(&input, epoch, &registry).unwrap();
    let next = owner.subscribe("main").unwrap();
    let mut stolen = req.clone();
    stolen.params["subscriptionId"] = json!(next.subscription_id);
    manager.cancel(&parse(&actor, &stolen).unwrap(), epoch);
    assert!(first.live(&owner, &registry));
    assert!(owner.unsubscribe(&old.subscription_id));
    assert!(first.stop.is_cancelled());
    let input = parse(&actor, &stolen).unwrap();
    let second = manager.reserve(&input, epoch, &registry).unwrap();
    owner
        .on_plugin_disable_or_upgrade("other", now_ms())
        .unwrap();
    assert!(second.live(&owner, &registry));
    owner.on_plugin_disable_or_upgrade(SLUG, now_ms()).unwrap();
    assert!(second.stop.is_cancelled());
    let third = manager.reserve(&input, epoch, &registry).unwrap();
    owner.attach_live_plugin_registry(registry.clone());
    assert!(third.stop.is_cancelled());
    let fourth = manager.reserve(&input, epoch, &registry).unwrap();
    owner.on_vault_locked(now_ms()).unwrap();
    owner.on_vault_unlocked();
    assert!(fourth.stop.is_cancelled());
    assert!(!fourth.live(&owner, &registry));
    let fifth = manager
        .reserve(&input, owner.vault_epoch(), &registry)
        .unwrap();
    owner.shutdown();
    assert!(fifth.stop.is_cancelled());
}

#[test]
fn r1186_rates_live_mapping_denies_disabled_ambiguous_or_newer_manifests() {
    let mut manifest: Value =
        serde_json::from_str(include_str!("../../../plugins/calculator/module.json")).unwrap();
    if cfg!(windows) {
        manifest["entry"]["host"] = json!("taomni-plugin-calculator.exe");
    }
    let record: PluginRecord =
        serde_json::from_value(json!({"manifest":manifest,"state":"enabled"})).unwrap();
    let mut map = default_core_plugin_registry();
    let mut accepts = |records: &[PluginRecord]| {
        authorize_installed_plugin_command(
            &mut map,
            records,
            SLUG,
            COMMAND,
            &[PERMISSION.into()].into(),
        )
        .is_ok()
    };
    assert_eq!(
        accepts(std::slice::from_ref(&record)),
        crate::plugin::current_platform() != "unsupported"
    );
    assert!(!accepts(&[record.clone(), record.clone()]));
    for edit in 0..6 {
        let mut altered = record.clone();
        match edit {
            0 => altered.state = crate::plugin::LifecycleState::Disabled,
            1 => altered.reason = Some("quarantine".into()),
            2 => altered.manifest.version = "0.1.3".into(),
            5 => altered.manifest.version = "0.1.1".into(),
            3 => {
                altered.manifest.permissions.remove(PERMISSION);
            }
            _ => {
                altered.manifest.commands.remove(COMMAND);
            }
        }
        assert!(!accepts(&[altered]));
    }
    assert!(!accepts(&[]));
}

#[test]
fn r2156_rates_upgrade_rejects_old_reviews_and_retains_cancellation_fences() {
    let actor = main_user();
    let record = |store: &mut Store, r: &Request| {
        store.atomic(|s| audit::record(s, &actor, r, &parse(&actor, r)?, 1, now_ms()))
    };
    for prior in ["review", "cancel"] {
        let mut store = Store::open_in_memory("test").unwrap();
        let subscriber = sub();
        let original = request(&subscriber);
        record(&mut store, &step(&original, prior)).unwrap();
        // The exact same subscriber and operation have an old-version row.
        // A new request ID or a freshly installed binary cannot erase it.
        let updated = store.conn.execute(
            "UPDATE audit_log SET policy='plugin.calculator.rates.0.1.1.read_data' WHERE policy=?1",
            [format!("plugin.calculator.rates.{VERSION}.read_data")],
        ).unwrap();
        assert_eq!(updated, 1);
        for phase in ["review", "confirm", "cancel"] {
            assert!(record(&mut store, &step(&original, phase)).is_err());
        }
        let fresh = request(&subscriber);
        record(&mut store, &fresh).unwrap();
        record(&mut store, &step(&fresh, "confirm")).unwrap();
    }
}
