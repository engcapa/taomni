//! Only one account remains absent after B left and rejoined twice.
//! Every continuation and every previous charge uses the signed fixtures.
use super::*;

fn twice(paid: bool, count: usize) -> Joint {
    let mut f = if paid {
        let mut initial = with_payers(true, count);
        for payer in &initial.payers[2..] {
            payer.settle(&initial.d, 15, false);
        }
        initial.advance_members(false);
        reduced_from(initial)
    } else {
        mixed(count)
    };
    close(
        &mut f,
        400,
        1,
        &[10],
        Step::Return(Readmission::Group, &[1]),
    );
    f.payers[1].settle_payment(&f.d, 13, 4, 2);
    close(&mut f, 500, 2, &[10, 13], Step::Paid);
    close(&mut f, 600, 2, &[10], Step::Leave(Retirement::Inactive));
    close(
        &mut f,
        700,
        1,
        &[10],
        Step::Return(Readmission::Single(Retirement::Inactive), &[1]),
    );
    f.payers[1].settle_payment(&f.d, 13, 7, 3);
    f
}

fn ask(f: &Joint, amount: u128, depth: usize) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("readmitGroup");
    op["previousAccounts"] = json!(f.payers.len() - 1);
    op["repeatedPeriods"] = json!(depth);
    op
}

fn accepted(f: &Joint, amount: u128, depth: usize) -> Value {
    let view = inspect(&f.d, ask(f, amount, depth)).unwrap();
    let mut op = confirm(&view);
    op["previousAccounts"] = json!(f.payers.len() - 1);
    op["readmittedAccounts"] = json!([f.payers.last().unwrap().alias()]);
    op["repeatedPeriods"] = json!(depth);
    op
}

#[test]
fn r2786_repeated_returns_restore_the_last_payer_only_up_to_their_own_remainder() {
    // A paid 70, B paid 39 across three contributions. C either paid
    // 15 before leaving or retained an untouched personal policy.
    for (paid, maximum, spent, kind) in [
        (true, 626, "124", "readmitInactive"),
        (false, 641, "109", "readmit"),
    ] {
        let f = twice(paid, 3);
        let before = status(&f.d);
        assert!(inspect(&f.d, ask(&f, maximum + 1, 5)).is_err());
        let op = accepted(&f, maximum, 5);
        let rows = op["consents"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2]["type"], kind);
        let original = &rows[2]["original"];
        assert_eq!(original["accountAlias"], f.payers[2].alias());
        assert_eq!(original["limitNano"], "250");
        if paid {
            assert_eq!(
                original["earlier"],
                json!({"settledNano":"15","remainingNano":"235","turns":1,"periods":1})
            );
        } else {
            assert!(original.get("earlier").is_none());
        }
        let b = f.payers[1].alias();
        assert_eq!(
            original["reduction"],
            json!({
                "stepsBack":5,"closedAtMs":300,"approvedAtMs":301,
                "periods":[
                    {"closedAtMs":700,"approvedAtMs":701,"before":1,"after":2,
                     "rejoined":[{"accountAlias":b,"leftStepsBack":2}]},
                    {"closedAtMs":600,"approvedAtMs":601,"before":2,"after":1},
                    {"closedAtMs":500,"approvedAtMs":501,"before":2,"after":2},
                    {"closedAtMs":400,"approvedAtMs":401,"before":1,"after":2,
                     "rejoined":[{"accountAlias":b,"leftStepsBack":5}]},
                    {"closedAtMs":300,"approvedAtMs":301,"before":3,"after":1}
                ]
            })
        );
        assert_eq!(status(&f.d), before);
        let receipt = renewal(&f.d, op.clone()).unwrap();
        assert_eq!(receipt["budget"]["limitNano"], maximum.to_string());
        assert_eq!(receipt["budget"]["historicalSettledNano"], spent);
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 3);
        assert_eq!(receipt["repeatedPeriods"], 5);
        assert_eq!(receipt["readmittedAccounts"], op["readmittedAccounts"]);
        assert_eq!(receipt["consents"], op["consents"]);
        assert!(receipt.get("groupReview").is_none());
        assert!(receipt.get("readmittedAccount").is_none());
        assert!(renewal(&f.d, op).is_err());
    }
}

