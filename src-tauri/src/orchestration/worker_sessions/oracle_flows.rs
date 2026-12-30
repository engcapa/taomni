//! Purely disposable authority/lease contracts. A test projection cannot
//! qualify the separately guarded vendor service in oracle_hosted.rs.
use super::*;

fn target() -> catalog::Target {
    serde_json::from_value(oracle::example()).unwrap()
}
fn setup() -> Fixture {
    let item = oracle::example();
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    Fixture::setup(item, &"a".repeat(64))
}
pub(super) fn consent(review: &Value) -> Value {
    let row = &review["target"];
    json!({"confirmed":true,"metadataOnly":true,"useVaultServiceToken":true,"serviceSideLogin":true,"readOnlyTransaction":true,"publicReadGrant":true,"oracleOwner":review["oracleOwner"],
        "targetRef":row["targetRef"],"database":row["database"],"schema":row["schema"],
        "table":row["table"],"columns":row["columns"],"oracle":row["oracle"]})
}
fn sample(op: &Operation) -> Projection {
    Projection::OracleColumns(
        oracle::Observation::sample(&op.approval.token, &target(), &op.id).unwrap(),
    )
}
fn claim(op: &Operation) -> Value {
    json!({"action":ORACLE,"operationId":op.id})
}
pub(super) fn expected(id: &str) -> Value {
    json!({"operationId":id,"action":ORACLE,"schema":"geometry","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":false},
            {"name":"name","category":"text","nullable":true}]})
}

#[test]
fn r1136_oracle_requires_private_dns_exact_release_and_a_complete_logical_identity() {
    let item = oracle::example();
    let t = target();
    assert_eq!(t.engine.session_type(), "Oracle");
    assert_eq!(t.scope().action(), ORACLE);
    assert_ne!(t.scope().policy(), Scope::PostgresColumns.policy());
    assert_eq!(t.preview()["oracle"], item["oracle"]);
    redacted(&t.preview());
    let valid = |v: &Value| catalog::parse(&json!([v]).to_string()).is_ok();
    assert!(valid(&item));
    for (key, v) in [
        ("engine", json!("postgresql")),
        ("sqlserver", sqlserver::example()["sqlserver"].clone()),
        ("engine", json!("clickhouse")),
        ("engine", json!("trino")),
        ("engine", json!("presto")),
        ("presto", presto::example()["presto"].clone()),
        ("trino", trino::example()["trino"].clone()),
        ("engine", json!("mysql")),
        ("host", json!("localhost")),
        ("host", json!("127.0.0.1")),
        ("host", json!("server.example/path")),
        ("serverMajor", json!(15)),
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
        ("oracle", Value::Null),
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
        ("release", json!("19.19.0.0.0")),
        ("release", json!("19.021.0.0.0")),
        ("release", json!("21.2.0.0.0")),
        ("release", json!("19.25.0.1.0")),
        ("serviceId", json!("bad")),
        ("sessionPort", json!(1521)),
        ("serviceId", json!("0a1519b0-f3d3-189b-adc9-de71744bdeda")),
        ("sessionPort", json!(9443)),
        ("rootSha256", json!("0".repeat(64))),
        ("rootSha256", json!("c".repeat(64))),
        ("certificateSha256", json!("A".repeat(64))),
        ("tokenSha256", json!("d".repeat(64))),
        ("databaseRootSha256", json!("b".repeat(64))),
        ("pdbName", json!("cdb_root")),
        ("dbUniqueName", json!("sys")),
        ("instanceName", json!("node.org")),
        ("userId", json!(123)),
        ("ownerId", json!(0)),
        ("objectId", json!(-1)),
        ("dataObjectId", json!(4294967296_i64)),
        ("createdAt", json!("2025-02-29 00:00:00")),
        ("lastDdlAt", json!("2025-02-28 00:00:00")),
        ("columns", json!([])),
        ("sql", json!("none")),
        ("serviceToken", json!("forbidden")),
    ] {
        let mut changed = item.clone();
        changed["oracle"][key] = v;
        assert!(!valid(&changed), "{key}");
    }
    for count in [1, 32, 33] {
        let mut v = item.clone();
        v["oracle"]["columns"] = json!(vec![
            json!({"dataType":"varchar2","maxBytes":12,"precision":0,"nullable":true});
            count
        ]);
        v["columns"] = json!((1..=count).map(|i| format!("name_{i}")).collect::<Vec<_>>());
        assert_eq!(valid(&v), count <= 32);
    }
}

