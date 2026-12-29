use super::super::indexes::Index;
use super::*;

fn selected() -> Value {
    let mut spec = mysql::entry();
    spec["mysqlIndexes"] = json!([{"name":"by_name","keyParts":2},{"name":"PRIMARY","keyParts":1}]);
    spec
}

fn target() -> catalog::Target {
    serde_json::from_value(selected()).unwrap()
}

fn setup() -> Fixture {
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    Fixture::setup(selected(), "synthetic-db-value")
}

fn indexes() -> Projection {
    let t = target();
    Projection::Indexes(vec![
        Index::btree(
            &t,
            0,
            "by_name".into(),
            2,
            vec!["name".into(), "shape_id".into()],
            false,
            false,
        )
        .unwrap(),
        Index::btree(
            &t,
            1,
            "PRIMARY".into(),
            1,
            vec!["shape_id".into()],
            true,
            true,
        )
        .unwrap(),
    ])
}

#[test]
fn r476_mysql_index_catalog_requires_reviewed_widths_and_support_for_expression_metadata() {
    let parse = |value: Value| catalog::parse(&json!([value]).to_string());
    for field in [
        Value::Null,
        json!([]),
        json!(["by_name"]),
        json!([{"name":"PRIMARY"}]),
        json!([{"name":"primary","keyParts":1}]),
        json!([{"name":"hidden(1)","keyParts":1}]),
        json!([{"name":"by_name","keyParts":0}]),
        json!([{"name":"by_name","keyParts":3}]),
        json!([{"name":"by_name","keyParts":17}]),
        json!([{"name":"by_name","keyParts":"1"}]),
        json!([{"name":"by_name","keyParts":1,"sql":"other"}]),
        json!([{"name":"key","keyParts":1},{"name":"key","keyParts":2}]),
        json!(
            (0..17)
                .map(|n| json!({"name":format!("key_{n}"),"keyParts":2}))
                .collect::<Vec<_>>()
        ),
    ] {
        let mut row = selected();
        row["mysqlIndexes"] = field;
        assert!(parse(row).is_err());
    }
    let mut row = selected();
    for version in [
        "8.0.13",
        "8.4.2",
        "8.0.41-0ubuntu0.24.04.1",
        "8.4.0-commercial",
    ] {
        row["mysql"]["serverVersion"] = json!(version);
        assert!(parse(row.clone()).is_ok(), "{version}");
    }
    for version in [
        "8.0.12",
        "8.0.10-commercial",
        "8.4.3-MariaDB",
        "8.1.0",
        "8.4.1beta",
    ] {
        row["mysql"]["serverVersion"] = json!(version);
        assert!(parse(row.clone()).is_err(), "{version}");
    }
    let mut pg = entry();
    pg["mysqlIndexes"] = selected()["mysqlIndexes"].clone();
    assert!(parse(pg).is_err());
    let mut mixed = selected();
    mixed["indexes"] = json!(["by_name"]);
    assert!(parse(mixed).is_err());
}

#[test]
fn r476_mysql_index_and_column_actions_and_key_part_attestations_are_not_interchangeable() {
    let t = target();
    assert_eq!(t.preview()["mysqlIndexes"], selected()["mysqlIndexes"]);
    assert_eq!(t.scope().action(), MYSQL_INDEXES);
    assert_ne!(t.scope().policy(), Scope::MysqlColumns.policy());
    assert_ne!(t.scope().policy(), Scope::PostgresIndexes.policy());
    assert_eq!(t.scope().destination(), Scope::MysqlColumns.destination());
    assert!(projection().response(&t, "id").is_err());
    let legacy: catalog::Target = serde_json::from_value(mysql::entry()).unwrap();
    assert!(legacy.preview().get("mysqlIndexes").is_none());
    assert_eq!(serde_json::to_value(&legacy).unwrap(), mysql::entry());
    assert!(indexes().response(&legacy, "id").is_err());
    let mut changed = t.clone();
    changed.mysql_indexes[0].key_parts = 1;
    assert_ne!(changed.digest(), t.digest());
    assert!(indexes().response(&changed, "id").is_err());
    let mut altered = t.clone();
    altered.mysql_indexes.reverse();
    assert!(indexes().response(&altered, "id").is_err());
    assert!(Index::btree(&t, 1, "PRIMARY".into(), 1, vec!["name".into()], true, false).is_err());
    assert!(Index::btree(&t, 1, "PRIMARY".into(), 1, vec!["name".into()], false, true).is_err());
    assert!(Index::btree(&t, 0, "by_name".into(), 1, vec!["name".into()], true, false).is_err());
}

