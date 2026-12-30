//! Purely disposable authority/lease contracts. A test projection cannot
//! qualify the separately guarded vendor service in panwei_hosted.rs.
use super::*;

fn target() -> catalog::Target {
    serde_json::from_value(panwei::example()).unwrap()
}
fn setup() -> Fixture {
    let item = panwei::example();
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    Fixture::setup(item, "synthetic-db-value")
}
pub(super) fn consent(review: &Value) -> Value {
    let row = &review["target"];
    json!({"confirmed":true,"metadataOnly":true,"panweiOwner":review["panweiOwner"],
        "targetRef":row["targetRef"],"database":row["database"],"schema":row["schema"],
        "table":row["table"],"columns":row["columns"],"panwei":row["panwei"]})
}
fn fields() -> Vec<panwei::Field> {
    vec![
        panwei::Field {
            name: "name".into(),
            number: 1,
            type_oid: 25,
            nullable: true,
        },
        panwei::Field {
            name: "shape_id".into(),
            number: 2,
            type_oid: 23,
            nullable: false,
        },
    ]
}
fn sample(op: &Operation) -> Projection {
    Projection::PanweiColumns(
        panwei::Observation::checked(&op.approval.token, &target(), fields()).unwrap(),
    )
}
fn claim(op: &Operation) -> Value {
    json!({"action":PANWEI,"operationId":op.id})
}
pub(super) fn expected(id: &str) -> Value {
    json!({"operationId":id,"action":PANWEI,"schema":"approved","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":false},
            {"name":"name","category":"text","nullable":true}]})
}

#[test]
fn r1076_panwei_requires_private_dns_exact_release_and_a_complete_physical_identity() {
    let item = panwei::example();
    let t = target();
    assert_eq!(t.engine.session_type(), "PanWeiDB");
    assert_eq!(t.scope().action(), PANWEI);
    assert_ne!(t.scope().policy(), Scope::PostgresColumns.policy());
    assert_eq!(t.preview()["panwei"], item["panwei"]);
    redacted(&t.preview());
    let valid = |v: &Value| catalog::parse(&json!([v]).to_string()).is_ok();
    assert!(valid(&item));
    for (key, v) in [
        ("engine", json!("postgresql")),
        ("engine", json!("openGauss")),
        ("engine", json!("mysql")),
        ("host", json!("localhost")),
        ("host", json!("127.0.0.1")),
        ("host", json!("server.example/path")),
        ("serverMajor", json!(16)),
        ("classification", json!("public")),
        ("environment", json!("production")),
        ("principal", json!("omm")),
        ("database", json!("template1")),
        ("schema", json!("pg_catalog")),
        ("schema", json!("public")),
        ("table", json!("gs_test")),
        ("columns", json!(["a", "a"])),
        ("columns", json!(["a"])),
        ("panwei", Value::Null),
        ("mariadb", mariadb::example()["mariadb"].clone()),
        ("mysql", mysql::entry()["mysql"].clone()),
        ("indexes", json!(["idx"])),
    ] {
        let mut changed = item.clone();
        changed[key] = v;
        assert!(!valid(&changed), "{key}");
    }
    for (key, v) in [
        ("release", json!("V3.0-S3.5.0_B020")),
        ("release", json!("openGauss")),
        ("versionFunction", json!("custom")),
        ("versionFunction", json!("public.pw_version")),
        ("versionSha256", json!("a".repeat(63))),
        ("rootSha256", json!("A".repeat(64))),
        ("certificateSha256", json!("b".repeat(64))),
        ("rootSha256", json!("0".repeat(64))),
        ("roleOid", json!(10)),
        ("databaseOid", json!(0)),
        ("namespaceOid", json!(2200)),
        ("relationOid", json!(128)),
        ("fileNode", json!(0)),
        ("attributeNumbers", json!([0, 1])),
        ("attributeNumbers", json!([1, 1])),
        ("attributeNumbers", json!([2, 1601])),
        ("query", json!("not accepted")),
    ] {
        let mut changed = item.clone();
        changed["panwei"][key] = v;
        assert!(!valid(&changed), "{key}");
    }
    for count in [1, 32, 33] {
        let mut v = item.clone();
        v["panwei"]["attributeNumbers"] = json!((1..=count).collect::<Vec<_>>());
        v["columns"] = json!((1..=count).map(|i| format!("name_{i}")).collect::<Vec<_>>());
        assert_eq!(valid(&v), count <= 32);
    }
}

