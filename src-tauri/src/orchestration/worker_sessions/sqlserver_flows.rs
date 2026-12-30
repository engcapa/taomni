//! Purely disposable authority/lease contracts. A test projection cannot
//! qualify the separately guarded vendor service in sqlserver_hosted.rs.
use super::*;

fn target() -> catalog::Target {
    serde_json::from_value(sqlserver::example()).unwrap()
}
fn setup() -> Fixture {
    let item = sqlserver::example();
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    Fixture::setup(item, "synthetic-db-value")
}
pub(super) fn consent(review: &Value) -> Value {
    let row = &review["target"];
    json!({"confirmed":true,"metadataOnly":true,"useTlsWithVault":true,"dedicatedRoot":true,"readOnlyDatabase":true,"viewDefinitionOnly":true,"sqlserverOwner":review["sqlserverOwner"],
        "targetRef":row["targetRef"],"database":row["database"],"schema":row["schema"],
        "table":row["table"],"columns":row["columns"],"sqlserver":row["sqlserver"]})
}
fn fields() -> Vec<sqlserver::Field> {
    vec![
        sqlserver::Field {
            name: "shape_id".into(),
            position: 1,
            sql_type: "int".into(),
            max_bytes: 4,
            nullable: false,
        },
        sqlserver::Field {
            name: "name".into(),
            position: 2,
            sql_type: "nvarchar".into(),
            max_bytes: 96,
            nullable: true,
        },
    ]
}
fn sample(op: &Operation) -> Projection {
    Projection::SqlserverColumns(
        sqlserver::Observation::sample(&op.approval.token, &target(), fields()).unwrap(),
    )
}
fn claim(op: &Operation) -> Value {
    json!({"action":SQLSERVER,"operationId":op.id})
}
pub(super) fn expected(id: &str) -> Value {
    json!({"operationId":id,"action":SQLSERVER,"database":"sandbox","schema":"geometry","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":false},
            {"name":"name","category":"text","nullable":true}]})
}

#[test]
fn r1126_sqlserver_requires_private_dns_exact_release_and_a_complete_logical_identity() {
    let item = sqlserver::example();
    let t = target();
    assert_eq!(t.engine.session_type(), "SQLServer");
    assert_eq!(t.scope().action(), SQLSERVER);
    assert_ne!(t.scope().policy(), Scope::PostgresColumns.policy());
    assert_eq!(t.preview()["sqlserver"], item["sqlserver"]);
    redacted(&t.preview());
    let valid = |v: &Value| catalog::parse(&json!([v]).to_string()).is_ok();
    assert!(valid(&item));
    for (key, v) in [
        ("engine", json!("postgresql")),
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
        ("sqlserver", Value::Null),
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
        ("serverName", Value::Null),
        ("serverName", json!("a-b-")),
        ("serverName", json!("unexpected node")),
        ("serverName", json!("a".repeat(64))),
        ("serverName", json!("not--allowed")),
        ("databaseId", json!(1)),
        ("databaseId", json!(32768)),
        ("objectId", json!(-1)),
        ("brokerGuid", json!("00000000-0000-0000-0000-000000000000")),
        ("brokerGuid", json!("DA7F5056-11D9-41D3-BC96-65D9D56879D0")),
        ("createdAt", json!("2025-02-29 00:00:00.000")),
        ("modifiedAt", json!("2023-01-01 00:00:00.000")),
        ("release", json!("16.0.01000.1")),
        ("release", json!("16.0.999.0")),
        ("release", json!("17.0.4250.2")),
        ("brokerGuid", json!("hive")),
        ("release", json!(484)),
        ("brokerGuid", json!("iceberg")),
        ("createdAt", json!("allow-all")),
        ("sessionPort", json!(8443)),
        ("rootSha256", json!("a".repeat(63))),
        ("rootSha256", json!("A".repeat(64))),
        ("loginSidSha256", json!("b".repeat(64))),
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
        changed["sqlserver"][key] = v;
        assert!(!valid(&changed), "{key}");
    }
    for count in [1, 32, 33] {
        let mut v = item.clone();
        v["sqlserver"]["columns"] = json!(vec![
            json!({"dataType":"varchar","maxBytes":12,"nullable":true});
            count
        ]);
        v["columns"] = json!((1..=count).map(|i| format!("name_{i}")).collect::<Vec<_>>());
        assert_eq!(valid(&v), count <= 32);
    }
}

