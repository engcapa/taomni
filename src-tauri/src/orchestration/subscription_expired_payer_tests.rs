//! The personal policy may end before the current subscription report.
//! Paid debits still close against both ledgers, but none of this
//! account's remaining capacity can support the next approval.
use super::*;

fn pair(repeated: bool) -> Joint {
    let mut f = source_periods(true, 2, &[], &[(1, if repeated { 300 } else { 200 })]);
    if repeated {
        f.advance();
    }
    f
}

fn discover(f: &Joint) -> Value {
    let mut op = f.open();
    op["type"] = json!("recheckExpiredPayers");
    op["previousAccounts"] = json!(f.payers.len());
    op
}

fn ask(f: &Joint, amount: u128) -> Value {
    let mut op = discover(f);
    op["terms"] = f.ask(amount)["terms"].clone();
    let mut aliases: Vec<_> = f
        .payers
        .iter()
        .filter(|p| p.reset() <= now_ms())
        .map(Payer::alias)
        .collect();
    aliases.sort();
    op["exitingAccounts"] = json!(aliases);
    op
}

fn approve(f: &Joint, amount: u128) -> Value {
    let op = ask(f, amount);
    let view = inspect(&f.d, op.clone()).unwrap();
    assert_eq!(view["exitingAccounts"], op["exitingAccounts"]);
    let mut accepted = confirm(&view);
    accepted["exitingAccounts"] = op["exitingAccounts"].clone();
    accepted["previousAccounts"] = op["previousAccounts"].clone();
    accepted["retireExpiredPayers"] = json!(true);
    accepted
}

#[test]
fn r971_an_expired_paid_ceiling_closes_both_ledgers_without_authorizing_its_remainder() {
    for history in [false, true] {
        let f = pair(history);
        let d = &f.d;
        let payer = &f.payers[1];
        let remaining = if history { 230 } else { 240 };
        let cap = payer.scope(&d.run);
        let ev = done(d, read(d, discover(&f)).unwrap()).unwrap();
        assert_eq!(
            ev["expiredPayers"],
            json!([{"accountAlias":payer.alias(),"resetAtMs":payer.reset()}])
        );
        assert_eq!(ev["allCurrent"], true);
        assert!(
            ev["accounts"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["state"] == "current")
        );
        assert!(ev.get("exitingAccounts").is_none());
        assert!(ev.get("lapsedAccounts").is_none());
        let prior = status(d);
        assert!(inspect(d, ask(&f, remaining + 1)).is_err());
        assert_eq!(status(d), prior);
        let op = approve(&f, remaining);
        let exits = op["consents"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["type"] == "leave")
            .collect::<Vec<_>>();
        assert_eq!(exits.len(), 1);
        assert_eq!(exits[0]["settledNano"], "13");
        assert_eq!(
            exits[0]["remainingNano"],
            if history { "224" } else { "237" }
        );
        assert_eq!(exits[0]["resetAtMs"], payer.reset());
        let receipt = renewal(d, op.clone()).unwrap();
        assert_eq!(receipt["retireExpiredPayers"], true);
        assert_eq!(receipt["previousAccounts"], 2);
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 1);
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            if history { "46" } else { "23" }
        );
        assert_eq!(receipt["budget"]["limitNano"], remaining.to_string());
        assert!(renewal(d, op).is_err());
        let mut s = d.owner.store_guard().unwrap();
        let closed = s.query_budget_status(&cap).unwrap();
        assert_eq!(closed.reset_at_ms, Some(payer.reset()));
        assert_eq!(closed.settled_nano, if history { "26" } else { "13" });
        assert_eq!(closed.reserved_nano, "0");
        assert!(
            reserve(
                &mut s,
                &d.scope,
                &cap,
                "expired",
                payer.identity.clone(),
                &"a".repeat(64),
                1
            )
            .is_err()
        );
        let retained = &f.payers[0];
        reserve(
            &mut s,
            &d.scope,
            &retained.scope(&d.run),
            "current",
            retained.identity.clone(),
            &"a".repeat(64),
            remaining,
        )
        .unwrap();
    }
}

