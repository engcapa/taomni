use super::*;

fn fixture() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE automation_triggers(id TEXT PRIMARY KEY, owner TEXT, project_id TEXT, kind TEXT, enabled INTEGER);
         CREATE TABLE webhook_deliveries(delivery_id TEXT PRIMARY KEY, trigger_id TEXT, received_at_ms INTEGER, payload_sha256 TEXT, state TEXT);
         INSERT INTO automation_triggers VALUES ('release','me','repo','webhook',1),
             ('other','else','repo','webhook',1), ('schedule','me','repo','cron',1),
             ('empty','me','repo','webhook',1);"
    ).unwrap();
    db
}

fn query() -> Value {
    json!({"webhookReceipts":{"triggerId":"release","projectId":"repo","enabled":true,"generation":"g"}})
}

fn read(db: &Connection) -> Value {
    review(db, "me", "g", &query(), 100).unwrap()
}

fn delivery(db: &Connection, id: &str, trigger: &str, state: &str) {
    db.execute(
        "INSERT INTO webhook_deliveries VALUES(?1,?2,99,?3,?4)",
        params![id, trigger, "1a".repeat(32), state],
    )
    .unwrap();
}

#[test]
fn r2846_only_the_current_status_of_each_delivery_is_counted() {
    let db = fixture();
    delivery(&db, "external", "other", "blocked_budget");
    for state in [
        "blocked_credentials",
        "blocked_budget",
        "skipped_overlap",
        "fired",
        "expired",
    ] {
        delivery(&db, &format!("sample-{state}"), "release", state);
    }
    let expected = json!({
      "generation":"g","triggerId":"release","projectId":"repo","enabled":true,"checkedAtMs":100,"total":5,
      "counts":{"blockedCredentials":1,"blockedBudget":1,"skippedOverlap":1,"fired":1,"expired":1,"unverified":0}
    });
    assert_eq!(read(&db), expected);
    assert_eq!(read(&db), expected);
    db.execute(
        "UPDATE webhook_deliveries SET state='fired' WHERE delivery_id='sample-blocked_budget'",
        [],
    )
    .unwrap();
    let next = read(&db);
    assert_eq!(next["counts"]["blockedBudget"], 0);
    assert_eq!(next["counts"]["fired"], 2);
    assert_eq!(next["total"], 5);
}

#[test]
fn r2846_migrated_incomplete_or_unknown_receipts_never_imply_a_run() {
    let db = fixture();
    db.execute_batch("INSERT INTO webhook_deliveries VALUES('legacy','release',1,NULL,'fired')")
        .unwrap();
    for id in [
        "invalid.id",
        "unknown",
        "future",
        "bad-digest",
        "short",
        "mixed",
        "nul",
    ] {
        delivery(&db, id, "release", "fired");
    }
    db.execute_batch("UPDATE webhook_deliveries SET state='unknown' WHERE delivery_id='unknown';
        UPDATE webhook_deliveries SET received_at_ms=101 WHERE delivery_id='future';
        UPDATE webhook_deliveries SET payload_sha256=replace(payload_sha256,'a','x') WHERE delivery_id='bad-digest';
        UPDATE webhook_deliveries SET payload_sha256='1a' WHERE delivery_id='short';
        UPDATE webhook_deliveries SET received_at_ms='not a date' WHERE delivery_id='mixed';
        UPDATE webhook_deliveries SET delivery_id=delivery_id||char(0)||'abc' WHERE delivery_id='nul';").unwrap();
    let state = read(&db);
    assert_eq!(state["total"], 8);
    assert_eq!(state["counts"]["unverified"], 8);
    assert_eq!(state["counts"]["fired"], 0);
}

#[test]
fn r2847_empty_is_distinct_from_missing_or_mismatched_authority() {
    let db = fixture();
    assert_eq!(read(&db)["total"], 0);
    assert!(review(&db, "else", "g", &query(), 100).is_none());
    assert!(review(&db, "me", "stale", &query(), 100).is_none());
    for (key, value) in [
        ("triggerId", json!("schedule")),
        ("triggerId", json!("removed")),
        ("triggerId", json!("other")),
        ("projectId", json!("changed")),
        ("enabled", json!(false)),
        ("enabled", json!(1)),
        ("deliveryId", json!("extra")),
        ("generation", Value::Null),
    ] {
        let mut request = query();
        request["webhookReceipts"][key] = value;
        assert!(review(&db, "me", "g", &request, 100).is_none());
    }
    let mut extra = query();
    extra["secret"] = json!("extra");
    assert!(review(&db, "me", "g", &extra, 100).is_none());
}

#[test]
fn r2847_paused_trigger_does_not_reuse_the_enabled_snapshot() {
    let db = fixture();
    delivery(&db, "blocked", "release", "blocked_credentials");
    assert_eq!(read(&db)["counts"]["blockedCredentials"], 1);
    db.execute_batch("UPDATE automation_triggers SET enabled=0 WHERE id='release'")
        .unwrap();
    assert!(review(&db, "me", "g", &query(), 100).is_none());
    let mut request = query();
    request["webhookReceipts"]["enabled"] = json!(false);
    let paused = || review(&db, "me", "g", &request, 100).unwrap();
    assert_eq!(paused()["counts"]["unverified"], 1);
    db.execute_batch("UPDATE webhook_deliveries SET state='expired'")
        .unwrap();
    assert_eq!(paused()["counts"]["expired"], 1);
    assert_eq!(paused()["counts"]["blockedCredentials"], 0);
}