#[test]
fn r1126_sqlserver_disallows_postgres_profile_aliases_and_composite_actions() {
    let item = sqlserver::example();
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
    assert!(single_plan("Codex", &[SQLSERVER.into()]).unwrap());
    assert!(single_plan("Taomni Built-in", &[SQLSERVER.into()]).is_err());
    for extra in [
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
        SQLSERVER,
    ] {
        assert!(single_plan("Codex", &[SQLSERVER.into(), extra.into()]).is_err());
    }
    assert!(single_plan("Codex", &[ACTION.into()]).is_err());
    catalog::CATALOG.set(None);
}

#[test]
fn r1126_sqlserver_requires_complete_physical_order_and_rejects_duplicate_unknown_or_replaced_attributes()
 {
    let valid = sqlserver::Observation::sample("ticket", &target(), fields()).unwrap();
    assert_eq!(valid.response(&target(), "op").unwrap(), expected("op"));
    assert!(sqlserver::Observation::sample("", &target(), fields()).is_err());
    for change in 0..8 {
        let mut list = fields();
        match change {
            0 => list[0].position = 2,
            1 => list[0].position = 3,
            2 => list[0].name = "name".into(),
            3 => list[0].sql_type = "bigint".into(),
            5 => list[0].nullable = true,
            6 => list[1].max_bytes = 48,
            4 => {
                list.pop();
            }
            _ => list.push(fields().remove(0)),
        }
        assert!(sqlserver::Observation::sample("ticket", &target(), list).is_err());
    }
    let mut changed = target();
    changed.columns.reverse();
    assert!(valid.response(&changed, "op").is_err());
}