#[test]
fn r971_requires_the_exact_expired_set_in_original_alias_order_and_a_surviving_payer() {
    let f = source_periods(true, 4, &[], &[(1, 200), (3, 240)]);
    for p in &f.payers[2..] {
        p.settle(&f.d, 15, false);
    }
    let input = ask(&f, 475);
    let before = status(&f.d);
    for ids in [
        json!([]),
        json!([f.payers[1].alias()]),
        json!([f.payers[0].alias()]),
        json!([f.payers[3].alias(), f.payers[3].alias()]),
        json!([input["exitingAccounts"][1], input["exitingAccounts"][0]]),
        json!([
            f.payers[1].alias(),
            f.payers[3].alias(),
            f.payers[0].alias()
        ]),
    ] {
        let mut forged = input.clone();
        forged["exitingAccounts"] = ids;
        assert!(inspect(&f.d, forged).is_err());
    }
    assert_eq!(status(&f.d), before);
    let op = approve(&f, 475);
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["exitingAccounts"], input["exitingAccounts"]);
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "53");
    let none = source_periods(true, 2, &[], &[(0, 220), (1, 210)]);
    assert!(inspect(&none.d, ask(&none, 2)).is_err());
    let all = joint(true);
    assert!(
        read(&all.d, discover(&all))
            .and_then(|page| done(&all.d, page))
            .is_err()
    );
}

#[test]
fn r971_neither_a_voluntary_exit_nor_an_unpaid_expiry_can_replace_a_paid_retirement() {
    let f = pair(false);
    for kind in ["recheckGroup", "recheckLapsed", "recheckSubset"] {
        let mut cmd = ask(&f, 1);
        cmd["type"] = json!(kind);
        if kind != "recheckSubset" {
            cmd.as_object_mut().unwrap().remove("exitingAccounts");
        }
        assert!(inspect(&f.d, cmd).is_err());
    }
    let inactive = source_periods(false, 2, &[], &[(1, 240)]);
    assert!(inspect(&inactive.d, ask(&inactive, 1)).is_err());
    let ended = with_deadlines(true, 2, &[(1, 200)]);
    assert!(inspect(&ended.d, ask(&ended, 1)).is_err());
    let approved = approve(&f, 10);
    let before = status(&f.d);
    for n in 0..9 {
        let mut wrong = approved.clone();
        match n {
            0 => {
                wrong.as_object_mut().unwrap().remove("retireExpiredPayers");
            }
            1 => wrong["retireExpiredPayers"] = Value::Null,
            2 => wrong["retireExpiredPayers"] = json!(false),
            3 => wrong["retireLapsed"] = json!(true),
            4 => wrong["exitingAccounts"] = json!([f.payers[0].alias()]),
            5 => wrong["consents"].as_array_mut().unwrap().swap(0, 1),
            6 => wrong["consents"][0]["settledNano"] = json!("0"),
            7 => wrong["consents"][0]["resetAtMs"] = json!(1),
            _ => wrong["combinedExit"] = json!(true),
        }
        if n == 1 || n == 2 {
            let wire = json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":wrong}});
            assert!(
                serde_json::from_value::<
                    crate::orchestration::billing_receipts::entitlement::Request,
                >(wire)
                .is_err()
            );
        } else {
            assert!(renewal(&f.d, wrong).is_err(), "{n}");
        }
    }
    assert_eq!(status(&f.d), before);
    assert!(renewal(&f.d, json!({"type":"cancel","ticket":approved["ticket"]})).is_ok());
    assert!(renewal(&f.d, approved).is_err());
}

#[test]
fn r971_missing_payment_receipt_pin_or_different_limit_prevents_reuse_at_expiry() {
    for change in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "UPDATE budget_reservations SET reserved_nano='12' WHERE scope_key LIKE 'acct:verified-b|%' AND state='settled'",
        "DELETE FROM budget_reservations WHERE scope_key LIKE 'acct:verified-b|%' AND state='settled'",
        "UPDATE budget_reservations SET reset_at_ms=201 WHERE scope_key LIKE 'acct:verified-b|%' AND state='policy'",
        "UPDATE budget_reservations SET state='reserved' WHERE scope_key LIKE 'acct:verified-b|%' AND state='settled'",
    ] {
        let f = pair(false);
        assert_eq!(
            f.d.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(change, [])
                .unwrap(),
            1
        );
        assert!(inspect(&f.d, ask(&f, 10)).is_err(), "{change}");
    }
}

#[test]
fn r971_an_expired_contributors_correction_during_final_write_rolls_back_the_entire_decision() {
    let f = pair(true);
    let op = approve(&f, 120);
    let before = status(&f.d);
    f.d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER change_exit AFTER INSERT ON audit_log
         WHEN NEW.policy='budget.restricted.renewal.v1'
         BEGIN UPDATE budget_reservations SET settled_nano='11'
         WHERE dispatch_id='dispatch-b' AND turn_id='turn-2' AND state='settled'; END;",
        )
        .unwrap();
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
    let s = f.d.owner.store_guard().unwrap();
    let original: i64 = s
        .conn
        .query_row(
            "SELECT count(*) FROM budget_reservations
             WHERE dispatch_id='dispatch-b' AND turn_id='turn-2' AND settled_nano='13'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(original, 2);
}
