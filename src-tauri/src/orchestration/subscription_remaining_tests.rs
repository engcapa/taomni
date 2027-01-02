//! A joint departure is followed by a partial return. The last missing
//! original payer needs their own decision, keeping all earlier debits.
use super::*;

#[path = "subscription_joint_storage_tests.rs"]
mod joint_storage;
#[path = "subscription_remaining_charge_tests.rs"]
mod later_charge;

fn partial(paid: bool, active: usize) -> Joint {
    let mut f = if paid {
        let mut initial = with_payers(true, active + 1);
        for payer in &initial.payers[2..] {
            payer.settle(&initial.d, 15, false);
        }
        initial.advance_members(false);
        reduced_from(initial)
    } else {
        assert_eq!(active, 2);
        mixed(3)
    };
    let returning: &'static [usize] = match active {
        2 => &[1],
        6 => &[1, 2, 3, 4, 5],
        _ => unreachable!(),
    };
    close(
        &mut f,
        400,
        1,
        &[10],
        Step::Return(Readmission::Group, returning),
    );
    for &index in returning {
        f.payers[index].settle_payment(&f.d, if index == 1 { 13 } else { 15 }, 4, 2);
    }
    f
}

fn last(f: &Joint, amount: u128, depth: usize) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("readmitGroup");
    op["previousAccounts"] = json!(f.payers.len() - 1);
    op["remainingPeriods"] = json!(depth);
    op
}

fn accepted(f: &Joint, amount: u128, depth: usize) -> Value {
    let offer = inspect(&f.d, last(f, amount, depth)).unwrap();
    let mut op = confirm(&offer);
    op["previousAccounts"] = json!(f.payers.len() - 1);
    op["readmittedAccounts"] = json!([f.payers.last().unwrap().alias()]);
    op["remainingPeriods"] = json!(depth);
    op
}

#[test]
fn r2436_separate_last_return_keeps_prior_debits_and_needs_every_consent() {
    for (paid, maximum, historical, kind) in [
        (false, 684, "66", "readmit"),
        (true, 669, "81", "readmitInactive"),
    ] {
        let f = partial(paid, 2);
        let before = status(&f.d);
        // The existing group and single-departure modes must still refuse
        // a 3 -> 1 -> 2 history with only one account missing.
        assert!(inspect(&f.d, review(&f, 200, 2)).is_err());
        let mut single = last(&f, 200, 2);
        single.as_object_mut().unwrap().remove("remainingPeriods");
        single["singleGapPeriods"] = json!(2);
        assert!(inspect(&f.d, single).is_err());
        assert!(inspect(&f.d, last(&f, maximum + 1, 2)).is_err());
        let op = accepted(&f, maximum, 2);
        assert_eq!(op["consents"].as_array().unwrap().len(), 3);
        let row = &op["consents"][2];
        assert_eq!(row["type"], kind);
        assert_eq!(row["original"]["accountAlias"], f.payers[2].alias());
        assert_eq!(
            row["original"]["reduction"],
            json!({
                "stepsBack":2,"closedAtMs":300,"approvedAtMs":301,
                "periods":[
                    {"closedAtMs":400,"approvedAtMs":401,"before":1,"after":2,
                     "rejoined":[{"accountAlias":f.payers[1].alias(),"leftStepsBack":2}]},
                    {"closedAtMs":300,"approvedAtMs":301,"before":3,"after":1}
                ]
            })
        );
        assert_eq!(status(&f.d), before);
        let receipt = renewal(&f.d, op.clone()).unwrap();
        assert_eq!(receipt["remainingPeriods"], 2);
        assert!(receipt.get("rejoinedPeriods").is_none());
        assert_eq!(receipt["readmittedAccounts"], op["readmittedAccounts"]);
        assert_eq!(receipt["consents"], op["consents"]);
        assert_eq!(receipt["budget"]["historicalSettledNano"], historical);
        assert_eq!(receipt["budget"]["limitNano"], maximum.to_string());
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 3);
        assert!(renewal(&f.d, op).is_err());
    }
}

#[test]
fn r2436_five_prior_returns_leave_the_seventh_account_for_a_separate_decision() {
    let f = partial(true, 6);
    let op = accepted(&f, 200, 2);
    let history = &op["consents"][6]["original"]["reduction"]["periods"];
    assert_eq!(history[0]["rejoined"].as_array().unwrap().len(), 5);
    assert_eq!(history[1]["before"], 7);
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 7);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "201");
}