#[test]
fn r1136_oracle_disallows_postgres_profile_aliases_and_composite_actions() {
    let item = oracle::example();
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
    assert!(single_plan("Codex", &[ORACLE.into()]).unwrap());
    assert!(single_plan("Taomni Built-in", &[ORACLE.into()]).is_err());
    for extra in [
        SQLSERVER,
        PRESTO,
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
        ORACLE,
    ] {
        assert!(single_plan("Codex", &[ORACLE.into(), extra.into()]).is_err());
    }
    assert!(single_plan("Codex", &[ACTION.into()]).is_err());
    catalog::CATALOG.set(None);
}

#[tokio::test]
async fn r1136_oracle_binds_one_main_subscriber_and_each_visible_identity_to_an_unspent_ticket() {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["oracleMetadata"], true);
    assert_ne!(main.settings["mariadbMetadata"], true);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["oracleMetadata"],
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
        "serviceId",
        "createdAt",
        "serviceSideLogin",
        "instanceName",
        "readOnlyTransaction",
        "publicReadGrant",
        "rootSha256",
        "certificateSha256",
        "shapes",
        "nullable",
        "objectId",
        "ownerId",
        "lastDdlAt",
        "maxBytes",
        "revoked",
    ] {
        let r = f.review().unwrap();
        let mut ack = consent(&r);
        match cause {
            "omitted" => {}
            "confirm" => ack["confirmed"] = json!(false),
            "metadata" => ack["metadataOnly"] = json!(false),
            "vaultLogin" => ack["useVaultServiceToken"] = json!(false),
            "owner" => ack["oracleOwner"] = json!(main.subscription_id),
            "target" => ack["targetRef"] = json!("e".repeat(64)),
            "database" | "schema" | "table" => ack[cause] = json!("renamed"),
            "columns" => ack["columns"].as_array_mut().unwrap().reverse(),
            "instanceName" | "release" | "serviceId" | "createdAt" => {
                ack["oracle"][cause] = json!("changed")
            }
            "serviceSideLogin" | "readOnlyTransaction" | "publicReadGrant" => {
                ack[cause] = json!(false)
            }
            "rootSha256" | "certificateSha256" => ack["oracle"][cause] = json!("f".repeat(64)),
            "shapes" => ack["oracle"]["columns"][0]["dataType"] = json!("bigint"),
            "objectId" => ack["oracle"]["objectId"] = json!(1234),
            "ownerId" => ack["oracle"]["ownerId"] = json!(6),
            "lastDdlAt" => ack["oracle"]["lastDdlAt"] = json!("2026-01-02 04:00:00"),
            "maxBytes" => ack["oracle"]["columns"][1]["maxBytes"] = json!(49),
            "nullable" => ack["oracle"]["columns"][0]["nullable"] = json!(true),
            _ => assert!(f.owner.unsubscribe(r["oracleOwner"].as_str().unwrap())),
        }
        let mut start = json!({"type":"start","confirmed":true,"review":r["review"]});
        if cause != "omitted" {
            start["acknowledgeOracle"] = ack;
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
            "confirmed":true,"acknowledgeOracle":extra}}))
            .is_err()
        );
    }
    f.command(json!({"type":"dismiss","review":r["review"]}))
        .unwrap();
    assert!(f.command(json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgeOracle":consent(&r)})).is_err());
}

#[tokio::test]
async fn r1136_oracle_publishes_only_the_original_catalog_and_collects_once_without_tls_or_role_data()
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
        let unrelated = oracle::Observation::sample(token, &t, &op.id).unwrap();
        assert!(op.publish(Projection::OracleColumns(unrelated)).is_err());
    }
    op.publish(sample(&op)).unwrap();
    for action in [
        SQLSERVER, PRESTO, TRINO, STARROCKS, CLICKHOUSE, MARIADB, PANWEI, ACTION, PG_STATS, MYSQL,
    ] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    assert!(
        !f.invoke(json!({"action":ORACLE,"operationId":op.id,"sql":"forbidden"}))
            .ok
    );
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["action"], ORACLE);
    assert!(status.get("columns").is_none());
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_eq!(result, expected(&op.id));
    redacted(&result);
    assert!(!f.invoke(claim(&op)).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    let history = f.history().to_string();
    assert!(!history.contains("shape_id"));
    for marker in [
        "or_reader",
        "sandbox",
        "instanceName",
        "oracle.invalid",
        "createdAt",
        "certificateSha256",
        "rootSha256",
        "serviceId",
        "witness",
        "dataType",
    ] {
        assert!(!history.contains(marker) && !result.to_string().contains(marker));
    }
}

