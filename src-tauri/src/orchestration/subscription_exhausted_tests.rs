//! An account can have a live signed plan and no personal budget left.
//! Only the original group may retire the debit. No amount is restored.
use super::*;

fn spent(history: bool) -> Joint {
    let mut f = source_with_amounts(true, 2, &[], &[], &[(1, if history { 26 } else { 13 })]);
    if history {
        f.advance();
    }
    f
}

fn request_subset(f: &Joint, limit: u128) -> Value {
    let mut op = f.ask(limit);
    op["type"] = json!("recheckSubset");
    op["exitingAccounts"] = json!([f.payers[1].alias()]);
    op
}

fn accept(f: &Joint, op: Value) -> Value {
    let view = inspect(&f.d, op.clone()).unwrap();
    assert_eq!(view["exitingAccounts"], op["exitingAccounts"]);
    let mut action = confirm(&view);
    action["previousAccounts"] = op["previousAccounts"].clone();
    for key in ["exitingAccounts", "endedPayers", "voluntaryPayers"] {
        if let Some(v) = view.get(key) {
            action[key] = v.clone();
        }
    }
    if op["type"] == "recheckExpiredPayers" {
        action["retireExpiredPayers"] = json!(true);
    }
    action
}

#[test]
fn r1211_spent_is_a_reviewed_exit_only_and_never_replenishes_a_live_budget() {
    for history in [false, true] {
        let f = spent(history);
        let d = &f.d;
        let outgoing = &f.payers[1];
        let limit = if history { "26" } else { "13" };
        let remaining = if history { 230 } else { 240 };
        let before = status(d);
        let snapshot = done(d, read(d, f.open()).unwrap()).unwrap();
        let spent = json!([{"accountAlias":outgoing.alias(),"limitNano":limit,
            "resetAtMs":outgoing.reset()}]);
        assert_eq!(snapshot["exhaustedPayers"], spent);
        assert_eq!(snapshot["allCurrent"], true);
        assert!(snapshot.get("expiredPayers").is_none());
        assert!(snapshot.get("exitingAccounts").is_none());
        assert!(inspect(d, f.ask(1)).is_err());
        assert!(inspect(d, request_subset(&f, remaining + 1)).is_err());
        assert_eq!(status(d), before);
        let action = accept(&f, request_subset(&f, remaining));
        let leaving = action["consents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "leave")
            .unwrap();
        assert_eq!(leaving["accountAlias"], outgoing.alias());
        assert_eq!(leaving["limitNano"], limit);
        assert_eq!(leaving["remainingNano"], "0");
        assert_eq!(leaving["settledNano"], "13");
        assert_eq!(leaving["earlierNano"], if history { "13" } else { "0" });
        let result = renewal(d, action.clone()).unwrap();
        assert_eq!(result["exhaustedPayers"], spent);
        assert_eq!(result["consents"], action["consents"]);
        assert_eq!(
            result["budget"]["historicalSettledNano"],
            if history { "46" } else { "23" }
        );
        assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 1);
        assert!(renewal(d, action).is_err());
        let mut s = d.owner.store_guard().unwrap();
        let former = outgoing.scope(&d.run);
        assert!(
            reserve(
                &mut s,
                &d.scope,
                &former,
                "again",
                outgoing.identity.clone(),
                &"a".repeat(64),
                1
            )
            .is_err()
        );
        let personal = s.query_budget_status(&former).unwrap();
        assert_eq!(personal.settled_nano, limit);
        assert_eq!(personal.reserved_nano, "0");
        assert!(personal.blocked);
        let retained = &f.payers[0];
        reserve(
            &mut s,
            &d.scope,
            &retained.scope(&d.run),
            "kept",
            retained.identity.clone(),
            &"a".repeat(64),
            remaining,
        )
        .unwrap();
        assert_eq!(
            s.query_budget_status(&d.scope).unwrap().reserved_nano,
            remaining.to_string()
        );
    }
}

