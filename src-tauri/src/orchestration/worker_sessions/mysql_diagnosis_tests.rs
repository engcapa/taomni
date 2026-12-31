//! Local receipt and mailbox checks use a disposable profile and no network.
//! The hosted TLS case calls the same delivery assertions with an actual refusal.
use super::*;

fn columns() -> Fixture {
    let target = mysql::entry();
    catalog::CATALOG.set(Some(json!([target]).to_string()));
    Fixture::setup(target, "synthetic-db-value")
}

fn selection(f: &Fixture) -> Value {
    let mut query = request(f);
    query["fields"] = json!(["mysqlReadIssue"]);
    query
}

pub(in super::super) fn consume_rejection(f: &Fixture, operation: &str) {
    let query = selection(f);
    let p = preview(f, &query);
    assert_eq!(p["sourceRead"]["operationId"], operation);
    assert_eq!(p["sourceRead"]["dispatchId"], f.dispatch());
    assert_eq!(
        p["selectedItems"],
        json!([{"itemId":"mysqlReadIssue","kind":"read_receipt",
            "content":"mysqlPermissions","priority":1,"label":"internal"}])
    );
    let response = decide(f, &p, "native");
    assert!(response.ok, "{response:?}");
    let receipt = response.result.unwrap();
    assert_eq!(receipt["deliveryState"], "pending");
    assert!(!decide(f, &p, "native").ok);
    assert_eq!(deliveries(f), 1);
    let payload: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT payload_ref FROM messages WHERE message_type='handoff.summary'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let body: Value = serde_json::from_str(&payload).unwrap();
    redacted(&body);
    assert_eq!(body["purpose"], "diagnose");
    assert_eq!(body["items"], p["selectedItems"]);
    assert_eq!(body["untrustedData"], true);
    for marker in [
        operation,
        f.dispatch(),
        "operationId",
        "sourceRead",
        "startedAtMs",
        "finishedAtMs",
        "geometry",
        "shapes",
        "shape_reader",
        "shape_id",
        "127.0.0.1",
        "rootSha256",
        "serverUuid",
    ] {
        assert!(!payload.contains(marker), "{marker}");
    }
    consume(f, &p, &receipt);
}

#[tokio::test(flavor = "current_thread")]
async fn r1651_mysql_column_permissions_reach_only_the_approved_recipient_once() {
    let f = columns();
    let op = f.operation();
    op.finish("permissions");
    consume_rejection(&f, &op.id);
}

#[tokio::test(flavor = "current_thread")]
async fn r1651_column_diagnosis_cannot_cross_engines_purposes_or_index_actions() {
    let f = columns();
    let query = selection(&f);
    f.operation().finish("route");
    for fields in [
        json!(["readIssue"]),
        json!(["readIssue", "mysqlReadIssue"]),
        json!(["mysqlReadIssue", "mysqlReadIssue"]),
        json!(["mysqlReadIssue", "taskState"]),
    ] {
        let mut bad = query.clone();
        bad["fields"] = fields;
        assert!(!cmd(&f, "handoff.prepare", bad).ok);
    }
    let mut bad = query.clone();
    bad["purpose"] = json!("review");
    assert!(!cmd(&f, "handoff.prepare", bad).ok);
    let mut mixed = query;
    mixed["fields"] = json!(["operation", "taskState", "mysqlReadIssue"]);
    let p = preview(&f, &mixed);
    assert_eq!(p["selectedItems"][2]["content"], "mysqlRoute");
    assert!(decide(&f, &p, "revoke").ok);
    assert_eq!(deliveries(&f), 0);
    drop(f);

    let pg = Fixture::new();
    let invalid = selection(&pg);
    pg.operation().finish("route");
    assert!(!cmd(&pg, "handoff.prepare", invalid).ok);
    assert_eq!(deliveries(&pg), 0);
    drop(pg);

    let mut target = mysql::entry();
    target["mysqlIndexes"] =
        json!([{"name":"by_name","keyParts":2},{"name":"PRIMARY","keyParts":1}]);
    catalog::CATALOG.set(Some(json!([target]).to_string()));
    let index = Fixture::setup(target, "synthetic-db-value");
    let invalid = selection(&index);
    index.operation().finish("permissions");
    assert!(!cmd(&index, "handoff.prepare", invalid).ok);
    assert_eq!(deliveries(&index), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r1652_mysql_handoff_rechecks_newer_operations_cancellation_and_vault_epoch() {
    let f = columns();
    let query = selection(&f);
    for state in ["failed", "cancelled", "revoked", "expired", "route"] {
        let op = f.operation();
        if state == "route" {
            op.cancel();
        }
        op.finish(state);
        assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    }
    let first = f.operation();
    first.finish("route");
    let p = preview(&f, &query);
    let newer = f.operation();
    assert!(!decide(&f, &p, "native").ok);
    newer.finish("route");
    let p = preview(&f, &query);
    assert_eq!(p["sourceRead"]["operationId"], newer.id);
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    assert!(!decide(&f, &p, "native").ok);
    assert!(!cmd(&f, "handoff.prepare", query).ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r1652_mysql_authority_requires_the_same_lease_audit_and_failure_receipt() {
    for sql in [
        "UPDATE audit_log SET policy='worker.session.postgres.v1' WHERE operation_id=?1",
        "UPDATE audit_log SET result='route' WHERE operation_id=?1",
        "DELETE FROM worker_session_failures WHERE operation_id=?1",
        "",
    ] {
        let f = columns();
        let query = selection(&f);
        let op = f.operation();
        op.finish("permissions");
        let p = preview(&f, &query);
        if sql.is_empty() {
            assert!(f.owner.leases.revoke_for_dispatch(f.dispatch()) > 0);
        } else {
            assert_eq!(
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(sql, [&op.id])
                    .unwrap(),
                1
            );
        }
        assert!(!decide(&f, &p, "native").ok);
        assert!(!cmd(&f, "handoff.prepare", query).ok);
        assert_eq!(deliveries(&f), 0);
    }
}
