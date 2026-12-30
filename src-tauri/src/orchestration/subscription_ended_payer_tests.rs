//! Closing a paid, ended issuer report does not authorize another
//! dispatch or transfer an unspent personal balance.
use super::*;

fn closing(count: usize, history: bool, same_time: bool) -> Joint {
    let point = if history { 300 } else { 200 };
    let end = point + 60_000;
    let mut f = source_periods(
        true,
        count,
        &[(1, point)],
        &[(1, if same_time { end } else { point })],
    );
    if history {
        for payer in &f.payers[2..] {
            payer.settle(&f.d, 15, false);
        }
        f.advance();
    }
    f
}

fn discovery(f: &Joint, absent: bool) -> Value {
    let mut op = f.open();
    op["type"] = json!(if absent {
        "recheckExpiredRoster"
    } else {
        "recheckExpiredPayers"
    });
    op["previousAccounts"] = json!(f.payers.len());
    op["includeEndedSubscriptions"] = json!(true);
    op
}

fn ask(f: &Joint, amount: u128, absent: bool, extra: bool) -> Value {
    let mut op = discovery(f, absent);
    op["terms"] = f.ask(amount)["terms"].clone();
    let mut exits = vec![f.payers[1].alias()];
    if absent {
        op["retire"] = json!(if f.review == NEXT {
            "inactive"
        } else {
            "unused"
        });
    }
    if extra {
        exits.push(f.payers[2].alias());
        op["voluntaryPayers"] = json!([f.payers[2].alias()]);
    }
    exits.sort();
    op["exitingAccounts"] = json!(exits);
    op
}

fn approve(f: &Joint, amount: u128, absent: bool, extra: bool) -> Value {
    let request = ask(f, amount, absent, extra);
    let view = inspect(&f.d, request.clone()).unwrap();
    assert_eq!(view["endedPayers"], json!([f.payers[1].alias()]));
    assert_eq!(view["allCurrent"], false);
    let mut op = confirm(&view);
    for name in ["endedPayers", "exitingAccounts"] {
        op[name] = view[name].clone();
    }
    op["previousAccounts"] = request["previousAccounts"].clone();
    op["retireExpiredPayers"] = json!(true);
    if extra {
        op["voluntaryPayers"] = view["voluntaryPayers"].clone();
    }
    if absent {
        op["combinedExit"] = json!(true);
        op[if f.review == NEXT {
            "retireInactive"
        } else {
            "retireUnused"
        }] = json!(true);
    }
    op
}

#[test]
fn r1111_closed_personal_and_issuer_periods_require_both_signed_debits_and_never_grant_new_capacity()
 {
    for (history, same) in [(false, true), (true, false)] {
        let f = closing(2, history, same);
        let d = &f.d;
        let old = &f.payers[1];
        let live = &f.payers[0];
        let before = status(d);
        let view = done(d, read(d, discovery(&f, false)).unwrap()).unwrap();
        assert_eq!(view["allCurrent"], false);
        assert_eq!(view["endedPayers"], json!([old.alias()]));
        assert_eq!(
            view["expiredPayers"],
            json!([{"accountAlias":old.alias(),"resetAtMs":old.reset()}])
        );
        for row in view["accounts"].as_array().unwrap() {
            if row["accountAlias"] == old.alias() {
                assert_eq!(row["state"], "ended");
                assert_eq!(row["current"], false);
                assert_eq!(row["reports"][0]["endMs"], old.end);
            } else {
                assert_eq!(row["accountAlias"], live.alias());
                assert_eq!(row["state"], "current");
            }
            assert!(row.get("reference").is_none());
        }
        let remaining = if history { 230 } else { 240 };
        assert!(inspect(d, ask(&f, remaining + 1, false, false)).is_err());
        assert_eq!(status(d), before);
        let op = approve(&f, remaining, false, false);
        let left = op["consents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "leave")
            .unwrap();
        assert_eq!(left["accountAlias"], old.alias());
        assert_eq!(left["settledNano"], "13");
        assert_eq!(left["resetAtMs"], old.reset());
        let receipt = renewal(d, op.clone()).unwrap();
        assert_eq!(receipt["endedPayers"], view["endedPayers"]);
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 1);
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            if history { "46" } else { "23" }
        );
        assert!(renewal(d, op).is_err());
        let mut s = d.owner.store_guard().unwrap();
        let closed = s.query_budget_status(&old.scope(&d.run)).unwrap();
        assert_eq!(closed.reset_at_ms, Some(old.reset()));
        assert_eq!(closed.settled_nano, if history { "26" } else { "13" });
        assert!(
            reserve(
                &mut s,
                &d.scope,
                &old.scope(&d.run),
                "retired",
                old.identity.clone(),
                &"a".repeat(64),
                1
            )
            .is_err()
        );
        reserve(
            &mut s,
            &d.scope,
            &live.scope(&d.run),
            "retained",
            live.identity.clone(),
            &"a".repeat(64),
            remaining,
        )
        .unwrap();
    }
}

