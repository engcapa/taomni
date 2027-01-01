//! The regular unit tests use synthetic operations. The ignored MariaDB
//! fixture reuses the same mailbox assertions after a real grant rejection.
use super::*;

fn setup() -> Fixture {
    let target = mariadb::example();
    catalog::CATALOG.set(Some(json!([target]).to_string()));
    Fixture::setup(target, "synthetic-db-value")
}

fn selection(f: &Fixture) -> Value {
    let mut params = request(f);
    params["fields"] = json!(["mariadbReadIssue"]);
    params
}

fn bind(query: &mut Value, op: &Operation) {
    query["sourceSubscriptionId"] = json!(subscriber(op));
}

fn decision(p: &Value, mode: &str, sub: &str) -> Value {
    json!({"handoffId":p["handoffId"],"targetThread":p["targetThread"],
        "previewHash":p["previewHash"],"runId":p["selection"]["runId"],"deliveryMode":mode,
        "sourceSubscriptionId":sub})
}

fn subscriber(op: &Operation) -> String {
    op.approval
        .remote()
        .unwrap()
        .selection_grant
        .as_ref()
        .unwrap()
        .subscriber()
        .to_owned()
}

#[tokio::test(flavor = "current_thread")]
async fn r2461_maria_failures_disclose_only_the_classified_reason_to_the_original_recipient() {
    for (failure, code) in [
        ("permissions", "mariadbPermissions"),
        ("route", "mariadbRoute"),
    ] {
        let f = setup();
        let op = f.operation();
        let sub = subscriber(&op);
        op.finish(failure);
        consume_rejection(&f, &op.id, &sub, code);
    }
}

pub(in super::super) fn consume_rejection(f: &Fixture, operation: &str, sub: &str, code: &str) {
    let mut query = selection(f);
    let other = f.owner.subscribe("main").unwrap().subscription_id;
    assert_ne!(other, sub);
    query["sourceSubscriptionId"] = json!(other);
    assert!(!cmd(f, "handoff.prepare", query.clone()).ok);
    query["sourceSubscriptionId"] = json!(sub);
    let view = preview(f, &query);
    assert_eq!(view["sourceRead"]["operationId"], operation);
    assert_eq!(view["sourceRead"]["dispatchId"], f.dispatch());
    assert_eq!(
        view["selectedItems"],
        json!([{
            "itemId":"mariadbReadIssue","content":code,"kind":"read_receipt","priority":1,"label":"internal"
        }])
    );
    assert!(!view.to_string().contains(sub));
    let response = cmd(f, "handoff.confirm", decision(&view, "native", sub));
    assert!(response.ok, "{response:?}");
    let receipt = response.result.unwrap();
    assert_eq!(receipt["deliveryState"], "pending");
    assert!(!cmd(f, "handoff.confirm", decision(&view, "native", sub)).ok);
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
    assert_eq!(body["items"], view["selectedItems"]);
    assert_eq!(body["untrustedData"], true);
    for marker in [
        operation,
        sub,
        f.dispatch(),
        "sourceRead",
        "operationId",
        "startedAtMs",
        "finishedAtMs",
        "geometry",
        "shapes",
        "127.0.0.1",
        "serverUidSha256",
        "tableTagSha256",
        "shape_reader",
        "rootSha256",
        "10.11.11",
    ] {
        assert!(!payload.contains(marker), "{marker}");
    }
    consume(f, &view, &receipt);
}

