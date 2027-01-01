//! A sole member can return after a continuous absence, without granting
//! the broader group, replacement or past-return operations.
use super::*;

fn paid_gap() -> Joint {
    let mut f = reduced_from(inactive());
    close(&mut f, 400, 1, &[10], Step::Paid);
    close(&mut f, 500, 1, &[10], Step::Paid);
    f
}

fn ask_gap(f: &Joint, active: usize, depth: usize, limit: u128) -> Value {
    let mut op = f.ask(limit);
    op["type"] = json!("readmitGroup");
    op["previousAccounts"] = json!(active);
    op["singleGapPeriods"] = json!(depth);
    op
}

fn allow_gap(f: &Joint, active: usize, depth: usize, limit: u128) -> Value {
    let offer = inspect(&f.d, ask_gap(f, active, depth, limit)).unwrap();
    let mut op = confirm(&offer);
    if active > 1 {
        op["previousAccounts"] = json!(active);
    }
    op["readmittedAccounts"] = json!([f.payers[active].alias()]);
    op["singleGapPeriods"] = json!(depth);
    op
}

#[test]
fn r1991_one_former_payer_keeps_the_original_debit_through_unchanged_closes() {
    let f = paid_gap();
    let before = status(&f.d);
    assert!(inspect(&f.d, ask_gap(&f, 1, 3, 438)).is_err());
    let op = allow_gap(&f, 1, 3, 437);
    assert_eq!(status(&f.d), before);
    let row = &op["consents"][1];
    assert_eq!(row["type"], "readmitInactive");
    let proof = &row["original"];
    assert_eq!(proof["accountAlias"], f.payers[1].alias());
    assert_eq!(proof["earlier"]["remainingNano"], "237");
    assert_eq!(proof["earlier"]["settledNano"], "13");
    let point = &proof["reduction"];
    assert_eq!(point["stepsBack"], 3);
    assert_eq!(point["closedAtMs"], 300);
    let steps = point["periods"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    for (i, step) in steps.iter().enumerate() {
        assert_eq!(step["closedAtMs"], 500 - 100 * i);
        assert_eq!(step["before"], if i == 2 { 2 } else { 1 });
        assert_eq!(step["after"], 1);
    }
    for secret in ["verified-b", "dispatch-b", "proof-b", "session-b", "acct:"] {
        assert!(!proof.to_string().contains(secret));
    }
    let receipt = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(receipt["singleGapPeriods"], 3);
    assert_eq!(receipt["readmittedAccounts"], op["readmittedAccounts"]);
    assert!(receipt.get("readmittedAccount").is_none());
    assert_eq!(receipt["budget"]["historicalSettledNano"], "63");
    assert_eq!(receipt["budget"]["limitNano"], "437");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1992_never_used_policy_keeps_its_own_ceiling_across_two_to_twelve_approvals() {
    for depth in [2, 12] {
        let mut f = fund_first_pair(3, false);
        f.review = NEXT;
        f.payers[1].settle_period(&f.d, 13, 2);
        for period in 3..=depth + 1 {
            close(&mut f, 100 * period as i64, 2, &[10, 13], Step::Paid);
            f.payers[1].settle_period(&f.d, 13, period);
        }
        let paid = 23 * (depth + 1) as u128;
        let limit = 750 - paid;
        assert!(inspect(&f.d, ask_gap(&f, 2, depth, limit + 1)).is_err());
        let op = allow_gap(&f, 2, depth, limit);
        let row = &op["consents"][2];
        assert_eq!(row["type"], "readmit");
        let proof = &row["original"];
        assert_eq!(proof["accountAlias"], f.payers[2].alias());
        assert_eq!(proof["limitNano"], "250");
        assert!(proof.get("earlier").is_none());
        assert_eq!(proof["reduction"]["stepsBack"], depth);
        assert_eq!(proof["reduction"]["closedAtMs"], 200);
        let receipt = renewal(&f.d, op).unwrap();
        assert_eq!(receipt["singleGapPeriods"], depth);
        assert_eq!(receipt["budget"]["historicalSettledNano"], paid.to_string());
        assert_eq!(receipt["budget"]["limitNano"], limit.to_string());
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 3);
    }
}

#[test]
fn r1993_single_gap_rejects_other_dates_multiple_departures_and_substituted_consent() {
    let f = paid_gap();
    let before = status(&f.d);
    // Invalid wire depths are refused before an operation can be opened.
    for depth in [1, 13] {
        malformed_renewal(ask_gap(&f, 1, depth, 100));
    }
    for depth in [2, 4] {
        assert!(inspect(&f.d, ask_gap(&f, 1, depth, 100)).is_err());
    }
    for mode in [
        "reviewedPeriods",
        "rejoinedPeriods",
        "repeatedPeriods",
        "absentPeriods",
        "reductions",
    ] {
        let mut op = ask_gap(&f, 1, 3, 100);
        op[mode] = json!(3);
        assert!(inspect(&f.d, op.clone()).is_err());
        op.as_object_mut().unwrap().remove("singleGapPeriods");
        assert!(inspect(&f.d, op).is_err());
    }
    for variant in 0..7 {
        let mut op = allow_gap(&f, 1, 3, 100);
        match variant {
            0 => {
                op.as_object_mut().unwrap().remove("singleGapPeriods");
            }
            1 => op["singleGapPeriods"] = json!(2),
            2 => op["singleGapPeriods"] = Value::Null,
            3 => op["reviewedPeriods"] = json!(3),
            4 => op["readmittedAccounts"] = json!([f.payers[0].alias()]),
            5 => {
                op["consents"][1]["original"]["reduction"]["periods"][1]["approvedAtMs"] =
                    json!(402)
            }
            _ => op["consents"][1]["original"]["earlier"]["remainingNano"] = json!("250"),
        }
        if variant == 2 {
            malformed_renewal(op);
        } else {
            assert!(renewal(&f.d, op).is_err());
        }
        assert_eq!(status(&f.d), before);
    }
    let mut multiple = mixed(3);
    close(&mut multiple, 400, 1, &[10], Step::Paid);
    assert!(inspect(&multiple.d, ask_gap(&multiple, 1, 2, 100)).is_err());
}
