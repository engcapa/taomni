//! Owner, catalog, lease and durable state checks. These tests do not
//! connect to Redis. Only the hosted suite exchanges network frames.
use super::*;

pub(super) fn selected() -> Value {
    let mut row = redis::entry(false);
    row["id"] = json!("checkout_flags");
    row["classification"] = json!("public");
    row["principal"] = json!("hash_reader");
    row["redis"]["projection"] = json!("hashFlags");
    row["redis"]["keys"] = json!(["public_flags:checkout"]);
    row["redis"]["rootSha256"] = json!("b".repeat(64));
    row["redis"]["publicHash"] = json!({"allFieldsPublic":true,"fields":["preview","new_cart"]});
    row
}
fn setup() -> Fixture {
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    Fixture::setup(selected(), "synthetic-db-value")
}
fn target() -> catalog::Target {
    serde_json::from_value(selected()).unwrap()
}
fn sample(op: &Operation) -> Projection {
    redis::sample_hash(&op.approval.token, &target(), &[1, 0])
}

#[test]
fn r796_hash_catalog_requires_one_declared_public_hash_with_a_dedicated_account_and_root() {
    let parse = |item| catalog::parse(&json!([item]).to_string());
    let expected = parse(selected()).unwrap().remove(0);
    assert_eq!(expected.scope().action(), REDIS_HASH_FLAGS);
    assert_eq!(expected.preview()["classification"], "public");
    assert_eq!(expected.preview()["redis"], selected()["redis"]);
    redacted(&expected.preview());
    for (path, value) in [
        ("/environment", json!("production")),
        ("/classification", json!("internal")),
        ("/principal", json!("default")),
        ("/principal", json!("admin")),
        ("/principal", json!("preview")),
        ("/redis/projection", json!("boolean")),
        ("/redis/projection", json!("keys")),
        ("/redis/projection", json!("counters")),
        ("/redis/databaseIndex", json!(1)),
        ("/redis/runId", json!("0".repeat(40))),
        ("/redis/rootSha256", json!("0".repeat(64))),
        ("/redis/rootSha256", Value::Null),
        (
            "/redis/keys",
            json!(["public_flags:checkout", "public_flags:preview"]),
        ),
        ("/redis/keys", json!(["qa_flags:review"])),
        ("/redis/publicHash", Value::Null),
        ("/redis/publicHash/allFieldsPublic", json!(false)),
        ("/redis/publicHash/fields", json!([])),
        ("/redis/publicHash/fields", json!(["preview", "preview"])),
        ("/redis/publicHash/fields", json!(["ok", "private_user"])),
        ("/redis/publicHash/fields", json!(["*"])),
        (
            "/redis/publicHash/fields",
            json!(["a", "b", "c", "d", "e", "f", "g", "h", "i"]),
        ),
    ] {
        let mut bad = selected();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(parse(bad).is_err(), "{path}");
    }
    for key in ["rootSha256", "publicHash"] {
        let mut bad = selected();
        bad["redis"].as_object_mut().unwrap().remove(key);
        assert!(parse(bad).is_err());
    }
    let mut changed = selected();
    changed["redis"]["publicHash"]["fields"] = json!(["new_cart", "preview"]);
    assert_ne!(expected.digest(), parse(changed).unwrap()[0].digest());
    for role in ["keys", "boolean", "counters"] {
        for extra in [Value::Null, selected()["redis"]["publicHash"].clone()] {
            let mut before = redis::entry(true);
            before["redis"]["projection"] = json!(role);
            before["redis"]["publicHash"] = extra;
            assert!(parse(before).is_err());
        }
    }
    for case in 0..5 {
        let mut parallel = redis::entry(true);
        parallel["sessionId"] = json!(uuid::Uuid::new_v4().to_string());
        parallel["credentialId"] = json!(uuid::Uuid::new_v4().to_string());
        match case {
            0 => parallel["sessionId"] = json!(SESSION),
            1 => parallel["credentialId"] = json!(CREDENTIAL),
            2 => parallel["sessionId"] = json!(CREDENTIAL),
            3 => parallel["principal"] = json!("hash_reader"),
            _ => {
                parallel["principal"] = json!("hash_reader");
                parallel["host"] = json!("alias.test");
            }
        }
        assert!(catalog::parse(&json!([selected(), parallel]).to_string()).is_err());
    }
}

