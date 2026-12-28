use super::*;

#[tokio::test]
async fn r133_mysql_cannot_inherit_a_postgres_ticket_or_list_its_target() {
    let mysql = mysql::entry();
    let mut pg = entry();
    pg["sessionId"] = json!(Uuid::new_v4().to_string());
    pg["credentialId"] = json!(Uuid::new_v4().to_string());
    catalog::CATALOG.set(Some(json!([pg, mysql]).to_string()));
    let f = Fixture::setup(mysql.clone(), "synthetic-db-value");
    let list = f.command(json!({"type":"list"})).unwrap();
    redacted(&list);
    assert_eq!(list["targets"].as_array().unwrap().len(), 1);
    assert_eq!(list["targets"][0]["engine"], "mysql");
    let approved = f.review().unwrap();
    assert_eq!(approved["target"], list["targets"][0]);
    let op = f.operation();
    let info = f.invoke(json!({"action":"session.list"})).result.unwrap();
    assert_eq!(info["items"][0]["action"], MYSQL);
    assert!(!info.to_string().contains("shape_reader"));
    op.publish(projection()).unwrap();
    assert!(!f.invoke(json!({"action":ACTION,"operationId":op.id})).ok);
    assert_eq!(f.history()[0]["state"], "ready");
    let consumed = f
        .invoke(json!({"action":MYSQL,"operationId":op.id}))
        .result
        .unwrap();
    redacted(&consumed);
    assert_eq!(consumed["action"], MYSQL);
    assert_eq!(consumed["schema"], "geometry");
    assert!(consumed.get("mysql").is_none());
    assert_eq!(f.history()[0]["state"], "consumed");
    let saved=f.owner.store_guard().unwrap().conn.query_row(
        "SELECT result FROM audit_log WHERE policy='worker.session.mysql.v1' AND operation_id=?1",
        [&op.id],|r|r.get::<_,String>(0)).unwrap();
    assert_eq!(saved, "consumed");
    let op = f.operation();
    let mut changed = mysql;
    changed["mysql"]["serverUuid"] = json!(Uuid::new_v4().to_string());
    catalog::CATALOG.set(Some(json!([pg, changed]).to_string()));
    assert!(op.ensure_current().is_err());
    assert!(op.publish(projection()).is_err());
    op.finish("revoked");
    f.db.execute("UPDATE sessions SET session_type='PostgreSQL'", [])
        .unwrap();
    assert!(f.review().is_err());
}

#[test]
fn r133_no_database_engine_fallback_or_cross_protocol_credential_reuse() {
    let pg = entry();
    let my = mysql::entry();
    assert!(catalog::parse(&json!([pg, my]).to_string()).is_err());
    catalog::CATALOG.set(Some(json!([my]).to_string()));
    assert!(single_plan("Codex", &[ACTION.into()]).is_err());
    assert!(single_plan("Codex", &[MYSQL.into(), ACTION.into()]).is_err());
    assert!(single_plan("Codex", &[MYSQL.into()]).unwrap());
    assert!(single_plan("Taomni Built-in", &[MYSQL.into()]).is_err());
    assert!(single_plan("pty:goose", &[MYSQL.into()]).is_err());
    catalog::CATALOG.set(None);
}
