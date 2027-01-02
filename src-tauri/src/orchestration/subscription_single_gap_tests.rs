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

fn replacement_roster(depth: usize) -> Joint {
    let mut f = fund_first_pair(3, false);
    f.review = NEXT;
    f.payers[1].settle_period(&f.d, 13, 2);
    for period in 3..=depth + 1 {
        close(&mut f, 100 * period as i64, 2, &[10, 13], Step::Paid);
        f.payers[1].settle_period(&f.d, 13, period);
    }
    f
}

fn ask_replacement(f: &Joint, depth: usize, kind: &str, amount: u128) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("replacePayer");
    op["readmit"] = json!(kind);
    op["replacementGapPeriods"] = json!(depth);
    op["exitingAccounts"] = json!([f.payers[1].alias()]);
    op
}

fn approve_replacement(f: &Joint, depth: usize, kind: &str, amount: u128) -> Value {
    let offer = inspect(&f.d, ask_replacement(f, depth, kind, amount)).unwrap();
    let mut op = confirm(&offer);
    op["previousAccounts"] = json!(2);
    op["exitingAccounts"] = offer["exitingAccounts"].clone();
    op["readmittedAccount"] = json!(f.payers[2].alias());
    op["replacementGapPeriods"] = json!(depth);
    op
}

#[test]
fn r2266_replace_after_unchanged_closes_without_transferring_the_departing_balance() {
    for depth in [2, 12] {
        let f = replacement_roster(depth);
        let before = status(&f.d);
        // A paid 10 in each period, C retains an untouched 250. B leaves.
        let limit = 500 - 10 * (depth + 1) as u128;
        assert!(inspect(&f.d, ask_replacement(&f, depth, "unused", limit + 1)).is_err());
        let op = approve_replacement(&f, depth, "unused", limit);
        let candidate = &op["consents"][2];
        assert_eq!(candidate["type"], "readmit");
        assert_eq!(candidate["original"]["accountAlias"], f.payers[2].alias());
        assert_eq!(candidate["original"]["reduction"]["stepsBack"], depth);
        assert_eq!(candidate["original"]["reduction"]["closedAtMs"], 200);
        assert_eq!(status(&f.d), before);
        let receipt = renewal(&f.d, op.clone()).unwrap();
        assert_eq!(receipt["replacementGapPeriods"], depth);
        assert_eq!(receipt["readmittedAccount"], f.payers[2].alias());
        assert_eq!(receipt["exitingAccounts"], json!([f.payers[1].alias()]));
        assert!(receipt.get("readmittedAccounts").is_none());
        assert!(receipt.get("singleGapPeriods").is_none());
        assert_eq!(receipt["consents"], op["consents"]);
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
        assert_eq!(receipt["budget"]["limitNano"], limit.to_string());
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            (23 * (depth + 1)).to_string()
        );
        assert!(renewal(&f.d, op).is_err());
    }
}

#[test]
fn r2267_replacement_keeps_the_original_paid_close_and_rechecks_each_remaining_limit() {
    let mut f = with_payers(true, 3);
    f.payers[2].settle(&f.d, 15, false);
    f.advance_members(true);
    close(&mut f, 300, 3, &[10, 13], Step::Leave(Retirement::Inactive));
    f.payers[1].settle_period(&f.d, 13, 3);
    close(&mut f, 400, 2, &[10, 13], Step::Paid);
    f.payers[1].settle_period(&f.d, 13, 4);
    // A paid 40 and C paid 15. B's 52 stays in the historical total.
    assert!(inspect(&f.d, ask_replacement(&f, 2, "unused", 445)).is_err());
    assert!(inspect(&f.d, ask_replacement(&f, 2, "inactive", 446)).is_err());
    let op = approve_replacement(&f, 2, "inactive", 445);
    let proof = &op["consents"][2]["original"];
    assert_eq!(proof["earlier"]["settledNano"], "15");
    assert_eq!(proof["earlier"]["remainingNano"], "235");
    assert_eq!(proof["reduction"]["periods"][1]["closedAtMs"], 300);
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["limitNano"], "445");
    assert_eq!(receipt["budget"]["historicalSettledNano"], "107");
    let mut store = f.d.owner.store_guard().unwrap();
    for (index, amount) in [(0, 210u128), (1, 0), (2, 235)] {
        let payer = &f.payers[index];
        let cap = payer.scope(&f.d.run);
        assert!(
            reserve(
                &mut store,
                &f.d.scope,
                &cap,
                &format!("above-{index}"),
                payer.identity.clone(),
                &"a".repeat(64),
                amount + 1
            )
            .is_err()
        );
        if amount > 0 {
            reserve(
                &mut store,
                &f.d.scope,
                &cap,
                &format!("approved-{index}"),
                payer.identity.clone(),
                &"a".repeat(64),
                amount,
            )
            .unwrap();
        }
    }
    assert_eq!(
        store.query_budget_status(&f.d.scope).unwrap().reserved_nano,
        "445"
    );
}

