//! Purely disposable authority/lease contracts. A test projection cannot
//! qualify the separately guarded vendor service in presto_hosted.rs.
use super::*;

fn target() -> catalog::Target {
    serde_json::from_value(presto::example()).unwrap()
}
fn setup() -> Fixture {
    let item = presto::example();
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    Fixture::setup(item, "synthetic-db-value")
}
pub(super) fn consent(review: &Value) -> Value {
    let row = &review["target"];
    json!({"confirmed":true,"metadataOnly":true,"useHttpsWithVault":true,"singleCoordinator":true,"readOnlyTransaction":true,"acknowledgeSelectGrant":true,"prestoOwner":review["prestoOwner"],
        "targetRef":row["targetRef"],"database":row["database"],"schema":row["schema"],
        "table":row["table"],"columns":row["columns"],"presto":row["presto"]})
}
fn fields() -> Vec<presto::Field> {
    vec![
        presto::Field {
            name: "shape_id".into(),
            position: 1,
            sql_type: "bigint".into(),
            nullable: true,
        },
        presto::Field {
            name: "name".into(),
            position: 2,
            sql_type: "varchar".into(),
            nullable: true,
        },
    ]
}
fn sample(op: &Operation) -> Projection {
    Projection::PrestoColumns(
        presto::Observation::checked(&op.approval.token, &target(), fields()).unwrap(),
    )
}
fn claim(op: &Operation) -> Value {
    json!({"action":PRESTO,"operationId":op.id})
}
pub(super) fn expected(id: &str) -> Value {
    json!({"operationId":id,"action":PRESTO,"catalog":"sandbox","schema":"geometry","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":true},
            {"name":"name","category":"text","nullable":true}]})
}

#[test]
fn r1116_presto_requires_private_dns_exact_release_and_a_complete_logical_identity() {
    let item = presto::example();
    let t = target();
    assert_eq!(t.engine.session_type(), "Presto");
    assert_eq!(t.scope().action(), PRESTO);
    assert_ne!(t.scope().policy(), Scope::PostgresColumns.policy());
    assert_eq!(t.preview()["presto"], item["presto"]);
    redacted(&t.preview());
    let valid = |v: &Value| catalog::parse(&json!([v]).to_string()).is_ok();
    assert!(valid(&item));
    for (key, v) in [
        ("engine", json!("postgresql")),
        ("engine", json!("clickhouse")),
        ("engine", json!("trino")),
        ("trino", trino::example()["trino"].clone()),
        ("engine", json!("mysql")),
        ("host", json!("localhost")),
        ("host", json!("127.0.0.1")),
        ("host", json!("server.example/path")),
        ("serverMajor", json!(16)),
        ("classification", json!("public")),
        ("environment", json!("production")),
        ("principal", json!("default")),
        ("port", json!(8123)),
        ("port", json!(9030)),
        ("port", json!(9440)),
        ("database", json!("system")),
        ("schema", json!("pg_catalog")),
        ("schema", json!("sys")),
        ("table", json!("db.table")),
        ("columns", json!(["a", "a"])),
        ("columns", json!(["a"])),
        ("presto", Value::Null),
        ("starrocks", starrocks::example()["starrocks"].clone()),
        ("clickhouse", clickhouse::example()["clickhouse"].clone()),
        ("mariadb", mariadb::example()["mariadb"].clone()),
        ("panwei", panwei::example()["panwei"].clone()),
        ("mysql", mysql::entry()["mysql"].clone()),
        ("indexes", json!(["idx"])),
    ] {
        let mut changed = item.clone();
        changed[key] = v;
        assert!(!valid(&changed), "{key}");
    }
    for (key, v) in [
        ("release", json!("0.301")),
        ("release", json!("300")),
        ("nodeId", Value::Null),
        ("nodeId", json!("a-b-")),
        ("nodeId", json!("unexpected node")),
        ("nodeId", json!("a".repeat(64))),
        ("nodeId", json!("not--allowed")),
        ("nodeId", json!("A-B")),
        ("connector", json!("hive")),
        ("release", json!(484)),
        ("connector", json!("iceberg")),
        ("accessControl", json!("allow-all")),
        ("sessionPort", json!(8443)),
        ("rootSha256", json!("a".repeat(63))),
        ("rootSha256", json!("A".repeat(64))),
        ("certificateSha256", json!("b".repeat(64))),
        ("readerHost", json!("unused")),
        ("transaction", json!("NONE")),
        (
            "columns",
            json!([{"dataType":"json","nullable":true},{"dataType":"varchar","nullable":true}]),
        ),
        (
            "columns",
            json!([{"dataType":"int","nullable":true},{"dataType":"varchar"}]),
        ),
        ("columns", json!([])),
        ("query", json!("not accepted")),
    ] {
        let mut changed = item.clone();
        changed["presto"][key] = v;
        assert!(!valid(&changed), "{key}");
    }
    for count in [1, 32, 33] {
        let mut v = item.clone();
        v["presto"]["columns"] = json!(vec![json!({"dataType":"varchar","nullable":true}); count]);
        v["columns"] = json!((1..=count).map(|i| format!("name_{i}")).collect::<Vec<_>>());
        assert_eq!(valid(&v), count <= 32);
    }
}

