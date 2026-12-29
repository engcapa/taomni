use super::*;

fn selected() -> Value {
    let mut target = redis::entry(false);
    target["id"] = json!("counters");
    target["redis"]["projection"] = json!("counters");
    target["redis"]["keys"] = json!(["qa_counts:debt", "qa_counts:total"]);
    target
}

fn target() -> catalog::Target {
    serde_json::from_value(selected()).unwrap()
}

fn setup() -> Fixture {
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    Fixture::setup(selected(), "synthetic-db-value")
}

fn group(op: &Operation) -> Projection {
    redis::sample(&op.approval.token, &target(), &[i64::MIN, i64::MAX])
}

#[test]
fn r506_only_fixed_ordered_counter_sets_in_a_nonproduction_catalog_can_be_approved() {
    let parse = |entry| catalog::parse(&json!([entry]).to_string());
    let mut sixteen = selected();
    sixteen["redis"]["keys"] = json!((0..16).map(|n| format!("metrics:k{n}")).collect::<Vec<_>>());
    let parsed = parse(sixteen.clone()).unwrap().remove(0);
    assert_eq!(parsed.scope().action(), REDIS_COUNTERS);
    assert_eq!(parsed.preview()["redis"], sixteen["redis"]);
    let mut reordered = sixteen.clone();
    reordered["redis"]["keys"].as_array_mut().unwrap().reverse();
    assert_ne!(parsed.digest(), parse(reordered).unwrap()[0].digest());
    let mut names = sixteen;
    names["redis"]["projection"] = json!("keys");
    assert_ne!(parsed.digest(), parse(names).unwrap()[0].digest());
    for keys in [
        json!([]),
        json!(["qa_counts:debt", "qa_counts:debt"]),
        json!(["qa_counts:*"]),
        json!(["qa_counts:\n"]),
        json!(["qa_counts:a:b:"]),
        json!(["a".repeat(129)]),
        json!((0..17).map(|n| format!("q:k{n}")).collect::<Vec<_>>()),
    ] {
        let mut bad = selected();
        bad["redis"]["keys"] = keys;
        assert!(parse(bad).is_err());
    }
    for (path, value) in [
        ("/environment", json!("production")),
        ("/classification", json!("secret")),
        ("/principal", json!("default")),
        ("/redis/projection", json!("command")),
        ("/redis/databaseIndex", json!(1)),
        ("/redis/serverVersion", json!("8.1.1")),
    ] {
        let mut bad = selected();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(parse(bad).is_err(), "{path}");
    }
    let mut bad = selected();
    bad["redis"]["cursor"] = json!("0");
    assert!(parse(bad).is_err());
}

#[test]
fn r506_counter_groups_reject_missing_extra_reordered_or_differently_approved_keys() {
    let t = target();
    for supplied in [&[][..], &[1], &[1, 2, 3]] {
        assert!(
            redis::sample("review", &t, supplied)
                .response(&t, "x")
                .is_err()
        );
    }
    let original = redis::sample("review", &t, &[1, 2]);
    let mut changed = selected();
    changed["redis"]["keys"].as_array_mut().unwrap().reverse();
    for other in [redis::entry(true), redis::entry(false), changed] {
        let other: catalog::Target = serde_json::from_value(other).unwrap();
        assert!(original.response(&other, "x").is_err());
    }
    assert!(Projection::Keys(vec![0]).response(&t, "x").is_err());
    assert!(Projection::Flag(false).response(&t, "x").is_err());
}