#[tokio::test]
async fn r1136_oracle_cancel_before_publication_and_withdraw_after_read_both_prevent_pickup() {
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
        assert!(op.verify_oracle_stop(&store).is_ok());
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
async fn r1136_oracle_registration_receipt_session_and_vault_rechecked_before_delivery() {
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
            "session"=>f.db.execute_batch("UPDATE sessions SET session_type='PostgreSQL';UPDATE sessions SET session_type='Oracle'").unwrap(),
            "secret"=>{f.vault.delete(&format!("agent.oracle.metadata.{}",target().digest())).unwrap();}
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();}
            "audit"=>{f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.session.postgres.v1' WHERE operation_id=?1",[&op.id]).unwrap();}
            "receipt" => f.damage_ready_target(&op),
            _=>{
                let mut changed=oracle::example();
                match reason{
                    "node"=>changed["oracle"]["instanceName"]=json!("changed"),
                    "certificate"=>changed["oracle"]["certificateSha256"]=json!("e".repeat(64)),
                    "release"=>changed["oracle"]["release"]=json!("19.25.0.0.0"),
                    "number"=>changed["oracle"]["columns"][1]["maxBytes"]=json!(128),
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
async fn r1136_oracle_recovery_retires_both_approval_states_and_keeps_no_result_in_backups() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("oracle-receipts.db");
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
                assert_eq!(policy, "worker.session.oracle.columns.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}

#[tokio::test]
async fn r1136_oracle_rejects_other_saved_protocols_redirects_and_an_http_port_in_the_session() {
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
        ("dbInstance", json!("MSORACLE")),
        ("dbDriver", json!("custom")),
        ("wallet", json!("ignored")),
        ("tnsAdmin", json!("ignored")),
        ("dbRedisIndex", json!("0")),
        ("trustServerCertificate", json!(true)),
        ("dbTrustServerCertificate", json!(false)),
        ("integratedSecurity", json!(true)),
        ("connectionString", json!("data source=other")),
        ("instanceName", json!("local")),
        ("dbCatalog", json!("external")),
        ("dbPrestoDialect", json!("trino")),
        ("dbPrestoDialect", json!("presto")),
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
    f.db.execute("UPDATE sessions SET port=2484 WHERE id=?1", [SESSION])
        .unwrap();
    assert!(ok());
}

#[tokio::test]
async fn r1136_oracle_owner_and_cancellation_cannot_use_other_database_authority() {
    let f = setup();
    let r = f.review().unwrap();
    let ack = consent(&r);
    // The Oracle payload is malformed for Presto. Check both the wire
    // rejection and the separate authorization of a valid foreign payload.
    assert!(
        serde_json::from_value::<Request>(json!({
            "generation":"g","taskId":f.task,"dispatchId":f.dispatch(),
            "command":{"type":"start","confirmed":true,"review":r["review"],"acknowledgePresto":ack}
        }))
        .is_err()
    );
    let mut other = r.clone();
    other["prestoOwner"] = r["oracleOwner"].clone();
    let target: catalog::Target = serde_json::from_value(presto::example()).unwrap();
    other["target"] = target.preview();
    let foreign = super::presto_flows::consent(&other);
    assert!(
        f.command(json!({
            "type":"start","confirmed":true,"review":r["review"],"acknowledgePresto":foreign
        }))
        .is_err()
    );
    assert_eq!(f.history(), json!([]));
    let op = f.operation();
    let mut fake = oracle::example();
    fake["oracle"]["serviceId"] = json!(Uuid::new_v4().to_string());
    let other: catalog::Target = serde_json::from_value(fake).unwrap();
    let swapped = oracle::Observation::sample(&op.approval.token, &other, &op.id).unwrap();
    assert!(op.publish(Projection::OracleColumns(swapped)).is_err());
    assert!(
        f.command(json!({"type":"cancel","operationId":op.id}))
            .is_ok()
    );
    let store = f.owner.store_guard().unwrap();
    assert!(op.verify_presto_stop(&store).is_err());
    assert!(op.verify_trino_stop(&store).is_err());
    drop(store);
    op.finish("unconfirmed");
}

#[test]
fn r1136_oracle_disjoint_services_must_not_reuse_an_authority_or_login() {
    let t = oracle::example();
    let mut other = t.clone();
    other["id"] = json!("alternate");
    other["host"] = json!("two.invalid");
    other["sessionId"] = json!(Uuid::new_v4().to_string());
    other["credentialId"] = json!(Uuid::new_v4().to_string());
    let valid = |o: &Value| catalog::parse(&json!([t, o]).to_string()).is_ok();
    assert!(!valid(&other));
    other["oracle"]["serviceId"] = json!(Uuid::new_v4().to_string());
    other["oracle"]["dbUniqueName"] = json!("remote");
    for (key, letter) in [
        ("certificateSha256", "2"),
        ("tokenSha256", "3"),
        ("databaseRootSha256", "4"),
    ] {
        other["oracle"][key] = json!(letter.repeat(64))
    }
    assert!(valid(&other));
    for key in [
        "certificateSha256",
        "tokenSha256",
        "databaseRootSha256",
        "serviceId",
        "dbUniqueName",
    ] {
        let mut changed = other.clone();
        changed["oracle"][key] = t["oracle"][key].clone();
        assert!(!valid(&changed), "{key}");
    }
    let mut pg = entry();
    pg["host"] = t["host"].clone();
    for id in ["sessionId", "credentialId"] {
        pg[id] = json!(Uuid::new_v4().to_string())
    }
    assert!(valid(&pg));
    for port in [9443, 2484] {
        pg["port"] = json!(port);
        assert!(!valid(&pg));
    }
}

#[test]
fn r1136_oracle_limits_byte_semantics_and_exact_integer_precision() {
    for (name, min, max, prec) in [
        ("number", 22, 22, 1),
        ("number", 22, 22, 18),
        ("varchar2", 1, 4000, 0),
        ("char", 1, 2000, 0),
        ("date", 7, 7, 0),
    ] {
        for bytes in [min, max, min - 1, max + 1, 0, -1, 65536] {
            for precision in [prec, 19, -1] {
                let mut t = oracle::example();
                t["oracle"]["columns"][0] = json!({"dataType":name,"maxBytes":bytes,"precision":precision,"nullable":false});
                assert_eq!(
                    catalog::parse(&json!([t]).to_string()).is_ok(),
                    precision == prec && (min..=max).contains(&bytes)
                );
            }
        }
    }
}
fn binding(r: &Value) -> Value {
    json!({"type":"bindOracleReader","decision":{"review":r["review"],"targetRef":r["target"]["targetRef"],"oracleOwner":r["oracleOwner"],
      "serviceId":r["target"]["oracle"]["serviceId"],"tokenSha256":r["target"]["oracle"]["tokenSha256"],
      "confirmed":true,"serviceOnly":true,"token":"a".repeat(64)}})
}
fn empty() -> Fixture {
    let item = oracle::example();
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    Fixture::setup(item, "")
}

#[tokio::test]
async fn r1136_oracle_bearer_binding_does_not_save_a_database_password_or_start_a_read() {
    let f = empty();
    let r = f.review().unwrap();
    assert_eq!(r["status"], "readerTokenRequired");
    let request = binding(&r);
    let reply = f.command(request.clone()).unwrap();
    assert_eq!(reply["status"], "readerBound");
    assert_eq!(reply["oracleOwner"], r["oracleOwner"]);
    assert!(!reply.to_string().contains(&"a".repeat(64)));
    assert!(f.command(request).is_err());
    assert_eq!(f.history(), json!([]));
    let digest = target().digest();
    let id = format!("agent.oracle.metadata.{digest}");
    assert!(f.vault.has_oracle_reader(&digest).unwrap());
    assert!(!f.vault.has_hbase_reader(&digest).unwrap());
    assert!(f.vault.resolve(&format!("vault:{id}")).is_err());
    assert!(
        f.vault
            .resolve_for_kind(&format!("vault:{id}"), "db-password")
            .is_err()
    );
    assert!(f.vault.get_fixed(&id).is_err());
    assert!(
        f.vault
            .put_fixed(&id, "db-password", "blocked", "bad")
            .is_err()
    );
    assert!(f.vault.update(&id, "bad").is_err());
    let new = f.review().unwrap();
    assert_ne!(new["review"], r["review"]);
    assert_ne!(new["status"], "readerTokenRequired");
    assert!(f.command(binding(&new)).is_err());
    f.vault.delete(&id).unwrap();
    assert_eq!(f.review().unwrap()["status"], "readerTokenRequired");
}

#[tokio::test]
async fn r1136_oracle_bind_refuses_stale_subscriptions_changes_and_mismatched_tokens() {
    for cause in [
        "principal",
        "owner",
        "token",
        "service",
        "pin",
        "revoked",
        "session",
        "vault",
        "confirmed",
        "serviceOnly",
        "unknown",
        "read",
    ] {
        let f = empty();
        let r = f.review().unwrap();
        let mut command = binding(&r);
        let d = &mut command["decision"];
        match cause {
            "principal" => d["targetRef"] = json!("a".repeat(64)),
            "owner" => d["oracleOwner"] = json!(f.owner.subscribe("main").unwrap().subscription_id),
            "token" => d["token"] = json!("b".repeat(64)),
            "service" => d["serviceId"] = json!(Uuid::new_v4().to_string()),
            "pin" => d["tokenSha256"] = json!("b".repeat(64)),
            "revoked" => assert!(f.owner.unsubscribe(r["oracleOwner"].as_str().unwrap())),
            "session" => {
                f.db.execute_batch("UPDATE sessions SET port=1521;UPDATE sessions SET port=2484")
                    .unwrap()
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "confirmed" | "serviceOnly" => d[cause] = json!(false),
            "read" => {
                command = json!({"type":"start","review":r["review"],"confirmed":true,"acknowledgeOracle":consent(&r)})
            }
            _ => d["login"] = json!("invalid"),
        }
        if cause == "unknown" {
            assert!(serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,"dispatchId":f.dispatch(),"command":command})).is_err());
        } else {
            assert!(f.command(command).is_err(), "{cause}");
        }
        assert!(
            !f.vault
                .has_oracle_reader(&target().digest())
                .unwrap_or(false)
        );
    }
}