#[test]
fn r1116_presto_disallows_postgres_profile_aliases_and_composite_actions() {
    let item = presto::example();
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
    assert!(single_plan("Codex", &[PRESTO.into()]).unwrap());
    assert!(single_plan("Taomni Built-in", &[PRESTO.into()]).is_err());
    for extra in [
        TRINO,
        STARROCKS,
        CLICKHOUSE,
        MARIADB,
        PANWEI,
        ACTION,
        PG_STATS,
        MYSQL,
        "worktree:write",
        "model.request",
        PRESTO,
    ] {
        assert!(single_plan("Codex", &[PRESTO.into(), extra.into()]).is_err());
    }
    assert!(single_plan("Codex", &[ACTION.into()]).is_err());
    catalog::CATALOG.set(None);
}

#[test]
fn r1116_presto_requires_complete_physical_order_and_rejects_duplicate_unknown_or_replaced_attributes()
 {
    let valid = presto::Observation::checked("ticket", &target(), fields()).unwrap();
    assert_eq!(valid.response(&target(), "op").unwrap(), expected("op"));
    assert!(presto::Observation::checked("", &target(), fields()).is_err());
    for change in 0..7 {
        let mut list = fields();
        match change {
            0 => list[0].position = 2,
            1 => list[0].position = 3,
            2 => list[0].name = "name".into(),
            3 => list[0].sql_type = "int".into(),
            5 => list[0].nullable = false,
            4 => {
                list.pop();
            }
            _ => list.push(fields().remove(0)),
        }
        assert!(presto::Observation::checked("ticket", &target(), list).is_err());
    }
    let mut changed = target();
    changed.columns.reverse();
    assert!(valid.response(&changed, "op").is_err());
}

#[tokio::test]
async fn r1116_presto_binds_one_main_subscriber_and_each_visible_identity_to_an_unspent_ticket() {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["prestoMetadata"], true);
    assert_ne!(main.settings["mariadbMetadata"], true);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["prestoMetadata"],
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
        "vaultLogin",
        "owner",
        "target",
        "database",
        "schema",
        "table",
        "columns",
        "release",
        "connector",
        "accessControl",
        "singleCoordinator",
        "nodeId",
        "readOnlyTransaction",
        "acknowledgeSelectGrant",
        "rootSha256",
        "certificateSha256",
        "shapes",
        "nullable",
        "revoked",
    ] {
        let r = f.review().unwrap();
        let mut ack = consent(&r);
        match cause {
            "omitted" => {}
            "confirm" => ack["confirmed"] = json!(false),
            "metadata" => ack["metadataOnly"] = json!(false),
            "vaultLogin" => ack["useHttpsWithVault"] = json!(false),
            "owner" => ack["prestoOwner"] = json!(main.subscription_id),
            "target" => ack["targetRef"] = json!("e".repeat(64)),
            "database" | "schema" | "table" => ack[cause] = json!("renamed"),
            "columns" => ack["columns"].as_array_mut().unwrap().reverse(),
            "nodeId" | "release" | "connector" | "accessControl" => {
                ack["presto"][cause] = json!("changed")
            }
            "singleCoordinator" | "readOnlyTransaction" | "acknowledgeSelectGrant" => {
                ack[cause] = json!(false)
            }
            "rootSha256" | "certificateSha256" => ack["presto"][cause] = json!("f".repeat(64)),
            "shapes" => ack["presto"]["columns"][0]["dataType"] = json!("int"),
            "nullable" => ack["presto"]["columns"][0]["nullable"] = json!(false),
            _ => assert!(f.owner.unsubscribe(r["prestoOwner"].as_str().unwrap())),
        }
        let mut start = json!({"type":"start","confirmed":true,"review":r["review"]});
        if cause != "omitted" {
            start["acknowledgePresto"] = ack;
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
            "confirmed":true,"acknowledgePresto":extra}}))
            .is_err()
        );
    }
    f.command(json!({"type":"dismiss","review":r["review"]}))
        .unwrap();
    assert!(f.command(json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgePresto":consent(&r)})).is_err());
}

#[tokio::test]
async fn r1116_presto_publishes_only_the_original_catalog_and_collects_once_without_tls_or_role_data()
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
        let unrelated = presto::Observation::checked(token, &t, fields()).unwrap();
        assert!(op.publish(Projection::PrestoColumns(unrelated)).is_err());
    }
    op.publish(sample(&op)).unwrap();
    for action in [
        TRINO, STARROCKS, CLICKHOUSE, MARIADB, PANWEI, ACTION, PG_STATS, MYSQL,
    ] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    assert!(
        !f.invoke(json!({"action":PRESTO,"operationId":op.id,"sql":"forbidden"}))
            .ok
    );
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["action"], PRESTO);
    assert!(status.get("columns").is_none());
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_eq!(result, expected(&op.id));
    redacted(&result);
    assert!(!f.invoke(claim(&op)).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    let history = f.history().to_string();
    assert!(!history.contains("shape_id"));
    for marker in [
        "ps_reader",
        "qa-coordinator",
        "nodeId",
        "presto.invalid",
        "accessControl",
        "certificateSha256",
        "rootSha256",
        "sql-standard",
        "witness",
        "dataType",
    ] {
        assert!(!history.contains(marker) && !result.to_string().contains(marker));
    }
}

