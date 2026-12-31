//! A previous group payment does not fund a period with no signed
//! closing turn. Its original personal opening must still balance.
use super::*;

#[path = "subscription_resume_paid_tests.rs"]
mod readmit;

fn inactive() -> Joint {
    let mut f = joint(true);
    f.advance_members(false);
    f
}

fn request(f: &Joint, amount: Option<u128>) -> Value {
    let mut op = amount.map_or_else(|| f.open(), |value| f.ask(value));
    op["type"] = json!("recheckInactive");
    op
}

fn approval(f: &Joint, amount: u128) -> Value {
    let view = inspect(&f.d, request(f, Some(amount))).unwrap();
    let mut op = confirm(&view);
    op["previousAccounts"] = json!(2);
    op["retireInactive"] = json!(true);
    op
}

#[test]
fn r891_historical_payment_is_disclosed_separately_and_never_implies_a_new_turn_or_credit() {
    let f = inactive();
    let d = &f.d;
    let view = done(d, read(d, request(&f, None)).unwrap()).unwrap();
    assert_eq!(view["payerHistory"].as_array().unwrap().len(), 1);
    assert_eq!(view["payerHistory"][0]["earlier"]["settledNano"], "10");
    assert_eq!(view["accounts"].as_array().unwrap().len(), 1);
    assert!(view.get("unusedAccounts").is_none());
    let absent = &view["inactiveAccounts"];
    assert_eq!(absent.as_array().unwrap().len(), 1);
    let item = &absent[0];
    assert_eq!(item["accountAlias"], f.payers[1].alias());
    assert_eq!(item["limitNano"], "250");
    assert_eq!(
        item["earlier"],
        json!({"settledNano":"13","remainingNano":"237","turns":1,"periods":1})
    );
    assert_eq!(item["sourceReview"].as_str().unwrap().len(), 64);
    for private in [
        "verified-b",
        "instance-b",
        "dispatch-b",
        "proof-b",
        "session-b",
        "acct:",
    ] {
        assert!(!view.to_string().contains(private));
    }
    assert!(inspect(d, request(&f, Some(231))).is_err());
    let before = status(d);
    let mut legacy = request(&f, Some(230));
    legacy["type"] = json!("recheckUnused");
    assert!(inspect(d, legacy).is_err());
    assert!(inspect(d, f.ask(230)).is_err());
    assert_eq!(status(d), before);
}

#[test]
fn r891_exiting_keeps_prior_debits_and_restricts_new_reservations_to_the_current_payer() {
    let f = inactive();
    let d = &f.d;
    let exact = approval(&f, 230);
    assert_eq!(exact["consents"][0]["type"], "carry");
    assert_eq!(exact["consents"][1]["type"], "inactive");
    assert_eq!(
        exact["consents"][1]["original"]["earlier"]["settledNano"],
        "13"
    );
    let result = renewal(d, exact.clone()).unwrap();
    assert_eq!(result["consents"], exact["consents"]);
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 1);
    assert_eq!(result["budget"]["historicalSettledNano"], "33");
    assert_eq!(result["budget"]["limitNano"], "230");
    assert_eq!(result["previousAccounts"], 2);
    assert_eq!(result["retireInactive"], true);
    assert!(result.get("retireUnused").is_none());
    assert!(renewal(d, exact).is_err());
    let mut store = d.owner.store_guard().unwrap();
    let previous = &f.payers[1];
    let cap = previous.scope(&d.run);
    assert!(
        reserve(
            &mut store,
            &d.scope,
            &cap,
            "departed",
            previous.identity.clone(),
            &"a".repeat(64),
            1
        )
        .is_err()
    );
    let usage = store.query_budget_status(&cap).unwrap();
    assert_eq!(usage.total_committed_nano, "13");
    assert_eq!(usage.limit_nano, "250");
    let active = &f.payers[0];
    reserve(
        &mut store,
        &d.scope,
        &active.scope(&d.run),
        "active",
        active.identity.clone(),
        &"a".repeat(64),
        230,
    )
    .unwrap();
}

#[test]
fn r891_never_used_members_and_paid_members_do_not_supply_an_inactive_approval() {
    let f = joint(false);
    assert!(inspect(&f.d, request(&f, Some(20))).is_err());
    f.d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE dispatches SET submission='prepared' WHERE id='dispatch-b'",
            [],
        )
        .unwrap();
    assert!(inspect(&f.d, request(&f, Some(20))).is_err());
    let mut both = joint(true);
    both.advance();
    assert!(inspect(&both.d, request(&both, Some(20))).is_err());
    assert!(inspect(&both.d, both.ask(20)).is_ok());
}

#[test]
fn r891_history_and_retirement_are_explicit_typed_confirmations_bound_to_the_original_count() {
    let f = inactive();
    let original = approval(&f, 100);
    let before = status(&f.d);
    for n in 0..10 {
        let mut op = original.clone();
        match n {
            0 => {
                op.as_object_mut().unwrap().remove("retireInactive");
            }
            1 => op["retireUnused"] = json!(true),
            2 => op["previousAccounts"] = json!(3),
            3 => op["consents"][1]["type"] = json!("unused"),
            4 => op["consents"][1]["original"]["earlier"]["remainingNano"] = json!("238"),
            5 => op["consents"][1]["original"]["earlier"]["settledNano"] = json!("12"),
            6 => op["consents"][1]["original"]["earlier"]["periods"] = json!(2),
            7 => op["consents"][1]["original"]["earlier"]["turns"] = json!(2),
            8 => op["consents"][1]["original"]["sourceReview"] = json!(PREVIOUS),
            _ => op["consents"].as_array_mut().unwrap().reverse(),
        }
        assert!(renewal(&f.d, op).is_err(), "{n}");
    }
    for n in [json!(false), Value::Null, json!("yes"), json!(1)] {
        let mut op = original.clone();
        op["retireInactive"] = n;
        let decoded = serde_json::from_value::<
            crate::orchestration::billing_receipts::entitlement::Request,
        >(
            json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":op}}),
        );
        assert!(decoded.is_err());
    }
    assert_eq!(status(&f.d), before);
}

#[test]
fn r891_a_late_change_to_either_half_of_an_inactive_payment_rolls_back_the_renewal() {
    for modification in [
        "UPDATE budget_reservations SET reserved_nano='18' WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'",
        "UPDATE budget_reservations SET updated_at_ms=updated_at_ms+1 WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'run:%'",
        "DELETE FROM sessions WHERE dispatch_id='dispatch-b'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
    ] {
        let f = inactive();
        let before = status(&f.d);
        let action = approval(&f, 100);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER change_history AFTER INSERT ON audit_log
             WHEN NEW.policy='budget.restricted.renewal.v1' BEGIN {modification}; END;"
            ))
            .unwrap();
        assert!(renewal(&f.d, action).is_err(), "{modification}");
        assert_eq!(status(&f.d), before);
        let s = f.d.owner.store_guard().unwrap();
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT count(*) FROM audit_log WHERE policy=?1",
                    [DECISION],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            2
        );
        assert_eq!(
            s.query_budget_status(&f.payers[1].scope(&f.d.run))
                .unwrap()
                .settled_nano,
            "13"
        );
    }
}
