//! Disposable in-process authority and receipt contracts. Real MariaDB
//! qualification is an isolated hosted fixture in maria_hosted.rs.
use super::*;

fn target() -> catalog::Target {
    serde_json::from_value(mariadb::example()).unwrap()
}
fn setup() -> Fixture {
    let item = mariadb::example();
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    Fixture::setup(item, "synthetic-db-value")
}
pub(super) fn consent(review: &Value) -> Value {
    let row = &review["target"];
    json!({"confirmed":true,"columnsOnly":true,"mariadbOwner":review["mariadbOwner"],
        "targetRef":row["targetRef"],"database":row["database"],"table":row["table"],
        "columns":row["columns"],"mariadb":row["mariadb"]})
}
fn sample(op: &Operation) -> Projection {
    let rows = vec![
        ("shape_id".into(), "integer", false),
        ("name".into(), "text", true),
    ];
    Projection::MariaColumns(
        mariadb::Observation::checked(&op.approval.token, &target(), rows).unwrap(),
    )
}
fn claim(op: &Operation) -> Value {
    json!({"action":MARIADB,"operationId":op.id})
}
pub(super) fn expected(id: &str) -> Value {
    json!({"operationId":id,"action":MARIADB,"schema":"geometry","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":false},
                   {"name":"name","category":"text","nullable":true}]})
}

#[test]
fn r1066_maria_only_accepts_a_separate_registered_engine_version_and_table_identity() {
    let entry = mariadb::example();
    let row = target();
    assert_eq!(row.engine.session_type(), "MySQL");
    assert_eq!(row.scope().action(), MARIADB);
    assert_ne!(row.scope().policy(), Scope::MysqlColumns.policy());
    assert_eq!(row.preview()["mariadb"], entry["mariadb"]);
    assert!(row.preview().get("mysql").is_none());
    let valid = |value: &Value| catalog::parse(&json!([value]).to_string()).is_ok();
    assert!(valid(&entry));
    for (key, v) in [
        ("engine", json!("mysql")),
        ("engine", json!("postgresql")),
        ("mariadb", Value::Null),
        ("mysql", mysql::entry()["mysql"].clone()),
        ("serverMajor", json!(8)),
        ("database", json!("other")),
        ("principal", json!("root")),
        ("classification", json!("public")),
        ("environment", json!("production")),
        ("columns", json!(["id", "id"])),
        ("columns", json!([])),
        (
            "columns",
            json!((1..=33).map(|i| format!("col_{i}")).collect::<Vec<_>>()),
        ),
        ("indexes", json!(["i"])),
        ("mysqlIndexes", json!([{"name":"i","keyParts":1}])),
    ] {
        let mut bad = entry.clone();
        bad[key] = v;
        assert!(!valid(&bad), "{key}");
    }
    for (key, v) in [
        ("serverVersion", json!("8.0.14-MariaDB")),
        ("serverVersion", json!("10.11.1-MariaDB")),
        ("serverVersion", json!("10.11.10-MySQL")),
        ("serverVersion", json!("10.11.11-MariaDB-malformed!")),
        ("serverVersion", json!("11.4.9-MariaDB")),
        ("serverVersion", json!("10.11.11-MariaDBMariaDB")),
        ("serverId", json!(1)),
        ("accountHost", json!("%")),
        ("accountHost", json!("host")),
        ("rootSha256", json!("0".repeat(64))),
        ("serverUidSha256", json!("FF".repeat(32))),
        ("tableTagSha256", json!("b".repeat(64))),
        ("createdUnix", json!(0)),
        ("serverUuid", json!("wrong")),
    ] {
        let mut bad = entry.clone();
        bad["mariadb"][key] = v;
        assert!(!valid(&bad), "{key}");
    }
    for key in ["mysql", "information_schema", "sys", "performance_schema"] {
        let mut bad = entry.clone();
        bad["database"] = json!(key);
        bad["schema"] = json!(key);
        assert!(!valid(&bad));
    }
}