#[tokio::test]
async fn r506_exact_counter_grants_and_approved_order_are_bound_to_one_real_worker_operation() {
    let mut same_keys = selected();
    same_keys["id"] = json!("names");
    same_keys["redis"]["projection"] = json!("keys");
    catalog::CATALOG.set(Some(
        json!([selected(), same_keys, redis::entry(true)]).to_string(),
    ));
    let f = Fixture::setup(selected(), "synthetic-db-value");
    assert!(single_plan("Codex", &[REDIS_COUNTERS.into()]).unwrap());
    for other in [REDIS_GET, REDIS_KEYS] {
        assert!(single_plan("Codex", &[REDIS_COUNTERS.into(), other.into()]).is_err());
    }
    let list = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(list["targets"], json!([target().preview()]));
    redacted(&list);
    for item in &catalog::configured().unwrap()[1..] {
        assert!(
            f.command(json!({"type":"review","targetRef":item.digest(),"route":{"mode":"direct"}}))
                .is_err()
        );
    }
    let op = f.operation();
    assert!(op.publish(Projection::Keys(vec![0])).is_err());
    assert!(
        op.publish(redis::sample("withdrawn", &target(), &[3, 4]))
            .is_err()
    );
    assert!(
        op.publish(redis::sample(&op.approval.token, &target(), &[3]))
            .is_err()
    );
    op.publish(group(&op)).unwrap();
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["action"], REDIS_COUNTERS);
    assert!(!status.to_string().contains("qa_counts"));
    for action in [REDIS_GET, REDIS_KEYS, MYSQL, ACTION] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    let read = json!({"action":REDIS_COUNTERS,"operationId":op.id});
    for field in [
        "key", "keys", "offset", "cursor", "command", "endpoint", "value",
    ] {
        let mut altered = read.clone();
        altered[field] = json!("qa_counts:total");
        assert!(!f.invoke(altered).ok);
    }
    let result = f.invoke(read.clone()).result.unwrap();
    assert_eq!(
        result,
        json!({"operationId":op.id,"action":REDIS_COUNTERS,"counters":[
        {"key":"qa_counts:debt","value":"-9223372036854775808"},
        {"key":"qa_counts:total","value":"9223372036854775807"}]})
    );
    redacted(&result);
    assert!(!f.invoke(read).ok);
    assert!(op.data.lock().unwrap().is_none());
    let log = f.history();
    assert_eq!(log[0]["state"], "consumed");
    redacted(&log);
    for marker in ["qa_counts", "flag_reader", "922337203685477580", "counters"] {
        assert!(!log.to_string().contains(marker));
    }
}

#[tokio::test]
async fn r506_changed_key_set_server_instance_and_credential_withdraw_counter_results() {
    let f = setup();
    let op = f.operation();
    let mut changed = selected();
    changed["redis"]["keys"][1] = json!("qa_counts:other");
    catalog::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(op.publish(group(&op)).is_err());
    op.finish("revoked");
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    let op = f.operation();
    op.publish(group(&op)).unwrap();
    let mut restarted = selected();
    restarted["redis"]["runId"] = json!("b".repeat(40));
    catalog::CATALOG.set(Some(json!([restarted]).to_string()));
    assert!(op.ensure_current().is_err());
    assert!(
        !f.invoke(json!({"action":REDIS_COUNTERS,"operationId":op.id}))
            .ok
    );
    op.finish("revoked");
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    let current = f.operation();
    f.vault.update(CREDENTIAL, "rotated").unwrap();
    assert!(current.publish(group(&current)).is_err());
    current.finish("revoked");
}

#[tokio::test]
async fn r506_cancelling_and_relocking_withdraw_late_and_ready_counter_values() {
    let f = setup();
    let pending = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":pending.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(pending.publish(group(&pending)).is_err());
    pending.finish("unconfirmed");
    assert_eq!(f.history()[0]["state"], "unconfirmed");
    let ready = f.operation();
    ready.publish(group(&ready)).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(ready.stop.is_cancelled());
    assert!(ready.data.lock().unwrap().is_none());
    assert!(
        !f.invoke(json!({"action":REDIS_COUNTERS,"operationId":ready.id}))
            .ok
    );
}

#[tokio::test]
async fn r506_durable_counter_states_are_revoked_on_recovery_and_backup_with_their_audit() {
    let f = setup();
    let op = f.operation();
    op.publish(group(&op)).unwrap();
    let backup = f.temp.path().join("snapshot.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&backup)
        .unwrap();
    let archived = Connection::open(&backup).unwrap();
    let store = f.owner.store_guard().unwrap();
    recover(&store.conn, now_ms()).unwrap();
    for db in [&archived, &store.conn] {
        let (state,policy,result):(String,String,String)=db.query_row(
            "SELECT state,policy,result FROM worker_session_receipts INNER JOIN audit_log USING(operation_id) WHERE operation_id=?1",
            [&op.id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!(state, "revoked");
        assert_eq!(policy, "worker.session.redis.counters.v1");
        assert_eq!(result, "revoked");
    }
}
