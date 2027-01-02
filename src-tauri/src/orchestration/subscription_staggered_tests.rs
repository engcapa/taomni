//! A, B and C remain the only recognized identities. After C and B
//! leave at different closes, either one may be the last to return.
use super::*;

fn earlier_returns(first: usize) -> Joint {
    let mut f = with_payers(true, 3);
    f.payers[2].settle(&f.d, 15, false);
    f.advance();
    close(&mut f, 300, 3, &[10, 13], Step::Leave(Retirement::Inactive));
    close(&mut f, 400, 2, &[10], Step::Leave(Retirement::Inactive));
    let returning: &'static [usize] = match first {
        1 => &[1],
        2 => &[2],
        _ => unreachable!(),
    };
    close(
        &mut f,
        500,
        1,
        &[10],
        Step::Return(Readmission::Series(2), returning),
    );
    f.payers[first].settle_payment(
        &f.d,
        if first == 1 { 13 } else { 15 },
        5,
        if first == 1 { 3 } else { 2 },
    );
    f
}

fn ask_last(f: &Joint, amount: u128, depth: usize) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("readmitGroup");
    op["staggeredPeriods"] = json!(depth);
    op
}

fn approve_last(f: &Joint, amount: u128, depth: usize, last: usize) -> Value {
    let view = inspect(&f.d, ask_last(f, amount, depth)).unwrap();
    let mut op = confirm(&view);
    op["previousAccounts"] = json!(2);
    op["readmittedAccounts"] = json!([f.payers[last].alias()]);
    op["staggeredPeriods"] = json!(depth);
    op
}

#[test]
fn r2696_only_the_original_balance_follows_the_last_return_from_either_reduction() {
    // A paid 50. B paid twice before leaving, C once. Only the
    // member restored earlier pays a third (B) or second (C) time.
    for (first, maximum, historical, settled, remaining, exit) in [
        (1, 646, "104", "15", "235", 3),
        (2, 644, "106", "26", "224", 2),
    ] {
        let f = earlier_returns(first);
        let last = 3 - first;
        let before = status(&f.d);
        assert!(inspect(&f.d, ask_last(&f, maximum + 1, 3)).is_err());
        let op = approve_last(&f, maximum, 3, last);
        let consents = op["consents"].as_array().unwrap();
        assert_eq!(consents.len(), 3);
        let original = &consents[2]["original"];
        assert_eq!(consents[2]["type"], "readmitInactive");
        assert_eq!(original["accountAlias"], f.payers[last].alias());
        assert_eq!(original["earlier"]["settledNano"], settled);
        assert_eq!(original["earlier"]["remainingNano"], remaining);
        assert_eq!(original["reduction"]["stepsBack"], exit);
        assert_eq!(
            original["reduction"]["periods"],
            json!([
                {"closedAtMs":500,"approvedAtMs":501,"before":1,"after":2,
                    "rejoined":[{"accountAlias":f.payers[first].alias(),"leftStepsBack":5-exit}]},
                {"closedAtMs":400,"approvedAtMs":401,"before":2,"after":1},
                {"closedAtMs":300,"approvedAtMs":301,"before":3,"after":2}
            ])
        );
        for private in ["verified-", "dispatch-", "session-", "proof-", "acct:"] {
            assert!(!original.to_string().contains(private));
        }
        assert_eq!(status(&f.d), before);
        let result = renewal(&f.d, op.clone()).unwrap();
        assert_eq!(result["consents"], op["consents"]);
        assert_eq!(result["staggeredPeriods"], 3);
        assert_eq!(result["readmittedAccounts"], op["readmittedAccounts"]);
        assert!(result.get("remainingPeriods").is_none());
        assert!(result.get("groupReview").is_none());
        assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 3);
        assert_eq!(result["budget"]["historicalSettledNano"], historical);
        assert_eq!(result["budget"]["limitNano"], maximum.to_string());
        assert!(renewal(&f.d, op).is_err());
    }
}

