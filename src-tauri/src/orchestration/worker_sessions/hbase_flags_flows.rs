//! The native service and HBase ACL evidence are exercised separately.
//! These tests keep the actual owner, grant, session and receipt path.
use super::*;

fn target() -> catalog::Target {
    serde_json::from_value(hbase_flags::example()).unwrap()
}
fn prepare(secret: &str) -> Fixture {
    let item = hbase_flags::example();
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    Fixture::setup(item, secret)
}
fn setup() -> Fixture {
    prepare(&"a".repeat(64))
}
pub(super) fn consent(review: &Value) -> Value {
    let row = &review["target"];
    json!({"confirmed":true,"publicFlagsOnly":true,"useVaultServiceToken":true,
        "serviceSideLogin":true,"independentReads":true,"flagsOwner":review["flagsOwner"],
        "targetRef":row["targetRef"],"scopeSha256":row["scopeSha256"],"hbaseFlags":row["hbaseFlags"]})
}
fn sample(op: &Operation) -> Projection {
    Projection::HbaseFlags(
        hbase_flags::Observation::sample(&op.approval.token, &target(), &op.id, b"10").unwrap(),
    )
}
fn claim(op: &Operation) -> Value {
    json!({"action":HBASE_FLAGS,"operationId":op.id})
}
pub(super) fn expected(id: &str) -> Value {
    json!({"operationId":id,"action":HBASE_FLAGS,"flags":[
        {"name":"status_build","value":true},{"name":"status_tests","value":false}]})
}
fn binding(review: &Value) -> Value {
    let row = &review["target"];
    json!({"type":"bindHbaseFlagsReader","decision":{"review":review["review"],
        "targetRef":row["targetRef"],"flagsOwner":review["flagsOwner"],"scopeSha256":row["scopeSha256"],
        "serviceId":row["hbaseFlags"]["serviceId"],"tokenSha256":row["hbaseFlags"]["tokenSha256"],
        "confirmed":true,"serviceOnly":true,"token":"a".repeat(64)}})
}
fn check(row: &Value) -> bool {
    catalog::parse(&json!([row]).to_string()).is_ok()
}

#[test]
fn r1146_flags_require_an_independent_nonproduction_assignment_and_session_scope() {
    let row = hbase_flags::example();
    assert!(check(&row));
    let scope = target().scope();
    assert_eq!(scope, Scope::HbaseFlags);
    assert_eq!(scope.destination(), "session:hbase-flags");
    assert_eq!(scope.command(), COMMAND);
    assert_eq!(scope.policy(), "worker.session.hbase.flags.v1");
    assert!(scope.bound_selection());
    for (k, v) in [
        ("engine", json!("redis")),
        ("principal", json!("admin")),
        ("environment", json!("production")),
        ("classification", json!("internal")),
        ("host", json!("127.0.0.1")),
        ("port", json!(8443)),
        ("hbaseFlags", Value::Null),
        ("serverMajor", json!(2)),
        ("database", json!("default")),
        ("columns", json!(["other"])),
        ("table", json!("any")),
        ("scan", json!(false)),
        (
            "hbase",
            json!({"serviceId":"a".repeat(32),"namespace":"qa","table":"status","row":"one",
            "family":"config","qualifier":"active","certificateSha256":"b".repeat(64)}),
        ),
    ] {
        let mut item = row.clone();
        item[k] = v;
        assert!(!check(&item), "{k}");
    }
    catalog::CATALOG.set(Some(json!([row]).to_string()));
    assert!(single_plan("Codex", &[HBASE_FLAGS.into()]).unwrap());
    assert!(single_plan("Taomni Built-in", &[HBASE_FLAGS.into()]).is_err());
    assert!(single_plan("Codex", &[HBASE_GET.into()]).is_err());
    for other in [
        HBASE_GET,
        HBASE_FLAGS,
        ORACLE,
        ACTION,
        "worktree:write",
        "model.request",
    ] {
        assert!(single_plan("Codex", &[HBASE_FLAGS.into(), other.into()]).is_err());
    }
    catalog::CATALOG.set(None);
}