#[test]
fn r1076_panwei_disallows_postgres_profile_aliases_and_composite_actions() {
    let item = panwei::example();
    let pair = |other: &Value| catalog::parse(&json!([item, other]).to_string());
    let mut pg = entry();
    assert!(pair(&pg).is_err());
    pg["sessionId"] = json!(Uuid::new_v4().to_string());
    pg["credentialId"] = json!(Uuid::new_v4().to_string());
    assert!(pair(&pg).is_ok());
    pg["host"] = item["host"].clone();
    pg["principal"] = item["principal"].clone();
    assert!(pair(&pg).is_err());
    let mut alias = item.clone();
    for key in ["id", "sessionId", "credentialId"] {
        alias[key] = pg[key].clone();
    }
    alias["host"] = json!("alias.invalid");
    assert!(pair(&alias).is_err());
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    assert!(single_plan("Codex", &[PANWEI.into()]).unwrap());
    assert!(single_plan("Taomni Built-in", &[PANWEI.into()]).is_err());
    for extra in [
        MARIADB,
        ACTION,
        PG_STATS,
        MYSQL,
        "worktree:write",
        "model.request",
        PANWEI,
    ] {
        assert!(single_plan("Codex", &[PANWEI.into(), extra.into()]).is_err());
    }
    assert!(single_plan("Codex", &[ACTION.into()]).is_err());
    catalog::CATALOG.set(None);
}

#[test]
fn r1076_panwei_restores_approved_order_and_rejects_duplicate_unknown_or_replaced_attributes() {
    let valid = panwei::Observation::checked("ticket", &target(), fields()).unwrap();
    assert_eq!(valid.response(&target(), "op").unwrap(), expected("op"));
    assert!(panwei::Observation::checked("", &target(), fields()).is_err());
    for change in 0..6 {
        let mut list = fields();
        match change {
            0 => list[0].number = 2,
            1 => list[0].number = 3,
            2 => list[0].name = "shape_id".into(),
            3 => list[0].type_oid = 35000,
            4 => {
                list.pop();
            }
            _ => list.push(fields().remove(0)),
        }
        assert!(panwei::Observation::checked("ticket", &target(), list).is_err());
    }
    let mut changed = target();
    changed.columns.reverse();
    assert!(valid.response(&changed, "op").is_err());
}

