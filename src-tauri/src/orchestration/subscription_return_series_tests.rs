//! A and B pay the first close. C and any subsequent accounts leave then.
//! Only A pays the second close, which removes B, and the third close.
use super::*;

#[path = "subscription_return_period_tests.rs"]
mod periods;

pub(super) fn staggered(count: usize) -> Joint {
    let mut f = fund_first_pair(count, false);
    let absent = f.payers.split_off(2);
    let mut f = reduced_from(f);
    f.payers.extend(absent);
    f
}

fn series(f: &Joint, limit: u128) -> Value {
    let mut op = group(f, limit);
    op["reductions"] = json!(2);
    op
}

fn approve(f: &Joint, limit: u128) -> Value {
    let preview = inspect(&f.d, series(f, limit)).unwrap();
    let mut op = confirm(&preview);
    op["readmittedAccounts"] = json!(aliases(f));
    op["reductions"] = json!(2);
    op
}

#[test]
fn r1306_two_distinct_reductions_keep_their_own_dates_and_the_last_paid_close() {
    let f = staggered(3);
    let before = status(&f.d);
    assert!(inspect(&f.d, series(&f, 708)).is_err());
    let op = approve(&f, 707);
    let members = op["consents"].as_array().unwrap();
    assert_eq!(members.len(), 3);
    assert_eq!(members[0]["remainingNano"], "220");
    for row in &members[1..] {
        let original = &row["original"];
        if original["accountAlias"] == f.payers[1].alias() {
            assert_eq!(row["type"], "readmitInactive");
            assert_eq!(original["earlier"]["remainingNano"], "237");
            assert_eq!(
                original["reduction"],
                json!({"stepsBack":1,"closedAtMs":300,"approvedAtMs":301})
            );
        } else {
            assert_eq!(row["type"], "readmit");
            assert_eq!(original["accountAlias"], f.payers[2].alias());
            assert!(original.get("earlier").is_none());
            assert_eq!(
                original["reduction"],
                json!({"stepsBack":2,"closedAtMs":200,"approvedAtMs":201})
            );
        }
    }
    assert_eq!(status(&f.d), before);
    let applied = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(applied["reductions"], 2);
    assert_eq!(applied["consents"], op["consents"]);
    assert_eq!(applied["readmittedAccounts"], json!(aliases(&f)));
    assert_eq!(applied["budget"]["restrictedFunding"]["accounts"], 3);
    assert_eq!(applied["budget"]["historicalSettledNano"], "43");
    assert_eq!(applied["budget"]["limitNano"], "707");
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1306_only_the_requested_number_of_strictly_decreasing_groups_can_supply_candidates() {
    let f = staggered(3);
    let before = status(&f.d);
    assert!(inspect(&f.d, group(&f, 200)).is_err());
    let mut too_old = series(&f, 200);
    too_old["reductions"] = json!(3);
    assert!(inspect(&f.d, too_old).is_err());
    let mut wrong = series(&f, 200);
    wrong["previousAccounts"] = json!(6);
    assert!(renewal(&f.d, wrong).is_err());
    assert_eq!(status(&f.d), before);
    let same_size = mixed(3);
    assert!(inspect(&same_size.d, series(&same_size, 200)).is_err());
}

#[test]
fn r1306_explicit_nulls_invalid_depth_and_other_modes_do_not_enable_historical_members() {
    let f = staggered(3);
    for (mode, value) in [
        ("readmitGroup", json!(null)),
        ("readmitGroup", json!(0)),
        ("readmitGroup", json!(1)),
        ("readmitGroup", json!(7)),
        ("readmitGroup", json!("2")),
        ("readmitGroup", json!(2.5)),
        ("readmitInactive", json!(2)),
        ("readmitUnused", json!(2)),
        ("recheckGroup", json!(2)),
    ] {
        let mut op = group(&f, 200);
        op["type"] = json!(mode);
        op["reductions"] = value;
        let parsed = serde_json::from_value::<
            crate::orchestration::billing_receipts::entitlement::Request,
        >(
            json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":op}}),
        );
        assert!(parsed.is_err());
    }
}

#[test]
fn r1306_an_owner_cannot_change_the_reviewed_number_of_reductions_or_swap_the_dates() {
    let f = staggered(3);
    let before = status(&f.d);
    let exact = approve(&f, 707);
    for n in 0..6 {
        let mut wrong = exact.clone();
        match n {
            0 => {
                wrong.as_object_mut().unwrap().remove("reductions");
            }
            1 => wrong["reductions"] = json!(3),
            2 => {
                wrong["consents"][1]["original"]["reduction"] =
                    exact["consents"][2]["original"]["reduction"].clone()
            }
            3 => wrong["consents"][2]["original"]["reduction"]["approvedAtMs"] = json!(199),
            4 => {
                wrong["consents"][2]["original"]
                    .as_object_mut()
                    .unwrap()
                    .remove("reduction");
            }
            _ => wrong["consents"][1]["original"]["reduction"]["stepsBack"] = json!(3),
        }
        // An approval before the close cannot be decoded.
        if n == 3 {
            malformed_renewal(wrong);
        } else {
            assert!(renewal(&f.d, wrong).is_err(), "mutation {n}");
        }
        assert_eq!(status(&f.d), before);
    }
    assert_eq!(renewal(&f.d, exact).unwrap()["status"], "applied");
}

#[test]
fn r1306_selection_can_keep_only_an_older_account_without_reinstating_the_more_recent_one() {
    let f = staggered(3);
    let full = approve(&f, 470);
    let chosen = f.payers[2].alias();
    let op = subset(&f, &full, std::slice::from_ref(&chosen));
    assert_eq!(op["consents"][1]["original"]["reduction"]["stepsBack"], 2);
    let applied = renewal(&f.d, op).unwrap();
    assert_eq!(applied["reductions"], 2);
    assert_eq!(applied["groupReview"], full["review"]);
    assert_eq!(applied["readmittedAccounts"], json!([chosen]));
    assert_eq!(applied["budget"]["restrictedFunding"]["accounts"], 2);
    let mut s = f.d.owner.store_guard().unwrap();
    for (index, amount, allowed) in [(1, 1, false), (2, 250, true)] {
        let p = &f.payers[index];
        assert_eq!(
            reserve(
                &mut s,
                &f.d.scope,
                &p.scope(&f.d.run),
                &format!("later-{index}"),
                p.identity.clone(),
                &"a".repeat(64),
                amount
            )
            .is_ok(),
            allowed
        );
    }
}

#[test]
fn r1306_missing_earlier_audits_and_mutated_intermediate_records_stop_the_write() {
    for sql in [
        "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=103",
        "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=201",
        "UPDATE budget_cycle_rollovers SET previous_limit_nano='199' WHERE previous_reset_at_ms=200",
        "UPDATE budget_cycle_rollovers SET renewed_by='another' WHERE previous_reset_at_ms=102",
    ] {
        let f = staggered(3);
        let op = approve(&f, 707);
        let before = status(&f.d);
        damage_history(&f.d.owner.store_guard().unwrap().conn, sql);
        assert!(renewal(&f.d, op).is_err(), "{sql}");
        assert_eq!(status(&f.d)["resetAtMs"], before["resetAtMs"]);
    }
}

#[test]
fn r1306_altering_an_older_unselected_member_during_commit_rolls_back_the_entire_grant() {
    let f = staggered(3);
    let before = status(&f.d);
    let full = approve(&f, 457);
    let op = subset(&f, &full, &[f.payers[1].alias()]);
    f.d.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER remove_earlier AFTER INSERT ON audit_log WHEN NEW.policy='budget.restricted.renewal.v1'
        BEGIN DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1' AND created_at=103; END;"
    ).unwrap();
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
    let s = f.d.owner.store_guard().unwrap();
    assert_eq!(
        s.conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE policy=?1",
                [DECISION],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
}

#[test]
fn r1306_two_reductions_with_six_departures_remain_bounded_by_the_seven_original_policies() {
    let f = staggered(7);
    let op = approve(&f, 1707);
    let rows = op["consents"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert_eq!(
        rows.iter()
            .filter(|r| r["original"]["reduction"]["stepsBack"] == 2)
            .count(),
        5
    );
    let applied = renewal(&f.d, op).unwrap();
    assert_eq!(applied["readmittedAccounts"], json!(aliases(&f)));
    assert_eq!(applied["budget"]["restrictedFunding"]["accounts"], 7);
}