#[test]
fn r1146_flags_validate_every_public_name_fixed_row_and_column_before_listing() {
    let row = hbase_flags::example();
    for count in 0..=9 {
        let mut item = row.clone();
        item["hbaseFlags"]["cells"] = json!(
            (0..count)
                .map(|i| json!({"name":format!("status_demo{i}"),"row":format!("flag_key{i}")}))
                .collect::<Vec<_>>()
        );
        assert_eq!(check(&item), (2..=8).contains(&count));
    }
    for (k, v) in [
        ("clusterId", json!("123")),
        ("serviceId", json!("0".repeat(32))),
        ("rootSha256", json!("c".repeat(64))),
        ("certificateSha256", json!("b".repeat(64))),
        ("tokenSha256", json!("A".repeat(64))),
        ("principalSha256", json!("0".repeat(64))),
        ("namespace", json!("system")),
        ("table", json!("accounts")),
        ("family", json!("private")),
        ("qualifier", json!("token")),
        ("range", json!("*")),
    ] {
        let mut item = row.clone();
        item["hbaseFlags"][k] = v;
        assert!(!check(&item), "{k}");
    }
    for (k, v) in [
        ("row", "flag_alpha"),
        ("name", "status_build"),
        ("name", "flag_beta"),
        ("row", "status_b"),
        ("row", "flag_aa:b"),
        ("row", "flag_k\n"),
        ("name", "status_0"),
        ("name", "status_"),
        ("name", "status_X"),
        ("table", "overlap"),
        ("name", "status_z1234567890123456789012345"),
    ] {
        let mut item = row.clone();
        item["hbaseFlags"]["cells"][1][k] = json!(v);
        assert!(!check(&item), "{v}");
    }
}
#[test]
fn r1146_flags_refuse_a_second_target_redirecting_the_same_profile_or_service() {
    let row = hbase_flags::example();
    let pair = |x: &Value| catalog::parse(&json!([row, x]).to_string()).is_ok();
    assert!(!pair(&entry()));
    let mut peer = row.clone();
    peer["id"] = json!("separate");
    peer["sessionId"] = json!(Uuid::new_v4().to_string());
    peer["credentialId"] = json!(Uuid::new_v4().to_string());
    peer["host"] = json!("second.invalid");
    peer["principal"] = json!("hb_watch_two");
    let p = &mut peer["hbaseFlags"];
    p["clusterId"] = json!(Uuid::new_v4().to_string());
    p["serviceId"] = json!("1".repeat(32));
    p["certificateSha256"] = json!("2".repeat(64));
    p["tokenSha256"] = json!("3".repeat(64));
    p["principalSha256"] = json!("4".repeat(64));
    assert!(pair(&peer));
    for k in ["sessionId", "credentialId", "host", "principal"] {
        let mut item = peer.clone();
        item[k] = row[k].clone();
        assert!(!pair(&item), "{k}");
    }
    for k in [
        "clusterId",
        "serviceId",
        "certificateSha256",
        "principalSha256",
        "tokenSha256",
    ] {
        let mut item = peer.clone();
        item["hbaseFlags"][k] = row["hbaseFlags"][k].clone();
        assert!(!pair(&item), "{k}");
    }
    let mut legacy = json!({"id":"legacy","sessionId":peer["sessionId"],"credentialId":peer["credentialId"],
        "host":"first.invalid","principal":"legacy_reader","port":8443,"environment":"test","classification":"internal",
        "engine":"hbase","hbase":{"serviceId":"c".repeat(32),"namespace":"qa","table":"status","row":"one",
            "family":"config","qualifier":"active","certificateSha256":"b".repeat(64)}});
    assert!(pair(&legacy));
    legacy["hbase"]["serviceId"] = row["hbaseFlags"]["serviceId"].clone();
    assert!(!pair(&legacy));
}