#[tokio::test]
async fn r1076_panwei_binds_one_main_subscriber_and_each_visible_identity_to_an_unspent_ticket() {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["panweiMetadata"], true);
    assert_ne!(main.settings["mariadbMetadata"], true);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["panweiMetadata"],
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
    let mut request =
        json!({"type":"review","route":listing["route"],"targetRef":target().digest()});
    assert!(f.command(request.clone()).is_err());
    request["mariadbOwner"] = json!(main.subscription_id);
    assert!(f.command(request).is_err());
    for cause in [
        "omitted",
        "confirm",
        "metadata",
        "owner",
        "target",
        "database",
        "schema",
        "table",
        "columns",
        "release",
        "function",
        "version",
        "root",
        "leaf",
        "role",
        "db",
        "namespace",
        "relation",
        "file",
        "numbers",
        "revoked",
    ] {
        let r = f.review().unwrap();
        let mut ack = consent(&r);
        match cause {
            "omitted" => {}
            "confirm" => ack["confirmed"] = json!(false),
            "metadata" => ack["metadataOnly"] = json!(false),
            "owner" => ack["panweiOwner"] = json!(main.subscription_id),
            "target" => ack["targetRef"] = json!("e".repeat(64)),
            "database" | "schema" | "table" => ack[cause] = json!("renamed"),
            "columns" => ack["columns"].as_array_mut().unwrap().reverse(),
            "release" => ack["panwei"]["release"] = json!("V3.0-S3.5.0"),
            "function" => ack["panwei"]["versionFunction"] = json!("version"),
            "version" => ack["panwei"]["versionSha256"] = json!("d".repeat(64)),
            "root" => ack["panwei"]["rootSha256"] = json!("d".repeat(64)),
            "leaf" => ack["panwei"]["certificateSha256"] = json!("d".repeat(64)),
            "role" => ack["panwei"]["roleOid"] = json!(17011),
            "db" => ack["panwei"]["databaseOid"] = json!(17011),
            "namespace" => ack["panwei"]["namespaceOid"] = json!(17011),
            "relation" => ack["panwei"]["relationOid"] = json!(17011),
            "file" => ack["panwei"]["fileNode"] = json!(17011),
            "numbers" => ack["panwei"]["attributeNumbers"] = json!([1, 2]),
            _ => assert!(f.owner.unsubscribe(r["panweiOwner"].as_str().unwrap())),
        }
        let mut start = json!({"type":"start","confirmed":true,"review":r["review"]});
        if cause != "omitted" {
            start["acknowledgePanwei"] = ack;
        }
        assert!(f.command(start).is_err(), "{cause}");
        assert_eq!(f.history(), json!([]));
    }
    let r = f.review().unwrap();
    let mut bad = consent(&r);
    bad["sql"] = json!("forbidden");
    for extra in [bad, Value::Null] {
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,
            "dispatchId":f.dispatch(),"command":{"type":"start","review":r["review"],
            "confirmed":true,"acknowledgePanwei":extra}}))
            .is_err()
        );
    }
    f.command(json!({"type":"dismiss","review":r["review"]}))
        .unwrap();
    assert!(f.command(json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgePanwei":consent(&r)})).is_err());
}

#[tokio::test]
async fn r1076_panwei_publishes_only_the_original_catalog_and_collects_once_without_tls_or_role_data()
 {
    let f = setup();
    let op = f.operation();
    assert!(!f.invoke(claim(&op)).ok);
    assert!(op.publish(projection()).is_err());
    for (token, t) in [
        ("unrelated", target()),
        (&*op.approval.token, {
            let mut x = target();
            x.host = "changed.invalid".into();
            x
        }),
    ] {
        let unrelated = panwei::Observation::checked(token, &t, fields()).unwrap();
        assert!(op.publish(Projection::PanweiColumns(unrelated)).is_err());
    }
    op.publish(sample(&op)).unwrap();
    for action in [MARIADB, ACTION, PG_STATS, MYSQL] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    assert!(
        !f.invoke(json!({"action":PANWEI,"operationId":op.id,"sql":"forbidden"}))
            .ok
    );
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["action"], PANWEI);
    assert!(status.get("columns").is_none());
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_eq!(result, expected(&op.id));
    redacted(&result);
    assert!(!f.invoke(claim(&op)).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    let history = f.history().to_string();
    assert!(!history.contains("shape_id"));
    for marker in [
        "pw_reader",
        "catalog.invalid",
        "versionFunction",
        "certificateSha256",
        "rootSha256",
        "fileNode",
        "attributeNumbers",
    ] {
        assert!(!history.contains(marker) && !result.to_string().contains(marker));
    }
}

#[tokio::test]
async fn r1076_panwei_cancel_before_publication_and_withdraw_after_read_both_prevent_pickup() {
    let f = setup();
    let op = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":op.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(op.stop.is_cancelled());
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
async fn r1076_panwei_registration_receipt_session_and_vault_rechecked_before_delivery() {
    for reason in [
        "lease",
        "session",
        "secret",
        "vault",
        "certificate",
        "release",
        "number",
        "role",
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
            "session"=>f.db.execute_batch("UPDATE sessions SET session_type='PostgreSQL';UPDATE sessions SET session_type='PanWeiDB'").unwrap(),
            "secret"=>{f.vault.update(CREDENTIAL,"changed").unwrap();}
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();}
            "audit"=>{f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.session.postgres.v1' WHERE operation_id=?1",[&op.id]).unwrap();}
            "receipt" => f.damage_ready_target(&op),
            _=>{
                let mut changed=panwei::example();
                match reason{
                    "certificate"=>changed["panwei"]["certificateSha256"]=json!("e".repeat(64)),
                    "release"=>changed["panwei"]["release"]=json!("V3.0-S3.5.0"),
                    "number"=>changed["panwei"]["attributeNumbers"]=json!([1,2]),
                    _=>changed["panwei"]["roleOid"]=json!(17111),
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
async fn r1076_panwei_recovery_retires_both_approval_states_and_keeps_no_result_in_backups() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("panwei-receipts.db");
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
                assert_eq!(policy, "worker.session.panweidb.columns.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}