fn decodes_renewal(operation: Value) -> bool {
    serde_json::from_value::<crate::orchestration::billing_receipts::entitlement::Request>(
        json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":operation}}),
    ).is_ok()
}

#[test]
fn r1111_explicit_closed_account_review_is_disjoint_from_current_limits_and_cannot_close_every_account()
 {
    let f = closing(2, false, true);
    let mut legacy = ask(&f, 1, false, false);
    legacy
        .as_object_mut()
        .unwrap()
        .remove("includeEndedSubscriptions");
    let before = status(&f.d);
    assert!(decodes_renewal(legacy.clone()));
    assert!(inspect(&f.d, legacy.clone()).is_err());
    for bad in [Value::Null, json!(false), json!(1), json!("true")] {
        legacy["includeEndedSubscriptions"] = bad;
        assert!(!decodes_renewal(legacy.clone()));
        assert_eq!(status(&f.d), before);
    }
    let live = source_periods(true, 2, &[], &[(1, 200)]);
    assert!(inspect(&live.d, ask(&live, 10, false, false)).is_err());
    let closed = source_periods(true, 2, &[(0, 200), (1, 200)], &[]);
    assert!(inspect(&closed.d, ask(&closed, 10, false, false)).is_err());
}

#[test]
fn r1111_ended_payment_and_the_original_absent_or_voluntary_member_need_disjoint_proofs() {
    let f = closing(4, true, true);
    f.payers[2].settle(&f.d, 15, true);
    let op = approve(&f, 230, true, true);
    assert_eq!(op["consents"][3]["type"], "inactive");
    assert_eq!(op["voluntaryPayers"], json!([f.payers[2].alias()]));
    let result = renewal(&f.d, op).unwrap();
    assert_eq!(result["retireInactive"], true);
    assert_eq!(result["voluntaryPayers"], json!([f.payers[2].alias()]));
    assert_eq!(result["endedPayers"], json!([f.payers[1].alias()]));
    assert_eq!(result["budget"]["historicalSettledNano"], "91");
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 1);
}

#[test]
fn r1111_a_legacy_or_wrong_ended_list_cannot_confirm_a_real_closed_charge() {
    let f = closing(2, false, true);
    let before = status(&f.d);
    for bad in [
        None,
        Some(Value::Null),
        Some(json!([])),
        Some(json!([f.payers[0].alias()])),
        Some(json!([f.payers[1].alias(), f.payers[1].alias()])),
    ] {
        let mut op = approve(&f, 10, false, false);
        if let Some(other) = bad {
            op["endedPayers"] = other;
        } else {
            op.as_object_mut().unwrap().remove("endedPayers");
        }
        if op.get("endedPayers").is_some_and(Value::is_null) {
            assert!(!decodes_renewal(op));
        } else {
            assert!(decodes_renewal(op.clone()));
            assert!(renewal(&f.d, op).is_err());
        }
        assert_eq!(status(&f.d), before);
    }
    let op = approve(&f, 10, false, false);
    assert!(renewal(&f.d, op).is_ok());
}

#[test]
fn r1111_an_inflight_change_to_an_already_closed_charge_rolls_back_the_entire_period() {
    let f = closing(2, true, true);
    let before = status(&f.d);
    let op = approve(&f, 200, false, false);
    f.d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER change_ended AFTER INSERT ON audit_log
         WHEN NEW.policy='budget.restricted.renewal.v1'
         BEGIN UPDATE budget_reservations SET settled_nano='12'
         WHERE dispatch_id='dispatch-b' AND turn_id='turn-2' AND state='settled'; END;",
        )
        .unwrap();
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
    assert_eq!(
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT count(*) FROM budget_reservations
          WHERE dispatch_id='dispatch-b' AND turn_id='turn-2' AND settled_nano='13'",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
        2
    );
}