#[test]
fn r2437_last_return_must_name_the_original_group_and_exact_common_departure() {
    let mut f = partial(false, 2);
    close(&mut f, 500, 2, &[10, 13], Step::Paid);
    f.payers[1].settle_payment(&f.d, 13, 5, 3);
    let before = status(&f.d);
    for invalid in [Value::Null, json!(1), json!(13), json!("3"), json!(3.5)] {
        let mut op = last(&f, 200, 3);
        op["remainingPeriods"] = invalid;
        malformed_renewal(op);
    }
    for (key, value) in [
        ("remainingPeriods", json!(2)),
        ("remainingPeriods", json!(4)),
        ("previousAccounts", json!(1)),
        ("previousAccounts", json!(3)),
        ("previousFunding", json!(REDUCED)),
        ("singleGapPeriods", json!(3)),
        ("rejoinedPeriods", json!(3)),
        ("absentPeriods", json!(3)),
    ] {
        let mut op = last(&f, 200, 3);
        op[key] = value;
        assert!(inspect(&f.d, op).is_err(), "{key}");
    }
    let op = accepted(&f, 200, 3);
    for i in 0..7 {
        let mut wrong = op.clone();
        let steps = &mut wrong["consents"][2]["original"]["reduction"]["periods"];
        match i {
            0 => steps[1]["rejoined"][0]["accountAlias"] = json!(f.payers[0].alias()),
            1 => steps[1]["approvedAtMs"] = json!(402),
            2 => steps[2]["approvedAtMs"] = json!(400),
            3 => wrong["remainingPeriods"] = json!(2),
            4 => wrong["readmittedAccounts"] = json!([f.payers[1].alias()]),
            5 => wrong["previousFunding"] = json!(REDUCED),
            _ => {
                wrong.as_object_mut().unwrap().remove("remainingPeriods");
            }
        }
        if i == 2 {
            malformed_renewal(wrong);
        } else {
            assert!(renewal(&f.d, wrong).is_err(), "{i}");
        }
        assert_eq!(status(&f.d), before);
    }
    assert!(renewal(&f.d, accepted(&f, 200, 3)).is_ok());
    let other = rejoined();
    let mut two_missing = last(&other, 200, 2);
    two_missing["previousAccounts"] = json!(2);
    assert!(inspect(&other.d, two_missing).is_err());
    assert!(inspect(&other.d, review(&other, 200, 2)).is_ok());
}

#[test]
fn r2438_final_return_rechecks_original_current_and_remaining_dispatches_in_the_writer() {
    for mutation in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-a'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
        "UPDATE sessions SET native_session_ref='moved' WHERE dispatch_id='dispatch-b'",
    ] {
        let f = partial(false, 2);
        {
            let s = f.d.owner.store_guard().unwrap();
            s.conn.execute_batch("SAVEPOINT probe_remaining").unwrap();
            s.conn.execute_batch(mutation).unwrap();
            assert_eq!(s.conn.changes(), 1, "{mutation}");
            s.conn
                .execute_batch("ROLLBACK TO probe_remaining; RELEASE probe_remaining")
                .unwrap();
        }
        let before = status(&f.d);
        let op = accepted(&f, 200, 2);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER change_remaining AFTER INSERT ON audit_log
             WHEN NEW.policy='budget.restricted.renewal.v1'
             BEGIN {mutation}; END;"
            ))
            .unwrap();
        assert!(renewal(&f.d, op.clone()).is_err(), "{mutation}");
        assert_eq!(status(&f.d), before);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch("DROP TRIGGER change_remaining")
            .unwrap();
        assert!(renewal(&f.d, op).is_err());
        assert!(renewal(&f.d, accepted(&f, 200, 2)).is_ok());
    }
}

fn replacement_request(f: &Joint, amount: u128, paid: bool, depth: usize) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("replacePayer");
    op["previousAccounts"] = json!(f.payers.len() - 1);
    op["readmit"] = json!(if paid { "inactive" } else { "unused" });
    op["replacementRemainingPeriods"] = json!(depth);
    op["exitingAccounts"] = json!([f.payers[1].alias()]);
    op
}

fn approve_replacement(f: &Joint, amount: u128, paid: bool, depth: usize) -> Value {
    let view = inspect(&f.d, replacement_request(f, amount, paid, depth)).unwrap();
    let mut op = confirm(&view);
    op["previousAccounts"] = json!(f.payers.len() - 1);
    op["exitingAccounts"] = view["exitingAccounts"].clone();
    op["readmittedAccount"] = json!(f.payers.last().unwrap().alias());
    op["replacementRemainingPeriods"] = json!(depth);
    op
}