#[tokio::test]
async fn r1146_flags_bind_all_ordered_cells_and_both_target_digests_to_one_owner() {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["hbaseFlags"], true);
    assert_ne!(main.settings["hbaseFlag"], true);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["hbaseFlags"],
        true
    );
    assert!(
        execute(
            f.owner.clone(),
            "detached",
            f.request(json!({"type":"list"}))
        )
        .await
        .is_err()
    );
    let listing = f.command(json!({"type":"list"})).unwrap();
    redacted(&listing);
    assert_eq!(listing["targets"], json!([target().preview()]));
    let mut pick = json!({"type":"review","targetRef":target().digest(),"route":listing["route"]});
    assert!(f.command(pick.clone()).is_err());
    pick["oracleOwner"] = json!(main.subscription_id);
    assert!(f.command(pick).is_err());
    for cause in [
        "omitted",
        "confirmed",
        "publicFlagsOnly",
        "serviceSideLogin",
        "independentReads",
        "useVaultServiceToken",
        "flagsOwner",
        "targetRef",
        "scopeSha256",
        "serviceId",
        "clusterId",
        "ordered",
        "cells",
        "label",
        "row",
        "tokenSha256",
        "principalSha256",
        "rootSha256",
        "certificateSha256",
        "unsubscribe",
    ] {
        let r = f.review().unwrap();
        let mut ack = consent(&r);
        match cause {
            "omitted" => {}
            "flagsOwner" => ack[cause] = json!(main.subscription_id),
            "targetRef" | "scopeSha256" => ack[cause] = json!("e".repeat(64)),
            "serviceId" => ack["hbaseFlags"][cause] = json!("e".repeat(32)),
            "clusterId" => ack["hbaseFlags"][cause] = json!(Uuid::new_v4().to_string()),
            "tokenSha256" | "principalSha256" | "rootSha256" | "certificateSha256" => {
                ack["hbaseFlags"][cause] = json!("f".repeat(64))
            }
            "ordered" => ack["hbaseFlags"]["cells"].as_array_mut().unwrap().reverse(),
            "cells" => {
                ack["hbaseFlags"]["cells"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"name":"status_app","row":"flag_app"}));
            }
            "label" => ack["hbaseFlags"]["cells"][0]["name"] = json!("status_other"),
            "row" => ack["hbaseFlags"]["cells"][1]["row"] = json!("flag_other"),
            "unsubscribe" => assert!(f.owner.unsubscribe(r["flagsOwner"].as_str().unwrap())),
            _ => ack[cause] = json!(false),
        }
        let mut start = json!({"type":"start","confirmed":true,"review":r["review"]});
        if cause != "omitted" {
            start["acknowledgeFlags"] = ack;
        }
        assert!(f.command(start).is_err(), "{cause}");
        assert!(f.history().as_array().unwrap().is_empty());
    }
    let r = f.review().unwrap();
    f.command(json!({"type":"dismiss","review":r["review"]}))
        .unwrap();
    assert!(f.command(json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgeFlags":consent(&r)})).is_err());
}

#[tokio::test]
async fn r1146_flags_service_binding_is_single_use_and_cannot_reveal_or_replace_any_saved_secret() {
    let f = prepare("");
    let r = f.review().unwrap();
    assert_eq!(r["status"], "readerTokenRequired");
    let msg = binding(&r);
    let result = f.command(msg.clone()).unwrap();
    assert_eq!(result["status"], "readerBound");
    assert_eq!(result["flagsOwner"], r["flagsOwner"]);
    assert!(!result.to_string().contains(&"a".repeat(64)));
    assert!(f.command(msg).is_err());
    assert_eq!(f.history(), json!([]));
    let digest = target().digest();
    let id = format!("agent.hbase.flags.{digest}");
    assert!(f.vault.has_hbase_flags_reader(&digest).unwrap());
    assert!(!f.vault.has_oracle_reader(&digest).unwrap());
    assert!(!f.vault.has_hbase_reader(&digest).unwrap());
    assert!(f.vault.resolve(&format!("vault:{id}")).is_err());
    for kind in ["db-password", "hbase-status-token", "oracle-catalog-token"] {
        assert!(
            f.vault
                .resolve_for_kind(&format!("vault:{id}"), kind)
                .is_err()
        );
    }
    assert!(f.vault.get_fixed(&id).is_err());
    assert!(
        f.vault
            .put_fixed(&id, "db-password", "blocked", "bad")
            .is_err()
    );
    assert!(f.vault.update(&id, "bad").is_err());
    let next = f.review().unwrap();
    assert_ne!(r["review"], next["review"]);
    assert_eq!(next["status"], "review");
    assert!(f.command(binding(&next)).is_err());
    f.vault.delete(&id).unwrap();
    assert_eq!(f.review().unwrap()["status"], "readerTokenRequired");
}

#[tokio::test]
async fn r1146_flags_bind_refuses_a_foreign_service_stale_session_lock_or_stale_owner() {
    for reason in [
        "token",
        "tokenSha256",
        "serviceId",
        "scopeSha256",
        "targetRef",
        "flagsOwner",
        "serviceOnly",
        "confirmed",
        "unsubscribe",
        "lock",
        "session",
        "read",
    ] {
        let f = prepare("");
        let r = f.review().unwrap();
        let mut msg = binding(&r);
        let d = &mut msg["decision"];
        match reason {
            "serviceOnly" | "confirmed" => d[reason] = json!(false),
            "unsubscribe" => assert!(f.owner.unsubscribe(r["flagsOwner"].as_str().unwrap())),
            "lock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "session" => {
                f.db.execute_batch("UPDATE sessions SET port=8443; UPDATE sessions SET port=9443")
                    .unwrap()
            }
            "read" => {
                msg = json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgeFlags":consent(&r)})
            }
            _ => d[reason] = json!("b".repeat(64)),
        }
        assert!(f.command(msg).is_err(), "{reason}");
        assert!(
            !f.vault
                .has_hbase_flags_reader(&target().digest())
                .unwrap_or(false)
        );
    }
}

