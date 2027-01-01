//! Compare a strict series with an explicit interval that includes the
//! unchanged A/B/C approval before the B/C departure.
use super::*;

fn periods(f: &Joint, limit: u128) -> Value {
    let mut op = group(f, limit);
    op["reviewedPeriods"] = json!(2);
    op
}

fn authorized(f: &Joint, amount: u128) -> Value {
    let preview = inspect(&f.d, periods(f, amount)).unwrap();
    let mut op = confirm(&preview);
    op["readmittedAccounts"] = json!(aliases(f));
    op["reviewedPeriods"] = json!(2);
    op
}

fn history(count: usize) -> Value {
    json!([
        {"closedAtMs":300, "approvedAtMs":301, "before":count, "after":1},
        {"closedAtMs":200, "approvedAtMs":201, "before":count, "after":count}
    ])
}

#[test]
fn r1356_every_member_binds_the_unchanged_approval_and_actual_exit() {
    let f = mixed(3);
    let before = status(&f.d);
    assert!(inspect(&f.d, periods(&f, 708)).is_err());
    let op = authorized(&f, 707);
    assert_eq!(op["consents"].as_array().unwrap().len(), 3);
    for row in &op["consents"].as_array().unwrap()[1..] {
        assert_eq!(
            row["original"]["reduction"],
            json!({
                "stepsBack":1, "closedAtMs":300, "approvedAtMs":301, "periods":history(3)
            })
        );
    }
    assert_eq!(status(&f.d), before);
    let receipt = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(receipt["reviewedPeriods"], 2);
    assert!(receipt.get("reductions").is_none());
    assert_eq!(receipt["consents"], op["consents"]);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "43");
    assert_eq!(receipt["budget"]["limitNano"], "707");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 3);
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1356_strict_and_unchanged_histories_cannot_select_one_another() {
    let f = mixed(3);
    let before = status(&f.d);
    assert!(inspect(&f.d, series(&f, 200)).is_err());
    let mut both = periods(&f, 200);
    both["reductions"] = json!(2);
    assert!(inspect(&f.d, both).is_err());
    let mut longer = periods(&f, 200);
    longer["reviewedPeriods"] = json!(3);
    assert!(inspect(&f.d, longer).is_err());
    assert!(inspect(&f.d, periods(&f, 200)).is_ok());
    assert_eq!(status(&f.d), before);
    let f = staggered(3);
    assert!(inspect(&f.d, periods(&f, 200)).is_err());
    assert!(inspect(&f.d, series(&f, 200)).is_ok());
}

#[test]
fn r1356_null_fractional_or_cross_mode_interval_is_not_an_explicit_choice() {
    let f = mixed(3);
    for (mode, count) in [
        ("readmitGroup", json!(null)),
        ("readmitGroup", json!(1)),
        ("readmitGroup", json!(13)),
        ("readmitGroup", json!("2")),
        ("readmitGroup", json!(2.5)),
        ("readmitInactive", json!(2)),
        ("readmitUnused", json!(2)),
        ("recheckGroup", json!(2)),
    ] {
        let mut op = group(&f, 200);
        op["type"] = json!(mode);
        op["reviewedPeriods"] = count;
        let parsed = serde_json::from_value::<
            crate::orchestration::billing_receipts::entitlement::Request,
        >(
            json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":op}}),
        );
        assert!(parsed.is_err());
    }
}

#[test]
fn r1356_same_exit_different_review_cannot_substitute_old_consent() {
    let f = mixed(3);
    let immediate = approve_group(&f, 457);
    assert!(
        immediate["consents"][1]["original"]
            .get("reduction")
            .is_none()
    );
    let exact = authorized(&f, 457);
    assert_ne!(immediate["review"], exact["review"]);
    assert_ne!(
        immediate["consents"][1]["original"]["sourceReview"],
        exact["consents"][1]["original"]["sourceReview"]
    );
    let before = status(&f.d);
    for mutation in 0..8 {
        let mut wrong = exact.clone();
        match mutation {
            0 => {
                wrong.as_object_mut().unwrap().remove("reviewedPeriods");
            }
            1 => wrong["reviewedPeriods"] = json!(3),
            2 => wrong["reductions"] = json!(2),
            3 => wrong["consents"][1] = immediate["consents"][1].clone(),
            4 => wrong["consents"][2]["original"]["reduction"]["periods"][1]["before"] = json!(4),
            5 => {
                wrong["consents"][1]["original"]["reduction"]["periods"][1]["approvedAtMs"] =
                    json!(250)
            }
            6 => wrong["consents"][2]["original"]["reduction"]["stepsBack"] = json!(2),
            _ => {
                wrong["consents"][1]["original"]["reduction"]
                    .as_object_mut()
                    .unwrap()
                    .remove("periods");
            }
        }
        // The older approval did not reduce the number of payers.
        if mutation == 6 {
            malformed_renewal(wrong);
        } else {
            assert!(renewal(&f.d, wrong).is_err(), "{mutation}");
        }
        assert_eq!(status(&f.d), before);
    }
    assert_eq!(renewal(&f.d, exact).unwrap()["reviewedPeriods"], 2);
}

#[test]
fn r1356_a_subset_cannot_borrow_the_unchanged_members_balance() {
    let f = mixed(3);
    let full = authorized(&f, 458);
    let paid = f.payers[1].alias();
    assert!(renewal(&f.d, request(&full, json!([paid]))).is_err());

    let f = mixed(3);
    let full = authorized(&f, 457);
    let op = subset(&f, &full, &[f.payers[1].alias()]);
    assert_eq!(
        op["consents"][1]["original"]["reduction"]["periods"],
        history(3)
    );
    assert_eq!(
        op["consents"][1]["original"]["earlier"]["remainingNano"],
        "237"
    );
    let receipt = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(receipt["reviewedPeriods"], 2);
    assert_eq!(receipt["groupReview"], full["review"]);
    assert_eq!(receipt["readmittedAccounts"], op["readmittedAccounts"]);
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
    assert_eq!(receipt["budget"]["limitNano"], "457");
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1356_missing_audits_and_changed_boundaries_in_unchanged_groups_stop_the_commit() {
    for sql in [
        "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=103",
        "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=201",
        "UPDATE budget_cycle_rollovers SET previous_limit_nano='199' WHERE previous_reset_at_ms=200",
        "UPDATE budget_cycle_rollovers SET renewed_by='another' WHERE previous_reset_at_ms=102",
    ] {
        let f = mixed(3);
        let op = authorized(&f, 707);
        let before = status(&f.d);
        damage_history(&f.d.owner.store_guard().unwrap().conn, sql);
        assert!(renewal(&f.d, op).is_err(), "{sql}");
        assert_eq!(status(&f.d)["resetAtMs"], before["resetAtMs"]);
    }
}

#[test]
fn r1356_six_departures_still_fit_after_retaining_seven_distinct_personal_limits() {
    let f = mixed(7);
    assert!(inspect(&f.d, periods(&f, 1708)).is_err());
    let op = authorized(&f, 1707);
    assert_eq!(op["consents"].as_array().unwrap().len(), 7);
    assert_eq!(
        op["consents"][6]["original"]["reduction"]["periods"],
        history(7)
    );
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 7);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "43");
}