#[test]
fn r1211_departures_cannot_skip_swap_or_revive_a_paid_zero_balance() {
    let f = spent(false);
    let before = status(&f.d);
    let mut wrong = request_subset(&f, 10);
    wrong["exitingAccounts"] = json!([f.payers[0].alias()]);
    assert!(inspect(&f.d, wrong).is_err());
    for (field, value) in [
        ("limitNano", "14"),
        ("remainingNano", "1"),
        ("remainingNano", "00"),
        ("settledNano", "12"),
    ] {
        let mut action = accept(&f, request_subset(&f, 40));
        let row = action["consents"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["type"] == "leave")
            .unwrap();
        row[field] = json!(value);
        assert!(renewal(&f.d, action).is_err());
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r1211_spent_and_expired_are_checked_as_an_ordered_union_with_distinct_reasons() {
    let f = source_with_amounts(true, 4, &[], &[(2, 200)], &[(1, 13)]);
    for payer in &f.payers[2..] {
        payer.settle(&f.d, 15, false);
    }
    let mut op = f.ask(240);
    op["previousAccounts"] = json!(4);
    op["type"] = json!("recheckExpiredPayers");
    op["exitingAccounts"] = json!([f.payers[2].alias()]);
    assert!(inspect(&f.d, op.clone()).is_err());
    let mut union = f.payers[1..].iter().map(Payer::alias).collect::<Vec<_>>();
    union.sort();
    op["exitingAccounts"] = json!(union);
    assert!(inspect(&f.d, op.clone()).is_err());
    op["voluntaryPayers"] = json!([f.payers[1].alias()]);
    assert!(inspect(&f.d, op.clone()).is_err());
    op["voluntaryPayers"] = json!([f.payers[3].alias()]);
    let action = accept(&f, op);
    let result = renewal(&f.d, action).unwrap();
    assert_eq!(result["exitingAccounts"], json!(union));
    assert_eq!(result["voluntaryPayers"], json!([f.payers[3].alias()]));
    assert_eq!(
        result["exhaustedPayers"][0]["accountAlias"],
        f.payers[1].alias()
    );
    assert_eq!(result["budget"]["limitNano"], "240");
    assert_eq!(result["budget"]["historicalSettledNano"], "53");
}

#[test]
fn r1211_a_paid_policy_can_be_exhausted_and_elapsed_without_double_counting() {
    for closed in [false, true] {
        let ends: &[(usize, i64)] = if closed { &[(1, 200)] } else { &[] };
        let f = source_with_amounts(true, 2, ends, &[(1, 200)], &[(1, 13)]);
        let mut op = request_subset(&f, 240);
        op["type"] = json!("recheckExpiredPayers");
        if closed {
            op["includeEndedSubscriptions"] = json!(true);
        }
        let view = inspect(&f.d, op.clone()).unwrap();
        let alias = f.payers[1].alias();
        assert_eq!(
            view["expiredPayers"],
            json!([{"accountAlias":alias,"resetAtMs":200}])
        );
        assert_eq!(
            view["exhaustedPayers"],
            json!([{"accountAlias":alias,"resetAtMs":200,"limitNano":"13"}])
        );
        assert_eq!(view.get("endedPayers").is_some(), closed);
        let action = accept(&f, op);
        let result = renewal(&f.d, action).unwrap();
        assert_eq!(result["exitingAccounts"], json!([alias]));
        assert_eq!(result["exhaustedPayers"], view["exhaustedPayers"]);
        assert_eq!(result["budget"]["historicalSettledNano"], "23");
    }
}

#[test]
fn r1211_union_cannot_leave_only_spent_or_expired_payers() {
    let f = source_with_amounts(true, 2, &[], &[(0, 200)], &[(1, 13)]);
    let mut op = f.open();
    op["type"] = json!("recheckExpiredPayers");
    let before = status(&f.d);
    assert!(read(&f.d, op).and_then(|page| done(&f.d, page)).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1211_changed_spent_row_during_audit_rolls_back_the_whole_renewal() {
    let f = spent(true);
    let d = &f.d;
    let before = status(d);
    let action = accept(&f, request_subset(&f, 40));
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER change_spent AFTER INSERT ON audit_log
         WHEN NEW.policy='budget.restricted.renewal.v1'
         BEGIN UPDATE budget_reservations SET settled_nano='12'
           WHERE dispatch_id='dispatch-b' AND turn_id='turn-1' AND state='settled'; END;",
        )
        .unwrap();
    assert!(renewal(d, action).is_err());
    assert_eq!(before, status(d));
    let s = d.owner.store_guard().unwrap();
    assert_eq!(
        s.query_budget_status(&f.payers[1].scope(&d.run))
            .unwrap()
            .settled_nano,
        "26"
    );
}