#[test]
fn r2268_replacement_requires_its_own_span_kind_and_both_parties() {
    let f = replacement_roster(3);
    let before = status(&f.d);
    for depth in [Value::Null, json!(1), json!(13), json!("3"), json!(3.5)] {
        let mut request = ask_replacement(&f, 3, "unused", 100);
        request["replacementGapPeriods"] = depth;
        malformed_renewal(request);
    }
    for depth in [2, 4] {
        assert!(inspect(&f.d, ask_replacement(&f, depth, "unused", 100)).is_err());
    }
    let mut immediate = ask_replacement(&f, 3, "unused", 100);
    immediate
        .as_object_mut()
        .unwrap()
        .remove("replacementGapPeriods");
    assert!(inspect(&f.d, immediate).is_err());
    assert!(inspect(&f.d, ask_replacement(&f, 3, "inactive", 100)).is_err());
    let mut mixed = ask_gap(&f, 2, 3, 100);
    mixed["replacementGapPeriods"] = json!(3);
    malformed_renewal(mixed);
    let group = allow_gap(&f, 2, 3, 100);
    for variant in 0..8 {
        let mut op = approve_replacement(&f, 3, "unused", 100);
        assert_ne!(
            op["consents"][2]["original"]["sourceReview"],
            group["consents"][2]["original"]["sourceReview"]
        );
        match variant {
            0 => {
                op.as_object_mut().unwrap().remove("replacementGapPeriods");
            }
            1 => op["replacementGapPeriods"] = json!(2),
            2 => op["singleGapPeriods"] = json!(3),
            3 => op["exitingAccounts"] = json!([f.payers[0].alias()]),
            4 => op["readmittedAccount"] = json!(f.payers[1].alias()),
            5 => op["consents"][2] = group["consents"][2].clone(),
            6 => op["consents"][2]["original"]["reduction"]["periods"][1]["before"] = json!(3),
            _ => {
                // Preserve the chain, but change an intermediate approval by one millisecond.
                let period = &mut op["consents"][2]["original"]["reduction"]["periods"][1];
                let approved = period["approvedAtMs"].as_i64().unwrap();
                period["approvedAtMs"] = json!(approved + 1);
            }
        }
        if variant == 6 {
            // A discontinuous chain must fail decoding before it reaches the ledger.
            malformed_renewal(op);
        } else {
            assert!(renewal(&f.d, op).is_err(), "{variant}");
        }
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r2269_replacement_rechecks_identity_and_intermediate_approvals_inside_the_write() {
    for mutation in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-a'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "UPDATE sessions SET native_session_ref='changed' WHERE dispatch_id='dispatch-b'",
        // A direct rollover update would hit the database's immutable-row
        // trigger before the replacement code could recheck the approval.
        "UPDATE audit_log SET decision='rejected' WHERE policy='budget.restricted.renewal.v1' AND created_at=301",
    ] {
        let f = replacement_roster(3);
        let op = approve_replacement(&f, 3, "unused", 100);
        let before = status(&f.d);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER change_gap AFTER INSERT ON audit_log
             WHEN NEW.policy='budget.restricted.renewal.v1' BEGIN {mutation}; END;"
            ))
            .unwrap();
        assert!(renewal(&f.d, op).is_err(), "{mutation}");
        assert_eq!(status(&f.d), before);
    }
}