#[tokio::test]
async fn r1126_sqlserver_binds_one_main_subscriber_and_each_visible_identity_to_an_unspent_ticket()
{
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["sqlserverMetadata"], true);
    assert_ne!(main.settings["mariadbMetadata"], true);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["sqlserverMetadata"],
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
        "brokerGuid",
        "createdAt",
        "dedicatedRoot",
        "serverName",
        "readOnlyDatabase",
        "viewDefinitionOnly",
        "rootSha256",
        "loginSidSha256",
        "shapes",
        "nullable",
        "objectId",
        "databaseId",
        "modifiedAt",
        "maxBytes",
        "revoked",
    ] {
        let r = f.review().unwrap();
        let mut ack = consent(&r);
        match cause {
            "omitted" => {}
            "confirm" => ack["confirmed"] = json!(false),
            "metadata" => ack["metadataOnly"] = json!(false),
            "vaultLogin" => ack["useTlsWithVault"] = json!(false),
            "owner" => ack["sqlserverOwner"] = json!(main.subscription_id),
            "target" => ack["targetRef"] = json!("e".repeat(64)),
            "database" | "schema" | "table" => ack[cause] = json!("renamed"),
            "columns" => ack["columns"].as_array_mut().unwrap().reverse(),
            "serverName" | "release" | "brokerGuid" | "createdAt" => {
                ack["sqlserver"][cause] = json!("changed")
            }
            "dedicatedRoot" | "readOnlyDatabase" | "viewDefinitionOnly" => {
                ack[cause] = json!(false)
            }
            "rootSha256" | "loginSidSha256" => ack["sqlserver"][cause] = json!("f".repeat(64)),
            "shapes" => ack["sqlserver"]["columns"][0]["dataType"] = json!("bigint"),
            "objectId" => ack["sqlserver"]["objectId"] = json!(1234),
            "databaseId" => ack["sqlserver"]["databaseId"] = json!(6),
            "modifiedAt" => ack["sqlserver"]["modifiedAt"] = json!("2026-01-02 04:00:00.000"),
            "maxBytes" => ack["sqlserver"]["columns"][1]["maxBytes"] = json!(48),
            "nullable" => ack["sqlserver"]["columns"][0]["nullable"] = json!(true),
            _ => assert!(f.owner.unsubscribe(r["sqlserverOwner"].as_str().unwrap())),
        }
        let mut start = json!({"type":"start","confirmed":true,"review":r["review"]});
        if cause != "omitted" {
            start["acknowledgeSqlserver"] = ack;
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
            "confirmed":true,"acknowledgeSqlserver":extra}}))
            .is_err()
        );
    }
    f.command(json!({"type":"dismiss","review":r["review"]}))
        .unwrap();
    assert!(f.command(json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgeSqlserver":consent(&r)})).is_err());
}

#[tokio::test]
async fn r1126_sqlserver_publishes_only_the_original_catalog_and_collects_once_without_tls_or_role_data()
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
        let unrelated = sqlserver::Observation::sample(token, &t, fields()).unwrap();
        assert!(op.publish(Projection::SqlserverColumns(unrelated)).is_err());
    }
    op.publish(sample(&op)).unwrap();
    for action in [
        PRESTO, TRINO, STARROCKS, CLICKHOUSE, MARIADB, PANWEI, ACTION, PG_STATS, MYSQL,
    ] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    assert!(
        !f.invoke(json!({"action":SQLSERVER,"operationId":op.id,"sql":"forbidden"}))
            .ok
    );
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["action"], SQLSERVER);
    assert!(status.get("columns").is_none());
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_eq!(result, expected(&op.id));
    redacted(&result);
    assert!(!f.invoke(claim(&op)).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    let history = f.history().to_string();
    assert!(!history.contains("shape_id"));
    for marker in [
        "sq_reader",
        "QA-SQL",
        "serverName",
        "sql.invalid",
        "createdAt",
        "loginSidSha256",
        "rootSha256",
        "brokerGuid",
        "witness",
        "dataType",
    ] {
        assert!(!history.contains(marker) && !result.to_string().contains(marker));
    }
}