#[tokio::test]
async fn r476_mysql_lists_only_the_approved_action_and_delivers_complete_index_metadata_once() {
    let mut legacy = mysql::entry();
    legacy["id"] = json!("ordinary");
    catalog::CATALOG.set(Some(json!([legacy, selected()]).to_string()));
    let f = Fixture::setup(selected(), "synthetic-db-value");
    let listed = f.command(json!({"type":"list"})).unwrap();
    assert_eq!(listed["targets"], json!([target().preview()]));
    redacted(&listed);
    assert!(!configured(PG_INDEXES));
    assert!(single_plan("Codex", &[MYSQL_INDEXES.into()]).unwrap());
    assert!(single_plan("Codex", &[MYSQL_INDEXES.into(), MYSQL.into()]).is_err());
    let op = f.operation();
    assert!(op.publish(projection()).is_err());
    op.publish(indexes()).unwrap();
    for action in [MYSQL, PG_INDEXES, ACTION] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    assert!(
        !f.invoke(json!({"action":MYSQL_INDEXES,"operationId":op.id,"keyParts":2}))
            .ok
    );
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["action"], MYSQL_INDEXES);
    assert!(!status.to_string().contains("by_name"));
    let read = json!({"action":MYSQL_INDEXES,"operationId":op.id});
    let response = f.invoke(read.clone()).result.unwrap();
    redacted(&response);
    assert_eq!(response, indexes().response(&target(), &op.id).unwrap());
    assert!(!f.invoke(read).ok);
    assert!(op.data.lock().unwrap().is_none());
    let log = f.history();
    redacted(&log);
    assert_eq!(log[0]["state"], "consumed");
    for field in [
        "by_name",
        "PRIMARY",
        "shape_id",
        "serverUuid",
        "shape_reader",
        "mysqlIndexes",
    ] {
        assert!(!log.to_string().contains(field));
    }
}

#[tokio::test]
async fn r476_mysql_rechecks_key_parts_server_identity_and_secrets_before_index_release() {
    let f = setup();
    let op = f.operation();
    let mut changed = selected();
    changed["mysqlIndexes"][0]["keyParts"] = json!(1);
    catalog::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(op.publish(indexes()).is_err());
    op.finish("revoked");
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    let op = f.operation();
    op.publish(indexes()).unwrap();
    let mut changed = selected();
    changed["mysql"]["serverUuid"] = json!(Uuid::new_v4().to_string());
    catalog::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(op.ensure_current().is_err());
    assert!(
        !f.invoke(json!({"action":MYSQL_INDEXES,"operationId":op.id}))
            .ok
    );
    op.finish("revoked");
    catalog::CATALOG.set(Some(json!([selected()]).to_string()));
    let next = f.operation();
    f.vault.update(CREDENTIAL, "renewed").unwrap();
    assert!(next.publish(indexes()).is_err());
    next.finish("revoked");
}

#[tokio::test]
async fn r476_mysql_pending_index_cancellation_and_vault_lock_discard_late_projections() {
    let f = setup();
    let pending = f.operation();
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":pending.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(pending.publish(indexes()).is_err());
    pending.finish("unconfirmed");
    assert_eq!(f.history()[0]["state"], "unconfirmed");
    let ready = f.operation();
    ready.publish(indexes()).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(ready.stop.is_cancelled());
    assert!(ready.data.lock().unwrap().is_none());
    assert!(
        !f.invoke(json!({"action":MYSQL_INDEXES,"operationId":ready.id}))
            .ok
    );
}

#[tokio::test]
async fn r476_mysql_backup_and_restart_reconcile_index_operations_with_audit_receipts() {
    let f = setup();
    let active = f.operation();
    let copy = f.temp.path().join("snapshot.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let archived = Connection::open(&copy).unwrap();
    let store = f.owner.store_guard().unwrap();
    recover(&store.conn, now_ms()).unwrap();
    for db in [&archived, &store.conn] {
        let state:(String,String,String)=db.query_row(
            "SELECT state,policy,result FROM worker_session_receipts INNER JOIN audit_log USING(operation_id) WHERE operation_id=?1",
            [&active.id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!(
            state,
            (
                "interrupted".into(),
                "worker.session.mysql.indexes.v1".into(),
                "interrupted".into()
            )
        );
    }
    drop(store);
    assert!(active.publish(indexes()).is_err());
}