#[tokio::test]
async fn r1146_flags_publish_is_all_or_nothing_and_exposes_no_table_row_or_cluster_identity() {
    let f = setup();
    let op = f.operation();
    assert!(!f.invoke(claim(&op)).ok);
    assert!(op.publish(projection()).is_err());
    for (ticket, id) in [
        ("foreign", op.id.clone()),
        (op.approval.token.as_str(), Uuid::new_v4().to_string()),
    ] {
        let other = hbase_flags::Observation::sample(ticket, &target(), &id, b"10").unwrap();
        assert!(op.publish(Projection::HbaseFlags(other)).is_err());
    }
    let mut foreign = target();
    foreign.host = "else.invalid".into();
    let other =
        hbase_flags::Observation::sample(&op.approval.token, &foreign, &op.id, b"10").unwrap();
    assert!(op.publish(Projection::HbaseFlags(other)).is_err());
    op.publish(sample(&op)).unwrap();
    for action in [HBASE_GET, ORACLE, ACTION, "hbase.scan"] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    for field in [
        "row",
        "table",
        "qualifier",
        "cells",
        "scan",
        "namespace",
        "token",
        "name",
    ] {
        let mut pickup = claim(&op);
        pickup[field] = json!("forbidden");
        assert!(!f.invoke(pickup).ok);
    }
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["action"], HBASE_FLAGS);
    assert!(status.get("flags").is_none());
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_eq!(result, expected(&op.id));
    assert!(!f.invoke(claim(&op)).ok);
    let history = f.history();
    assert_eq!(history[0]["state"], "consumed");
    assert!(!history.to_string().contains("status_build"));
    for view in [history, status, result] {
        redacted(&view);
        for hidden in [
            "hb_watch",
            "public_qa",
            "flags_demo",
            "flag_alpha",
            "flag_beta",
            "flags.invalid",
            "certificateSha256",
            "rootSha256",
            "clusterId",
            "serviceId",
            "scopeSha256",
            "tokenSha256",
        ] {
            assert!(!view.to_string().contains(hidden));
        }
    }
}