#[tokio::test]
async fn r1126_sqlserver_cancel_before_publication_and_withdraw_after_read_both_prevent_pickup() {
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
async fn r1126_sqlserver_registration_receipt_session_and_vault_rechecked_before_delivery() {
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
            "session"=>f.db.execute_batch("UPDATE sessions SET session_type='PostgreSQL';UPDATE sessions SET session_type='SQLServer'").unwrap(),
            "secret"=>{f.vault.update(CREDENTIAL,"changed").unwrap();}
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();}
            "audit"=>{f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.session.postgres.v1' WHERE operation_id=?1",[&op.id]).unwrap();}
            "receipt" => f.damage_ready_target(&op),
            _=>{
                let mut changed=sqlserver::example();
                match reason{
                    "node"=>changed["sqlserver"]["serverName"]=json!("changed"),
                    "certificate"=>changed["sqlserver"]["loginSidSha256"]=json!("e".repeat(64)),
                    "release"=>changed["sqlserver"]["release"]=json!("16.0.5241.1"),
                    "number"=>changed["sqlserver"]["columns"][1]["maxBytes"]=json!(128),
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
async fn r1126_sqlserver_recovery_retires_both_approval_states_and_keeps_no_result_in_backups() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("sqlserver-receipts.db");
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
                assert_eq!(policy, "worker.session.sqlserver.columns.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}

#[tokio::test]
async fn r1126_sqlserver_rejects_other_saved_protocols_redirects_and_an_http_port_in_the_session() {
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
        ("dbInstance", json!("MSSQLSERVER")),
        ("dbDriver", json!("custom")),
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
    f.db.execute("UPDATE sessions SET port=1433 WHERE id=?1", [SESSION])
        .unwrap();
    assert!(ok());
}

#[test]
fn r1126_sqlserver_forbids_shared_server_root_origins_and_principals_without_blocking_distinct_services()
 {
    let first = sqlserver::example();
    let mut second = first.clone();
    second["id"] = json!("another");
    second["sessionId"] = json!(Uuid::new_v4().to_string());
    second["credentialId"] = json!(Uuid::new_v4().to_string());
    second["principal"] = json!("sq_different");
    second["host"] = json!("alias.invalid");
    let valid = |v: &Value| catalog::parse(&json!([first, v]).to_string()).is_ok();
    assert!(!valid(&second));
    second["sqlserver"]["loginSidSha256"] = json!("e".repeat(64));
    assert!(!valid(&second));
    second["sqlserver"]["serverName"] = json!("different-node");
    assert!(!valid(&second));
    second["sqlserver"]["brokerGuid"] = json!(Uuid::new_v4().to_string());
    assert!(!valid(&second));
    second["sqlserver"]["rootSha256"] = json!("d".repeat(64));
    assert!(valid(&second));
    second["host"] = first["host"].clone();
    assert!(!valid(&second));
    let mut other = entry();
    for key in ["host", "sessionId", "credentialId"] {
        other[key] = second[key].clone();
    }
    assert!(valid(&other));
    other["port"] = json!(1433);
    assert!(!valid(&other));
}

#[test]
fn r1126_sqlserver_restricts_every_physical_type_width_and_nullability() {
    for (name, n, min, max) in [
        ("tinyint", 1, 1, 1),
        ("smallint", 2, 2, 2),
        ("int", 4, 4, 4),
        ("bigint", 8, 8, 8),
        ("varchar", 512, 1, 8000),
        ("nvarchar", 768, 2, 8000),
        ("date", 3, 3, 3),
        ("bit", 1, 1, 1),
    ] {
        for size in [n, min, max, 0, min - 1, max + 1, -1, 65536] {
            let mut v = sqlserver::example();
            v["sqlserver"]["columns"][1] = json!({"dataType":name,"maxBytes":size,"nullable":true});
            assert_eq!(
                catalog::parse(&json!([v]).to_string()).is_ok(),
                (min..=max).contains(&size),
                "{name} {size}"
            );
        }
    }
    for (name, size) in [
        ("nvarchar", 7),
        ("varchar", -1),
        ("text", 16),
        ("timestamp", 8),
        ("image", 8),
        ("sql_variant", 4),
        ("decimal", 12),
    ] {
        let mut v = sqlserver::example();
        v["sqlserver"]["columns"][1] = json!({"dataType":name,"maxBytes":size,"nullable":true});
        assert!(catalog::parse(&json!([v]).to_string()).is_err());
    }
}

#[tokio::test]
async fn r1126_sqlserver_owner_and_cancellation_cannot_use_other_database_authority() {
    let f = setup();
    let r = f.review().unwrap();
    let ack = consent(&r);
    // A payload from our own dialect must fail during parsing. Also
    // exercise authorization with a well-formed foreign consent.
    assert!(
        serde_json::from_value::<Request>(json!({
            "generation":"g","taskId":f.task,"dispatchId":f.dispatch(),
            "command":{"type":"start","confirmed":true,"review":r["review"],"acknowledgePresto":ack}
        }))
        .is_err()
    );
    let mut other = r.clone();
    other["prestoOwner"] = r["sqlserverOwner"].clone();
    other["target"]["presto"] = presto::example()["presto"].clone();
    let foreign = super::presto_flows::consent(&other);
    assert!(f.command(json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgePresto":foreign})).is_err());
    assert_eq!(f.history(), json!([]));
    let op = f.operation();
    let mut fake = sqlserver::example();
    fake["sqlserver"]["brokerGuid"] = json!(Uuid::new_v4().to_string());
    let other: catalog::Target = serde_json::from_value(fake).unwrap();
    let swapped = sqlserver::Observation::sample(&op.approval.token, &other, fields()).unwrap();
    assert!(op.publish(Projection::SqlserverColumns(swapped)).is_err());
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