#[tokio::test]
async fn r796_hash_plan_and_owner_decision_never_accept_unscoped_or_foreign_field_approvals() {
    let f = setup();
    assert!(single_plan("Codex", &[REDIS_HASH_FLAGS.into()]).unwrap());
    for scope in [
        REDIS_GET,
        REDIS_KEYS,
        REDIS_COUNTERS,
        "worktree:write",
        "redis.info_readonly",
    ] {
        assert!(single_plan("Codex", &[scope.into(), REDIS_HASH_FLAGS.into()]).is_err());
    }
    let snap = f.owner.subscribe("main").unwrap();
    assert_eq!(snap.settings["redisHashFlags"], true);
    assert_ne!(
        f.owner.subscribe("other").unwrap().settings["redisHashFlags"],
        true
    );
    assert!(
        execute(f.owner.clone(), "other", f.request(json!({"type":"list"})))
            .await
            .is_err()
    );
    let list = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(list["targets"], json!([target().preview()]));
    redacted(&list);
    let reference = target().digest();
    for mut request in [
        json!({"type":"review","targetRef":reference,"route":{"mode":"settings"}}),
        json!({"type":"review","targetRef":reference,"route":{"mode":"settings"},"hashOwner":"unknown"}),
    ] {
        assert!(f.command(request.clone()).is_err());
        request["hashOwner"] = json!(f.owner.subscribe("other").unwrap().subscription_id);
        assert!(f.command(request).is_err());
    }
    for change in 0..10 {
        let preview = f.review().unwrap();
        assert_eq!(preview["target"], target().preview());
        let mut decision = json!({"confirmed":true,"targetRef":reference,"hashOwner":preview["hashOwner"],
            "key":"public_flags:checkout","fields":["preview","new_cart"]});
        let mut command = json!({"type":"start","confirmed":true,"review":preview["review"]});
        match change {
            0 => {}
            1 => decision["confirmed"] = json!(false),
            2 => decision["targetRef"] = json!("c".repeat(64)),
            3 => command["acknowledgePublicText"] = json!({"confirmed":true,"targetRef":reference}),
            4 => decision["key"] = json!("public_flags:other"),
            5 => decision["fields"] = json!(["new_cart", "preview"]),
            6 => decision["fields"] = json!(["preview"]),
            7 => decision["fields"] = json!(["preview", "new_cart", "not_reviewed"]),
            8 => decision["hashOwner"] = json!(snap.subscription_id),
            _ => {
                assert!(f.owner.unsubscribe(preview["hashOwner"].as_str().unwrap()));
            }
        }
        if change != 0 {
            command["acknowledgePublicHash"] = decision;
        }
        assert!(f.command(command).is_err(), "{change}");
        assert_eq!(f.history(), json!([]));
    }
    for extra in [
        Value::Null,
        json!({"confirmed":true,"targetRef":"a","fields":[]}),
        json!({"confirmed":true,"key":"unauthorized"}),
    ] {
        assert!(serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,"dispatchId":f.dispatch(),
            "command":{"type":"start","confirmed":true,"review":"x","acknowledgePublicHash":extra}
        })).is_err());
    }
}

#[tokio::test]
async fn r796_hash_reservation_requires_original_confirmed_owner_even_if_called_directly() {
    let f = setup();
    for variation in ["pending", "disconnected"] {
        let review = f.review().unwrap();
        let cached = f
            .owner
            .worker_sessions
            .take(
                f.dispatch(),
                &f.task,
                review["review"].as_str().unwrap(),
                f.owner.vault_epoch(),
            )
            .unwrap();
        if variation == "disconnected" {
            let decision = serde_json::from_value(json!({"confirmed":true,
                "hashOwner":review["hashOwner"],"targetRef":target().digest(),
                "key":"public_flags:checkout","fields":["preview","new_cart"]
            }))
            .unwrap();
            let confirm = || redis::hash_approval::confirm(&f.owner, &cached, Some(&decision));
            assert!(confirm().unwrap().is_some());
            assert!(confirm().is_err());
            assert!(f.owner.unsubscribe(review["hashOwner"].as_str().unwrap()));
        }
        let op = Operation::new(cached).unwrap();
        assert!(op.start(&f.owner).is_err());
        assert!(
            f.owner
                .worker_sessions
                .find(f.dispatch())
                .unwrap()
                .is_none()
        );
        assert_eq!(f.history(), json!([]));
    }
}