#[test]
fn r1066_maria_cannot_reuse_a_mysql_profile_role_alias_or_old_plan() {
    let item = mariadb::example();
    let mut other = mysql::entry();
    let pair = |other: &Value| catalog::parse(&json!([item, other]).to_string());
    assert!(pair(&other).is_err());
    other["sessionId"] = json!(Uuid::new_v4().to_string());
    other["credentialId"] = json!(Uuid::new_v4().to_string());
    assert!(pair(&other).is_err());
    other["principal"] = json!("different_reader");
    assert!(pair(&other).is_ok());
    let mut alias = item.clone();
    for k in ["id", "sessionId", "credentialId"] {
        alias[k] = other[k].clone()
    }
    alias["host"] = json!("db.invalid");
    assert!(pair(&alias).is_err());
    catalog::CATALOG.set(Some(json!([item]).to_string()));
    assert!(single_plan("Codex", &[MARIADB.into()]).unwrap());
    assert!(single_plan("Codex", &[MYSQL.into()]).is_err());
    assert!(single_plan("Taomni Built-in", &[MARIADB.into()]).is_err());
    for extra in [
        MYSQL,
        MYSQL_INDEXES,
        PG_STATS,
        ACTION,
        "worktree:write",
        "model.request",
    ] {
        assert!(single_plan("Codex", &[MARIADB.into(), extra.into()]).is_err())
    }
    catalog::CATALOG.set(None);
}

#[tokio::test]
async fn r1066_maria_requires_the_main_subscriber_and_each_pin_and_column_in_the_original_order() {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["mariadbMetadata"], true);
    assert_eq!(main.settings["mysqlMetadata"], false);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["mariadbMetadata"],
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
    assert_eq!(listing["targets"], json!([target().preview()]));
    redacted(&listing);
    let mut missing =
        json!({"type":"review","route":listing["route"],"targetRef":target().digest()});
    assert!(f.command(missing.clone()).is_err());
    missing["statsOwner"] = json!(main.subscription_id);
    assert!(f.command(missing).is_err());
    for cause in [
        "omitted",
        "confirmed",
        "selected",
        "owner",
        "table",
        "database",
        "digest",
        "server",
        "identity",
        "role",
        "tls",
        "time",
        "tag",
        "columns",
        "changed",
        "revoked",
    ] {
        let review = f.review().unwrap();
        let mut ack = consent(&review);
        match cause {
            "omitted" => {}
            "confirmed" => ack["confirmed"] = json!(false),
            "selected" => ack["columnsOnly"] = json!(false),
            "owner" => ack["mariadbOwner"] = json!("other"),
            "table" => ack["table"] = json!("other"),
            "database" => ack["database"] = json!("other"),
            "digest" => ack["targetRef"] = json!("c".repeat(64)),
            "server" => ack["mariadb"]["serverId"] = json!(1718),
            "identity" => ack["mariadb"]["serverUidSha256"] = json!("e".repeat(64)),
            "role" => ack["mariadb"]["accountHost"] = json!("127.0.0.2"),
            "tls" => ack["mariadb"]["rootSha256"] = json!("f".repeat(64)),
            "time" => ack["mariadb"]["createdUnix"] = json!(1770000001),
            "tag" => ack["mariadb"]["tableTagSha256"] = json!("a".repeat(64)),
            "columns" => ack["columns"].as_array_mut().unwrap().reverse(),
            "changed" => ack["columns"][0] = json!("secret"),
            _ => assert!(
                f.owner
                    .unsubscribe(review["mariadbOwner"].as_str().unwrap())
            ),
        }
        let mut start = json!({"type":"start","review":review["review"],"confirmed":true});
        if cause != "omitted" {
            start["acknowledgeMariadb"] = ack
        }
        assert!(f.command(start).is_err(), "{cause}");
        assert_eq!(f.history(), json!([]));
    }
    let r = f.review().unwrap();
    let mut invalid = consent(&r);
    invalid["sql"] = json!("query");
    for extra in [Value::Null, invalid] {
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,
            "dispatchId":f.dispatch(),"command":{"type":"start","review":r["review"],
            "confirmed":true,"acknowledgeMariadb":extra}}))
            .is_err()
        );
    }
    assert!(
        f.command(json!({"type":"dismiss","review":r["review"]}))
            .is_ok()
    );
    assert!(f.command(json!({"type":"start","confirmed":true,"review":r["review"],"acknowledgeMariadb":consent(&r)})).is_err());
}

