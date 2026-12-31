//! Real receipt transactions with in-memory HTTP responses, no transport.
use super::*;

fn reply(status: u16, retry: &str) -> reqwest::Response {
    axum::http::Response::builder()
        .status(status)
        .header("retry-after", retry)
        .header("content-type", "application/json")
        .body(
            r#"{"error":{"type":"billing_error","code":429,"message":"private-outage"}}"#
                .to_owned(),
        )
        .unwrap()
        .into()
}

#[tokio::test]
async fn r1241_outage_is_one_unknown_delivery_and_manual_hold_without_a_refund_or_replay() {
    let f = fixture().await;
    let (reg, permit) = approved(&f).await;
    let mut receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    let amount = || {
        f.owner
            .store_guard()
            .unwrap()
            .query_budget_status("account:one")
            .unwrap()
            .reserved_nano
    };
    let before = amount();
    assert!(receipt.unavailable(&reply(529, "67")).unwrap());
    assert!(receipt.unavailable(&reply(503, "120")).is_err());
    assert!(receipt.finalize("confirmed").is_err());
    drop(receipt);
    drop(reg);
    assert_eq!(amount(), before);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "unknown");
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let view = account(&f, "main", Value::Null).unwrap();
    let hold = &view["items"][0]["limit"];
    assert_eq!(hold["phase"], "waiting");
    assert_eq!(hold["outage"]["status"], 529);
    assert_eq!(hold["outage"]["seenAtMs"], hold["observedAtMs"]);
    assert_eq!(
        hold["retryAtMs"].as_i64().unwrap() - hold["observedAtMs"].as_i64().unwrap(),
        67000
    );
    assert_eq!(hold["cause"], "unknown");
    assert!(!view.to_string().contains("private-outage"));
    assert!(!view.to_string().contains(KEY));
    assert!(account(&f, "main", decide(&view, true)).is_err());
    let store = f.owner.store_guard().unwrap();
    let states: (i64, i64, i64) = store
        .conn
        .query_row(
            "SELECT COUNT(*), SUM(e.state='unknown'), SUM(a.result='unknown') FROM effects e
         JOIN audit_log a ON e.operation_id=a.operation_id WHERE e.kind='model.request'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(states, (1, 1, 1));
    let leaked: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE instr(value_json,'private-outage')>0)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!leaked);
}

#[tokio::test]
async fn r1241_manual_availability_permission_does_not_replay_an_unresolved_prompt() {
    let f = fixture().await;
    let (reg, permit) = approved(&f).await;
    let mut receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    for status in [200, 400, 429, 500, 502, 504] {
        assert!(!receipt.unavailable(&reply(status, "120")).unwrap());
    }
    assert!(receipt.unavailable(&reply(503, "invalid")).unwrap());
    drop(reg);
    let view = account(&f, "main", Value::Null).unwrap();
    let current = &view["items"][0]["limit"];
    assert_eq!(current["phase"], "review");
    assert!(current["retryAtMs"].is_null());
    assert_eq!(current["outage"]["status"], 503);
    assert!(account(&f, "detached", decide(&view, true)).is_err());
    let armed = account(&f, "main", decide(&view, true)).unwrap();
    assert_eq!(armed["items"][0]["limit"]["outage"], current["outage"]);
    assert_eq!(armed["items"][0]["limit"]["phase"], "armed");
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let after = account(&f, "main", decide(&armed, false)).unwrap();
    assert_eq!(after["items"][0]["limit"]["phase"], "review");
    assert_eq!(after["items"][0]["limit"]["outage"], current["outage"]);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "unknown");
}

#[tokio::test]
async fn r1241_hold_writer_failure_rolls_back_the_effect_and_allows_only_reconciliation() {
    let f = fixture().await;
    let (reg, permit) = approved(&f).await;
    let mut receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    let state = || {
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT state FROM effects WHERE kind='model.request'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER fail_outage BEFORE INSERT ON settings
         WHEN NEW.key LIKE 'provider.limit.v1.%' BEGIN SELECT RAISE(ABORT,'rejected'); END;",
        )
        .unwrap();
    assert!(receipt.unavailable(&reply(503, "10")).is_err());
    assert_eq!(state(), "dispatched");
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER fail_outage")
        .unwrap();
    drop(receipt);
    drop(reg);
    assert_eq!(state(), "unknown");
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let view = account(&f, "main", Value::Null).unwrap();
    assert!(view["items"][0]["limit"].is_null());
}