#[test]
fn r2696_staggered_unused_account_survives_an_unchanged_roster_without_losing_the_first_exit() {
    let mut f = super::super::super::series::staggered(3);
    close(
        &mut f,
        400,
        1,
        &[10],
        Step::Return(Readmission::Series(2), &[1]),
    );
    f.payers[1].settle_payment(&f.d, 13, 4, 2);
    close(&mut f, 500, 2, &[10, 13], Step::Paid);
    f.payers[1].settle_payment(&f.d, 13, 5, 3);
    assert!(inspect(&f.d, ask_last(&f, 662, 4)).is_err());
    let op = approve_last(&f, 661, 4, 2);
    assert_eq!(op["consents"][2]["type"], "readmit");
    let proof = &op["consents"][2]["original"];
    assert_eq!(proof["reduction"]["stepsBack"], 4);
    assert_eq!(proof["reduction"]["periods"][0]["before"], 2);
    assert_eq!(proof["reduction"]["periods"][0]["after"], 2);
    assert!(proof.get("earlier").is_none());
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["historicalSettledNano"], "89");
}

#[test]
fn r2697_staggered_history_requires_the_exact_interval_and_distinct_approvals() {
    let f = earlier_returns(1);
    let before = status(&f.d);
    for invalid in [Value::Null, json!(2), json!(13), json!("3"), json!(3.2)] {
        let mut op = ask_last(&f, 200, 3);
        op["staggeredPeriods"] = invalid;
        malformed_renewal(op);
    }
    // The next older approval did not remove anyone. It cannot be
    // included merely to get a different start date for the same group.
    assert!(inspect(&f.d, ask_last(&f, 200, 4)).is_err());
    for field in [
        "singleGapPeriods",
        "remainingPeriods",
        "reductions",
        "reviewedPeriods",
        "rejoinedPeriods",
        "absentPeriods",
    ] {
        let mut op = ask_last(&f, 200, 3);
        op[field] = json!(3);
        assert!(inspect(&f.d, op.clone()).is_err(), "{field}");
        op.as_object_mut().unwrap().remove("staggeredPeriods");
        assert!(inspect(&f.d, op).is_err(), "{field}");
    }
    let op = approve_last(&f, 200, 3, 2);
    for i in 0..6 {
        let mut wrong = op.clone();
        let point = &mut wrong["consents"][2]["original"]["reduction"];
        match i {
            0 => point["periods"][0]["rejoined"][0]["accountAlias"] = json!(f.payers[0].alias()),
            1 => point["periods"][1]["approvedAtMs"] = json!(402),
            2 => wrong["staggeredPeriods"] = json!(4),
            3 => wrong["readmittedAccounts"] = json!([f.payers[1].alias()]),
            4 => {
                wrong.as_object_mut().unwrap().remove("staggeredPeriods");
            }
            _ => wrong["remainingPeriods"] = json!(3),
        }
        assert!(renewal(&f.d, wrong).is_err(), "{i}");
        assert_eq!(status(&f.d), before);
    }
    assert!(renewal(&f.d, approve_last(&f, 200, 3, 2)).is_ok());
}

#[test]
fn r2698_staggered_rechecks_all_three_original_dispatches_and_rolls_back_interrupted_evidence() {
    for change in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-a'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
        "UPDATE sessions SET native_session_ref='moved' WHERE dispatch_id='dispatch-c'",
    ] {
        let f = earlier_returns(2);
        {
            let s = f.d.owner.store_guard().unwrap();
            s.conn.execute_batch("SAVEPOINT probe_staggered").unwrap();
            s.conn.execute_batch(change).unwrap();
            assert_eq!(s.conn.changes(), 1, "{change}");
            s.conn
                .execute_batch("ROLLBACK TO probe_staggered; RELEASE probe_staggered")
                .unwrap();
        }
        let before = status(&f.d);
        let op = approve_last(&f, 200, 3, 1);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER interrupt_staggered AFTER INSERT ON audit_log
             WHEN NEW.policy='budget.restricted.renewal.v1'
             BEGIN {change}; END;"
            ))
            .unwrap();
        assert!(renewal(&f.d, op.clone()).is_err(), "{change}");
        assert_eq!(status(&f.d), before);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch("DROP TRIGGER interrupt_staggered")
            .unwrap();
        assert!(renewal(&f.d, op).is_err());
        assert!(renewal(&f.d, approve_last(&f, 200, 3, 1)).is_ok());
    }
}