#[tokio::test]
async fn r1116_presto_cancel_before_publication_and_withdraw_after_read_both_prevent_pickup() {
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
        assert!(op.verify_clickhouse_stop(&store).is_err());
        assert!(op.verify_presto_stop(&store).is_ok());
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
async fn r1116_presto_registration_receipt_session_and_vault_rechecked_before_delivery() {
    for reason in [
        "lease",
        "session",
        "secret",
        "vault",
        "node",
        "certificate",
        "release",
        "number",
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
            "session"=>f.db.execute_batch("UPDATE sessions SET session_type='PostgreSQL';UPDATE sessions SET session_type='Presto'").unwrap(),
            "secret"=>{f.vault.update(CREDENTIAL,"changed").unwrap();}
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();}
            "audit"=>{f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.session.postgres.v1' WHERE operation_id=?1",[&op.id]).unwrap();}
            "receipt" => f.damage_ready_target(&op),
            _=>{
                let mut changed=presto::example();
                match reason{
                    "node"=>changed["presto"]["nodeId"]=json!("changed"),
                    "certificate"=>changed["presto"]["certificateSha256"]=json!("e".repeat(64)),
                    "release"=>changed["presto"]["release"]=json!("485"),
                    "number"=>changed["presto"]["columns"][0]["dataType"]=json!("int"),
                    _=>changed["table"]=json!("replacement"),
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
async fn r1116_presto_recovery_retires_both_approval_states_and_keeps_no_result_in_backups() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("presto-receipts.db");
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
                assert_eq!(policy, "worker.session.presto.columns.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}

#[tokio::test]
async fn r1116_presto_rejects_other_saved_protocols_redirects_and_an_http_port_in_the_session() {
    let f = setup();
    let ok = || catalog::Source::capture(&f.owner, &target().digest()).is_ok();
    assert!(ok());
    let original: String =
        f.db.query_row(
            "SELECT options_json FROM sessions WHERE id=?1",
            [SESSION],
            |r| r.get(0),
        )
        .unwrap();
    for (key, bad) in [
        ("dbChProtocol", json!("HTTP")),
        ("dbCatalog", json!("external")),
        ("dbPrestoDialect", json!("trino")),
        ("dbPrestoDialect", json!("Presto")),
        ("dbPrestoDialect", Value::Null),
        ("dbChProtocol", Value::Null),
        ("dbSsl", json!(false)),
        ("dbHttpPort", json!("8123")),
        ("dbHttpPort", json!(8443)),
        ("dbHttpPort", json!("08443")),
        ("dbDatabase", json!("default")),
        ("passwordRef", json!("vault:other")),
        ("password", json!("ignored")),
        ("proxyCommand", json!("ignored")),
        (
            "networkSettings",
            json!({"proxyKind":"none","remoteForwards":[{}]}),
        ),
    ] {
        let mut changed: Value = serde_json::from_str(&original).unwrap();
        changed[key] = bad;
        f.db.execute(
            "UPDATE sessions SET options_json=?1 WHERE id=?2",
            params![changed.to_string(), SESSION],
        )
        .unwrap();
        assert!(!ok(), "{key}");
    }
    f.db.execute(
        "UPDATE sessions SET options_json=?1, port=9030 WHERE id=?2",
        params![original, SESSION],
    )
    .unwrap();
    assert!(!ok());
    f.db.execute("UPDATE sessions SET port=8443 WHERE id=?1", [SESSION])
        .unwrap();
    assert!(ok());
}

#[test]
fn r1116_presto_forbids_shared_coordinator_leaf_origins_and_principals_without_blocking_distinct_services()
 {
    let first = presto::example();
    let mut second = first.clone();
    second["id"] = json!("another");
    second["sessionId"] = json!(Uuid::new_v4().to_string());
    second["credentialId"] = json!(Uuid::new_v4().to_string());
    second["principal"] = json!("ps_different");
    second["host"] = json!("alias.invalid");
    let valid = |v: &Value| catalog::parse(&json!([first, v]).to_string()).is_ok();
    assert!(!valid(&second));
    second["presto"]["certificateSha256"] = json!("e".repeat(64));
    assert!(!valid(&second));
    second["presto"]["nodeId"] = json!("different-node");
    assert!(valid(&second));
    second["host"] = first["host"].clone();
    assert!(!valid(&second));
    let mut other = entry();
    for key in ["host", "sessionId", "credentialId"] {
        other[key] = second[key].clone();
    }
    assert!(valid(&other));
    other["port"] = json!(8443);
    assert!(!valid(&other));
}

#[tokio::test]
async fn r1116_presto_only_a_durable_current_cancel_can_authorize_exact_query_control() {
    let f = setup();
    let op = f.operation();
    let allowed = || {
        op.verify_presto_stop(&f.owner.store_guard().unwrap())
            .is_ok()
    };
    assert!(!allowed());
    op.stop.cancel();
    assert!(!allowed());
    op.finish("unconfirmed");
    assert!(!allowed());
    let op = f.operation();
    let allowed = || {
        op.verify_presto_stop(&f.owner.store_guard().unwrap())
            .is_ok()
    };
    f.command(json!({"type":"cancel","operationId":op.id}))
        .unwrap();
    assert!(allowed());
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE audit_log SET result='reading' WHERE operation_id=?1",
            [&op.id],
        )
        .unwrap();
    assert!(!allowed());
    op.finish("unconfirmed");
}

#[test]
fn r1116_presto_and_trino_registrations_require_distinct_coordinators_and_authority() {
    let ps = presto::example();
    let mut tr = trino::example();
    tr["sessionId"] = json!(Uuid::new_v4().to_string());
    tr["credentialId"] = json!(Uuid::new_v4().to_string());
    let allowed = |a: &Value, b: &Value| catalog::parse(&json!([a, b]).to_string()).is_ok();
    assert!(!allowed(&ps, &tr) && !allowed(&tr, &ps));
    tr["trino"]["certificateSha256"] = json!("a".repeat(64));
    assert!(allowed(&ps, &tr) && allowed(&tr, &ps));
    tr["host"] = ps["host"].clone();
    assert!(!allowed(&ps, &tr) && !allowed(&tr, &ps));
    let a = target();
    let b: catalog::Target = serde_json::from_value(trino::example()).unwrap();
    assert!(presto::approved(&b).is_err() && trino::approved(&a).is_err());
    assert_ne!(a.scope().policy(), b.scope().policy());
    assert_ne!(a.digest(), b.digest());
}
#[tokio::test]
async fn r1116_presto_stop_and_approval_cannot_be_substituted_by_saved_trino_dialect() {
    let f = setup();
    let r = f.review().unwrap();
    let ack = consent(&r);
    // A payload from our own dialect must fail during parsing. Also
    // exercise authorization with a well-formed foreign consent.
    assert!(
        serde_json::from_value::<Request>(json!({
            "generation":"g","taskId":f.task,"dispatchId":f.dispatch(),
            "command":{"type":"start","confirmed":true,"review":r["review"],"acknowledgeTrino":ack}
        }))
        .is_err()
    );
    let mut other = r.clone();
    other["trinoOwner"] = r["prestoOwner"].clone();
    other["target"]["trino"] = trino::example()["trino"].clone();
    let foreign = super::trino_flows::consent(&other);
    assert!(
        f.command(
            json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgeTrino":foreign})
        )
        .is_err()
    );
    assert_eq!(f.history(), json!([]));
    let op = f.operation();
    assert!(
        f.command(json!({"type":"cancel","operationId":op.id}))
            .is_ok()
    );
    let store = f.owner.store_guard().unwrap();
    assert!(op.verify_presto_stop(&store).is_ok());
    assert!(op.verify_trino_stop(&store).is_err());
    drop(store);
    op.finish("unconfirmed");
}