#[tokio::test]
async fn r796_hash_publishes_the_exact_original_field_order_and_only_one_matching_worker_can_claim()
{
    let f = setup();
    let op = f.operation();
    let original = target();
    let mut reversed = selected();
    reversed["redis"]["publicHash"]["fields"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let other: catalog::Target = serde_json::from_value(reversed).unwrap();
    assert!(op.publish(Projection::Flag(true)).is_err());
    assert!(op.publish(Projection::Keys(vec![0])).is_err());
    assert!(
        op.publish(redis::sample_hash("wrong", &original, &[1, 0]))
            .is_err()
    );
    assert!(
        op.publish(redis::sample_hash(&op.approval.token, &other, &[1, 0]))
            .is_err()
    );
    for values in [vec![], vec![1], vec![1, 0, 1], vec![2, 0]] {
        assert!(
            op.publish(redis::sample_hash(&op.approval.token, &original, &values))
                .is_err()
        );
    }
    op.publish(sample(&op)).unwrap();
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["state"], "ready");
    assert_eq!(status["action"], REDIS_HASH_FLAGS);
    let command = json!({"action":REDIS_HASH_FLAGS,"operationId":op.id});
    for other in [REDIS_GET, REDIS_KEYS, REDIS_COUNTERS, "redis.hget"] {
        assert!(!f.invoke(json!({"action":other,"operationId":op.id})).ok);
    }
    for argument in [
        "key", "field", "fields", "hash", "command", "script", "argv", "cursor", "view", "route",
    ] {
        let mut bad = command.clone();
        bad[argument] = json!("other");
        assert!(!f.invoke(bad).ok);
    }
    let response = f.invoke(command.clone()).result.unwrap();
    assert_eq!(
        response,
        json!({"action":REDIS_HASH_FLAGS,"operationId":op.id,
        "key":"public_flags:checkout","flags":[{"field":"preview","value":true},{"field":"new_cart","value":false}]})
    );
    redacted(&response);
    assert!(!f.invoke(command).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    for forbidden in [
        "public_flags:",
        "preview",
        "new_cart",
        "hash_reader",
        "targetRef",
        r#""flags":"#,
    ] {
        assert!(!status.to_string().contains(forbidden));
        assert!(!f.history().to_string().contains(forbidden));
    }
}

#[tokio::test]
async fn r796_hash_late_projection_and_delivery_require_unchanged_session_vault_and_source_authority()
 {
    for cause in [
        "catalog",
        "credential",
        "session",
        "session_aba",
        "server",
        "audit",
        "lease",
        "lock",
        "withdraw",
    ] {
        let f = setup();
        let early = f.operation();
        assert_eq!(
            f.command(json!({"type":"cancel","operationId":early.id}))
                .unwrap()["status"],
            "cancelling"
        );
        assert!(early.publish(sample(&early)).is_err());
        early.finish("unconfirmed");
        let op = f.operation();
        op.publish(sample(&op)).unwrap();
        match cause {
            "catalog" | "server" => {
                let mut updated = selected();
                if cause == "server" {
                    updated["redis"]["runId"] = json!("f".repeat(40));
                } else {
                    updated["redis"]["publicHash"]["fields"] = json!(["preview", "guest_cart"]);
                }
                catalog::CATALOG.set(Some(json!([updated]).to_string()));
            }
            "credential" => {
                f.vault.update(CREDENTIAL, "changed").unwrap();
            }
            "session" | "session_aba" => {
                f.db.execute("UPDATE sessions SET port=6380 WHERE id=?1", [SESSION])
                    .unwrap();
                if cause == "session_aba" {
                    f.db.execute("UPDATE sessions SET port=6379 WHERE id=?1", [SESSION])
                        .unwrap();
                }
            }
            "audit" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
                        [&op.id],
                    )
                    .unwrap();
            }
            "lease" => {
                let old = &f.lease;
                f.owner
                    .leases
                    .issue(
                        old.principal.clone(),
                        old.role,
                        "g",
                        f.owner.instance_id(),
                        old.run_id.clone(),
                        old.dispatch_id.clone(),
                        old.epoch,
                        "cli",
                        now_ms(),
                    )
                    .unwrap();
            }
            "withdraw" => assert_eq!(
                f.command(json!({"type":"cancel","operationId":op.id}))
                    .unwrap()["status"],
                "revoked"
            ),
            _ => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
        }
        assert!(op.ensure_current().is_err(), "{cause}");
        assert!(
            !f.invoke(json!({"action":REDIS_HASH_FLAGS,"operationId":op.id}))
                .ok,
            "{cause}"
        );
        if cause != "withdraw" {
            op.finish("revoked");
        }
    }
}

#[tokio::test]
async fn r796_hash_audit_missing_or_rebound_before_publish_is_denied_and_backups_have_no_live_result()
 {
    let f = setup();
    let op = f.operation();
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE audit_log SET actor='other' WHERE operation_id=?1",
            [&op.id],
        )
        .unwrap();
    assert!(op.publish(sample(&op)).is_err());
    op.finish("revoked");
    let current = f.operation();
    current.publish(sample(&current)).unwrap();
    let path = f.temp.path().join("backup.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&path)
        .unwrap();
    let backup = Connection::open(&path).unwrap();
    let live = f.owner.store_guard().unwrap();
    recover(&live.conn, now_ms()).unwrap();
    for db in [&live.conn, &backup] {
        let row:(String,String,String)=db.query_row(
            "SELECT state,policy,result FROM worker_session_receipts JOIN audit_log USING(operation_id) WHERE operation_id=?1",
            [&current.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).unwrap();
        assert_eq!(row.0, "revoked");
        assert_eq!(row.1, "worker.session.redis.hash-flags.v1");
        assert_eq!(row.2, "revoked");
    }
}