#[test]
fn r2871_replace_with_last_joint_departure_preserves_all_debits_and_caps_each_new_claim() {
    // A spent 40 and stays. B spent 26 across two visits and leaves.
    // C returns with either 235 or 250. None of B's 224 is transferable.
    for (paid, restored, historical, kind) in [
        (true, 235u128, "81", "readmitInactive"),
        (false, 250, "66", "readmit"),
    ] {
        let f = partial(paid, 2);
        let limit = 210 + restored;
        let before = status(&f.d);
        assert!(inspect(&f.d, replacement_request(&f, limit + 1, paid, 2)).is_err());
        assert!(inspect(&f.d, replacement_request(&f, limit, !paid, 2)).is_err());
        let op = approve_replacement(&f, limit, paid, 2);
        assert_eq!(status(&f.d), before);
        let consents = op["consents"].as_array().unwrap();
        assert_eq!(consents.len(), 3);
        let exit = consents.iter().find(|row| row["type"] == "leave").unwrap();
        assert_eq!(exit["accountAlias"], f.payers[1].alias());
        assert_eq!(exit["remainingNano"], "224");
        assert_eq!(consents[2]["type"], kind);
        let proof = &consents[2]["original"];
        assert_eq!(proof["accountAlias"], f.payers[2].alias());
        assert_eq!(
            proof["reduction"]["periods"][0]["rejoined"][0]["accountAlias"],
            f.payers[1].alias()
        );
        let result = renewal(&f.d, op.clone()).unwrap();
        assert_eq!(result["replacementRemainingPeriods"], 2);
        assert_eq!(result["exitingAccounts"], op["exitingAccounts"]);
        assert_eq!(result["readmittedAccount"], f.payers[2].alias());
        assert_eq!(result["consents"], op["consents"]);
        for field in [
            "replacementGapPeriods",
            "remainingPeriods",
            "readmittedAccounts",
            "groupReview",
        ] {
            assert!(result.get(field).is_none());
        }
        assert_eq!(result["budget"]["historicalSettledNano"], historical);
        assert_eq!(result["budget"]["limitNano"], limit.to_string());
        assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 2);
        assert_eq!(status(&f.d), result["budget"]);
        assert!(renewal(&f.d, op).is_err());
        let mut s = f.d.owner.store_guard().unwrap();
        for (index, amount) in [(0, 210), (1, 0), (2, restored)] {
            let payer = &f.payers[index];
            let cap = payer.scope(&f.d.run);
            let mut claim = |name: &str, nano| {
                reserve(
                    &mut s,
                    &f.d.scope,
                    &cap,
                    &format!("{name}-{index}"),
                    payer.identity.clone(),
                    &"a".repeat(64),
                    nano,
                )
            };
            assert!(claim("over", amount + 1).is_err());
            if amount > 0 {
                claim("own", amount).unwrap();
            }
        }
        assert_eq!(
            s.query_budget_status(&f.d.scope).unwrap().reserved_nano,
            limit.to_string()
        );
    }
}

#[test]
fn r2872_replace_last_requires_an_explicit_joint_interval_and_never_accepts_group_consent() {
    let f = partial(false, 2);
    let before = status(&f.d);
    let mut ordinary = replacement_request(&f, 100, false, 2);
    ordinary
        .as_object_mut()
        .unwrap()
        .remove("replacementRemainingPeriods");
    assert!(inspect(&f.d, ordinary.clone()).is_err());
    ordinary["replacementGapPeriods"] = json!(2);
    assert!(inspect(&f.d, ordinary.clone()).is_err());
    ordinary["replacementRemainingPeriods"] = json!(2);
    assert!(inspect(&f.d, ordinary).is_err());
    for bad in [Value::Null, json!(1), json!(13), json!("2"), json!(2.5)] {
        let mut request = replacement_request(&f, 100, false, 2);
        request["replacementRemainingPeriods"] = bad;
        malformed_renewal(request);
    }
    assert!(inspect(&f.d, replacement_request(&f, 100, false, 3)).is_err());
    let group = accepted(&f, 100, 2);
    for i in 0..8 {
        let mut op = approve_replacement(&f, 100, false, 2);
        assert_ne!(
            op["consents"][2]["original"]["sourceReview"],
            group["consents"][2]["original"]["sourceReview"]
        );
        match i {
            0 => {
                op.as_object_mut()
                    .unwrap()
                    .remove("replacementRemainingPeriods");
            }
            1 => op["replacementRemainingPeriods"] = json!(3),
            2 => op["replacementGapPeriods"] = json!(2),
            3 => op["remainingPeriods"] = json!(2),
            4 => op["exitingAccounts"] = json!([f.payers[0].alias()]),
            5 => op["readmittedAccount"] = json!(f.payers[1].alias()),
            6 => op["consents"][2] = group["consents"][2].clone(),
            _ => {
                op["consents"][2]["original"]["reduction"]["periods"][0]["approvedAtMs"] =
                    json!(402)
            }
        }
        assert!(renewal(&f.d, op).is_err(), "{i}");
        assert_eq!(status(&f.d), before);
    }
    let large = partial(true, 6);
    let receipt = renewal(&large.d, approve_replacement(&large, 100, true, 2)).unwrap();
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 6);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "201");
}

#[test]
fn r2873_recheck_exiting_retained_and_returning_dispatches_during_the_same_write() {
    for mutation in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-a'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
        "UPDATE audit_log SET decision='rejected' WHERE policy='budget.restricted.renewal.v1' AND created_at=301",
    ] {
        let f = partial(false, 2);
        let op = approve_replacement(&f, 100, false, 2);
        let before = status(&f.d);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER changed_joint AFTER INSERT ON audit_log
             WHEN NEW.policy='budget.restricted.renewal.v1' BEGIN {mutation}; END;"
            ))
            .unwrap();
        assert!(renewal(&f.d, op.clone()).is_err(), "{mutation}");
        assert_eq!(status(&f.d), before);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch("DROP TRIGGER changed_joint")
            .unwrap();
        assert!(renewal(&f.d, op).is_err());
        assert!(renewal(&f.d, approve_replacement(&f, 100, false, 2)).is_ok());
    }
}