#[tokio::test]
async fn r1066_maria_only_the_bound_lease_can_consume_the_exact_result_once() {
    let f = setup();
    let op = f.operation();
    assert!(!f.invoke(claim(&op)).ok);
    assert!(op.publish(projection()).is_err());
    let unrelated = mariadb::Observation::checked(
        "other",
        &target(),
        vec![
            ("shape_id".into(), "integer", false),
            ("name".into(), "text", true),
        ],
    )
    .unwrap();
    assert!(op.publish(Projection::MariaColumns(unrelated)).is_err());
    op.publish(sample(&op)).unwrap();
    for action in [MYSQL, MYSQL_INDEXES, PG_STATS, ACTION] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    assert!(
        !f.invoke(json!({"action":MARIADB,"operationId":op.id,"sql":"select"}))
            .ok
    );
    let item = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(item["action"], MARIADB);
    assert!(item.get("columns").is_none());
    let result = f.invoke(claim(&op)).result.unwrap();
    assert_eq!(result, expected(&op.id));
    redacted(&result);
    assert!(!f.invoke(claim(&op)).ok);
    assert_eq!(f.history()[0]["state"], "consumed");
    let history = f.history().to_string();
    for field in [
        "shape_id",
        "shape_reader",
        "mariadb",
        "serverUid",
        "rootSha256",
        "createdUnix",
    ] {
        assert!(!history.contains(field));
    }
}

#[tokio::test]
async fn r1066_maria_an_unconfirmed_stop_or_withdrawal_cannot_publish_or_replay() {
    let f = setup();
    let first = f.operation();
    let stop = json!({"type":"cancel","operationId":first.id});
    assert_eq!(f.command(stop).unwrap()["status"], "cancelling");
    assert!(first.stop.is_cancelled());
    assert!(first.publish(sample(&first)).is_err());
    first.finish("unconfirmed");
    assert_eq!(f.history()[0]["state"], "unconfirmed");
    let op = f.operation();
    op.publish(sample(&op)).unwrap();
    let cancel = json!({"type":"cancel","operationId":op.id});
    assert_eq!(f.command(cancel.clone()).unwrap()["status"], "revoked");
    assert!(!f.invoke(claim(&op)).ok);
    assert!(f.command(cancel).is_err());
}

#[tokio::test]
async fn r1066_maria_rechecks_the_lease_catalog_vault_audit_and_session_before_pickup() {
    for reason in [
        "lease", "session", "secret", "vault", "tag", "uid", "policy", "receipt",
    ] {
        let f = setup();
        let op = f.operation();
        op.publish(sample(&op)).unwrap();
        match reason {
            "lease"=>{
                let lease=&f.lease;
                f.owner.leases.issue(lease.principal.clone(),lease.role,"g",f.owner.instance_id(),
                    lease.run_id.clone(),lease.dispatch_id.clone(),lease.epoch,"cli",now_ms()).unwrap();
            }
            "session"=>f.db.execute_batch("UPDATE sessions SET session_type='PostgreSQL';UPDATE sessions SET session_type='MySQL'").unwrap(),
            "secret"=>{f.vault.update(CREDENTIAL,"replaced").unwrap();}
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();}
            "tag"|"uid"=>{
                let mut changed=mariadb::example();
                changed["mariadb"][if reason=="uid"{"serverUidSha256"}else{"tableTagSha256"}]=json!("e".repeat(64));
                catalog::CATALOG.set(Some(json!([changed]).to_string()));
            }
            "policy"=>{f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.session.mysql.v1' WHERE operation_id=?1",[&op.id]).unwrap();}
            _ => f.damage_ready_target(&op),
        }
        assert!(op.ensure_current().is_err(), "{reason}");
        assert!(!f.invoke(claim(&op)).ok, "{reason}");
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r1066_maria_recovery_retires_both_approval_states_and_keeps_no_result_in_backups() {
    for ready in [false, true] {
        let f = setup();
        let op = f.operation();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("maria-receipts.db");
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
                assert_eq!(policy, "worker.session.mariadb.columns.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}