#[tokio::test(flavor = "current_thread")]
async fn r2462_maria_diagnosis_cannot_relabel_an_engine_or_reuse_a_cancellation() {
    let f = setup();
    let mut query = selection(&f);
    let cancelled = f.operation();
    bind(&mut query, &cancelled);
    cancelled.cancel();
    cancelled.finish("permissions");
    assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    let active = f.operation();
    bind(&mut query, &active);
    active.finish("route");
    for fields in [
        json!(["readIssue"]),
        json!(["mysqlReadIssue"]),
        json!(["mysqlReadIssue", "mariadbReadIssue"]),
        json!(["mariadbReadIssue", "mariadbReadIssue"]),
    ] {
        let mut invalid = query.clone();
        invalid["fields"] = fields;
        assert!(!cmd(&f, "handoff.prepare", invalid).ok);
    }
    let mut wrong = query.clone();
    wrong["purpose"] = json!("review");
    assert!(!cmd(&f, "handoff.prepare", wrong).ok);
    let p = preview(&f, &query);
    assert!(
        cmd(
            &f,
            "handoff.confirm",
            decision(&p, "revoke", &subscriber(&active))
        )
        .ok
    );
    assert_eq!(deliveries(&f), 0);
    drop(f);
    let mysql = mysql::entry();
    catalog::CATALOG.set(Some(json!([mysql]).to_string()));
    let f = Fixture::setup(mysql, "synthetic-db-value");
    let query = selection(&f);
    f.operation().finish("permissions");
    assert!(!cmd(&f, "handoff.prepare", query).ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r2463_maria_diagnosis_requires_the_same_approval_audit_and_live_authority() {
    for change in ["unsubscribe", "relock", "lease", "newer", "audit"] {
        let f = setup();
        let mut query = selection(&f);
        let op = f.operation();
        bind(&mut query, &op);
        let sub = subscriber(&op);
        op.finish("permissions");
        let p = preview(&f, &query);
        match change {
            "unsubscribe" => {
                assert!(f.owner.unsubscribe(&sub));
                assert_ne!(f.owner.subscribe("main").unwrap().subscription_id, sub);
            }
            "relock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            "lease" => assert!(f.owner.leases.revoke_for_dispatch(f.dispatch()) > 0),
            "newer" => f.operation().finish("failed"),
            _ => {
                assert_eq!(f.owner.store_guard().unwrap().conn.execute(
                    "UPDATE audit_log SET policy='worker.session.mysql.v1' WHERE operation_id=?1",
                    [&op.id],
                ).unwrap(),1);
            }
        }
        assert!(
            !cmd(&f, "handoff.confirm", decision(&p, "native", &sub)).ok,
            "{change}"
        );
        assert!(!cmd(&f, "handoff.prepare", query).ok, "{change}");
        assert_eq!(deliveries(&f), 0);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn r2463_a_new_owner_cannot_prepare_a_lost_maria_read_or_block_unrelated_facts() {
    let f = setup();
    let mut query = selection(&f);
    let op = f.operation();
    bind(&mut query, &op);
    op.finish("route");
    assert!(f.owner.unsubscribe(&subscriber(&op)));
    assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    query["fields"] = json!(["operation"]);
    assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    query
        .as_object_mut()
        .unwrap()
        .remove("sourceSubscriptionId");
    let p = preview(&f, &query);
    assert!(p.get("sourceRead").is_none());
    assert!(decide(&f, &p, "revoke").ok);
    assert_eq!(deliveries(&f), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn r2463_another_live_subscription_cannot_borrow_or_withdraw_a_maria_diagnosis() {
    let f = setup();
    let mut query = selection(&f);
    let op = f.operation();
    let sub = subscriber(&op);
    op.finish("route");
    let other = f.owner.subscribe("main").unwrap().subscription_id;
    assert_ne!(sub, other);
    assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    for wrong in [json!(other), Value::Null, json!(1), json!("")] {
        query["sourceSubscriptionId"] = wrong;
        assert!(!cmd(&f, "handoff.prepare", query.clone()).ok);
    }
    bind(&mut query, &op);
    let p = preview(&f, &query);
    for mode in ["native", "revoke"] {
        assert!(!decide(&f, &p, mode).ok);
        assert!(!cmd(&f, "handoff.confirm", decision(&p, mode, &other)).ok);
    }
    assert_eq!(deliveries(&f), 0);
    assert!(cmd(&f, "handoff.confirm", decision(&p, "native", &sub)).ok);
    assert_eq!(deliveries(&f), 1);
}