#[test]
fn r2786_a_fresh_decision_after_a_subset_restores_up_to_the_seventh_payer() {
    let cases: [(usize, &'static [usize], u128); 2] = [(4, &[2], 177), (7, &[2, 3, 4, 5], 267)];
    for (count, returning, historical) in cases {
        let mut f = twice(true, count);
        close(
            &mut f,
            800,
            2,
            &[10, 13],
            Step::Return(Readmission::Repeated(5), returning),
        );
        f.payers[1].settle_payment(&f.d, 13, 8, 4);
        for &index in returning {
            f.payers[index].settle_payment(&f.d, 15, 8, 2);
        }
        // A paid 80 and B paid 52. Each previously restored member
        // paid 30 across two periods. The last member paid only 15.
        let maximum = 250 * count as u128 - historical;
        assert!(inspect(&f.d, ask(&f, maximum + 1, 6)).is_err());
        let op = accepted(&f, maximum, 6);
        let row = &op["consents"][count - 1]["original"];
        assert_eq!(row["earlier"]["remainingNano"], "235");
        assert_eq!(row["reduction"]["stepsBack"], 6);
        assert_eq!(
            row["reduction"]["periods"][0]["rejoined"]
                .as_array()
                .unwrap()
                .len(),
            returning.len()
        );
        let receipt = renewal(&f.d, op).unwrap();
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            historical.to_string()
        );
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], count);
        assert_eq!(
            receipt["readmittedAccounts"],
            json!([f.payers[count - 1].alias()])
        );
        assert!(receipt.get("groupReview").is_none());
    }
}

#[test]
fn r2787_last_payer_cannot_reuse_a_different_interval_identity_or_consent() {
    let f = twice(true, 3);
    let before = status(&f.d);
    for wrong in [4, 6] {
        assert!(inspect(&f.d, ask(&f, 200, wrong)).is_err());
    }
    for key in [
        "remainingPeriods",
        "staggeredPeriods",
        "singleGapPeriods",
        "rejoinedPeriods",
        "absentPeriods",
        "reviewedPeriods",
    ] {
        let mut op = ask(&f, 200, 5);
        op[key] = json!(5);
        assert!(inspect(&f.d, op.clone()).is_err(), "{key}");
        op.as_object_mut().unwrap().remove("repeatedPeriods");
        assert!(inspect(&f.d, op).is_err(), "{key}");
    }
    for i in 0..7 {
        let mut op = accepted(&f, 200, 5);
        match i {
            0 => {
                op["consents"][2]["original"]["reduction"]["periods"][3]["rejoined"][0]["accountAlias"] =
                    json!(f.payers[0].alias())
            }
            1 => {
                op["consents"][2]["original"]["reduction"]["periods"][2]["approvedAtMs"] =
                    json!(502)
            }
            2 => op["repeatedPeriods"] = json!(4),
            3 => op["readmittedAccounts"] = json!([f.payers[1].alias()]),
            4 => op["groupReview"] = json!(REDUCED),
            5 => {
                op["consents"].as_array_mut().unwrap().remove(0);
            }
            _ => {
                op.as_object_mut().unwrap().remove("repeatedPeriods");
            }
        }
        assert!(renewal(&f.d, op).is_err(), "{i}");
        assert_eq!(status(&f.d), before);
    }
    assert!(renewal(&f.d, accepted(&f, 200, 5)).is_ok());
}

#[test]
fn r2787_last_return_rechecks_all_dispatch_pins_inside_the_write_transaction() {
    let f = twice(false, 3);
    let before = status(&f.d);
    for dispatch in ["dispatch-a", "dispatch-b", "dispatch-c"] {
        let op = accepted(&f, 200, 5);
        {
            let s = f.d.owner.store_guard().unwrap();
            let count: i64 = s
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM dispatch_billing_pins WHERE dispatch_id=?1",
                    [dispatch],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1);
            s.conn
                .execute_batch(&format!(
                    "CREATE TRIGGER interrupt_last_repeated AFTER INSERT ON audit_log
                 WHEN NEW.policy='budget.restricted.renewal.v1'
                 BEGIN DELETE FROM dispatch_billing_pins WHERE dispatch_id='{dispatch}'; END;"
                ))
                .unwrap();
        }
        assert!(renewal(&f.d, op.clone()).is_err(), "{dispatch}");
        assert_eq!(status(&f.d), before);
        f.d.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch("DROP TRIGGER interrupt_last_repeated")
            .unwrap();
        assert!(renewal(&f.d, op).is_err());
    }
    assert!(renewal(&f.d, accepted(&f, 200, 5)).is_ok());
}