#[tokio::test]
async fn r1146_hbase_flags_cancel_before_publication_and_withdraw_after_read_both_prevent_pickup() {
    let f = setup();
    let op = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":op.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(op.stop.is_cancelled());
    {
        let store = f.owner.store_guard().unwrap();
        assert!(op.verify_hbase_flags_stop(&store).is_ok());
        assert!(op.verify_oracle_stop(&store).is_err());
        assert!(op.verify_clickhouse_stop(&store).is_err());
        assert!(op.verify_presto_stop(&store).is_err());
        assert!(op.verify_bound_receipt(&store, false).is_err());
    }
    assert!(op.publish(sample(&op)).is_err());
    op.finish("unconfirmed");
    assert_eq!(f.history()[0]["state"], "unconfirmed");
    let ready = f.operation();
    ready.publish(sample(&ready)).unwrap();
    let cancel = json!({"type":"cancel","operationId":ready.id});
    assert_eq!(f.command(cancel.clone()).unwrap()["status"], "revoked");
    assert!(!f.invoke(claim(&ready)).ok);
    assert!(f.command(cancel).is_err());
}

#[tokio::test]
async fn r1146_hbase_flags_registration_receipt_session_and_vault_rechecked_before_delivery() {
    for reason in [
        "lease",
        "session",
        "secret",
        "vault",
        "cluster",
        "certificate",
        "label",
        "order",
        "key",
        "principal",
        "table",
        "audit",
        "receipt",
    ] {
        let f = setup();
        let op = f.operation();
        op.publish(sample(&op)).unwrap();
        match reason{
            "lease"=>{
                let l=&f.lease;
                f.owner.leases.issue(l.principal.clone(),l.role,"g",f.owner.instance_id(),
                    l.run_id.clone(),l.dispatch_id.clone(),l.epoch,"cli",now_ms()).unwrap();
            }
            "session"=>f.db.execute_batch("UPDATE sessions SET session_type='PostgreSQL';UPDATE sessions SET session_type='HBaseShell'").unwrap(),
            "secret"=>{f.vault.delete(&format!("agent.hbase.flags.{}",target().digest())).unwrap();}
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();}
            "audit"=>{f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.session.postgres.v1' WHERE operation_id=?1",[&op.id]).unwrap();}
            "receipt" => f.damage_ready_target(&op),
            _=>{
                let mut changed=hbase_flags::example();
                match reason{
                    "cluster"=>changed["hbaseFlags"]["clusterId"]=json!(Uuid::new_v4().to_string()),
                    "certificate"=>changed["hbaseFlags"]["certificateSha256"]=json!("e".repeat(64)),
                    "label"=>changed["hbaseFlags"]["cells"][0]["name"]=json!("status_changed"),
                    "order"=>changed["hbaseFlags"]["cells"].as_array_mut().unwrap().reverse(),
                    "key"=>changed["hbaseFlags"]["cells"][0]["row"]=json!("flag_changed"),
                    "principal"=>changed["hbaseFlags"]["principalSha256"]=json!("e".repeat(64)),
                    _=>changed["hbaseFlags"]["table"]=json!("flags_replacement"),
                }
                catalog::CATALOG.set(Some(json!([changed]).to_string()));
            }
        }
        assert!(op.ensure_current().is_err(), "{reason}");
        assert!(!f.invoke(claim(&op)).ok, "{reason}");
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r1146_hbase_flags_recovery_retires_both_approval_states_and_keeps_no_result_in_backups() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("hbase_flags-receipts.db");
        let copy = {
            let store = f.owner.store_guard().unwrap();
            store.backup_to_path(&path).unwrap();
            recover(&store.conn, now_ms()).unwrap();
            recover(&store.conn, now_ms()).unwrap();
            Connection::open(path).unwrap()
        };
        {
            let store = f.owner.store_guard().unwrap();
            for db in [&copy, &store.conn] {
                let (state, result, policy): (String, String, String) = db
                    .query_row(
                        "SELECT r.state,a.result,a.policy FROM worker_session_receipts r
                     JOIN audit_log a USING(operation_id) WHERE r.operation_id=?1",
                        [&op.id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .unwrap();
                assert_eq!(state, if ready { "revoked" } else { "interrupted" });
                assert_eq!(state, result);
                assert_eq!(policy, "worker.session.hbase.flags.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}

#[tokio::test]
async fn r1146_flags_saved_session_must_be_the_exact_unforwarded_v2_service() {
    let f = setup();
    let original: String =
        f.db.query_row(
            "SELECT options_json FROM sessions WHERE id=?1",
            [SESSION],
            |r| r.get(0),
        )
        .unwrap();
    for (key, value) in [
        ("hbaseConnectionMode", json!("native")),
        ("hbaseRestPath", json!("/taomni/hbase/v1/flag")),
        ("hbaseNamespace", json!("public_other")),
        ("hbaseAuthMethod", json!("kerberos")),
        ("dbSsl", json!(false)),
        ("password", json!("x")),
        ("passwordRef", json!("vault:other")),
        ("hbaseKeytabPath", json!("forbidden")),
        ("hbaseEffectiveUser", json!("other")),
        (
            "networkSettings",
            json!({"proxyKind":"none","remoteForwards":["forbidden"]}),
        ),
        (
            "networkSettings",
            json!({"proxyKind":"none","dynamicForwards":["forbidden"]}),
        ),
        (
            "networkSettings",
            json!({"proxyKind":"none","localForwards":["forbidden"]}),
        ),
        ("networkSettings", json!({"proxyKind":"system"})),
        ("privateKeyRef", json!("vault:other")),
        ("jumpSessionId", json!("x")),
    ] {
        let mut options: Value = serde_json::from_str(&original).unwrap();
        options[key] = value;
        f.db.execute(
            "UPDATE sessions SET options_json=?1 WHERE id=?2",
            params![options.to_string(), SESSION],
        )
        .unwrap();
        assert!(f.review().is_err(), "{key}");
    }
    f.db.execute(
        "UPDATE sessions SET options_json=?1 WHERE id=?2",
        params![original, SESSION],
    )
    .unwrap();
    assert!(f.review().is_ok());
}

#[tokio::test]
async fn r1146_flags_cancel_requires_original_authority_and_never_accepts_legacy_binding() {
    let f = prepare("");
    let r = f.review().unwrap();
    assert!(f.command(json!({"type":"bindHbaseReader","confirmed":true,"review":r["review"],"targetRef":target().digest(),"token":"a".repeat(64)})).is_err());
    assert!(!f.vault.has_hbase_flags_reader(&target().digest()).unwrap());
    drop(f);
    let f = setup();
    let op = f.operation();
    assert!(
        op.verify_hbase_flags_stop(&f.owner.store_guard().unwrap())
            .is_err()
    );
    let owner = op
        .approval
        .remote()
        .unwrap()
        .selection_grant
        .as_ref()
        .unwrap()
        .subscriber()
        .to_owned();
    assert!(f.owner.unsubscribe(&owner));
    assert!(op.ensure_current().is_err());
    assert!(op.publish(sample(&op)).is_err());
    assert!(!f.invoke(claim(&op)).ok);
    drop(op);
    drop(f);

    // Losing the original subscription after a successful read must
    // also prevent status and delivery, even with another main window.
    let f = setup();
    let op = f.operation();
    op.publish(sample(&op)).unwrap();
    let subscriber = op
        .approval
        .remote()
        .unwrap()
        .selection_grant
        .as_ref()
        .unwrap()
        .subscriber();
    let replacement = f.owner.subscribe("main").unwrap();
    assert_ne!(replacement.subscription_id, subscriber);
    assert!(f.owner.unsubscribe_window(subscriber, "main"));
    assert!(op.ensure_current().is_err());
    assert!(
        !f.invoke(json!({"action":"session.get","operationId":op.id}))
            .ok
    );
    assert!(!f.invoke(claim(&op)).ok);
}
