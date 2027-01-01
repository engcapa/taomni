//! Adversarial requests, identity changes, cancellation and atomic rollback.
use super::*;

#[test]
fn r1486_active_returns_and_never_restored_reductions_keep_their_prior_modes() {
    let f = rejoined();
    let before = status(&f.d);
    assert!(inspect(&f.d, absent(&f, 300, 2, 3)).is_err());
    let old = ready_group(&f, 300, 2);
    assert!(
        old["consents"][2]["original"]["reduction"]["periods"][0]
            .get("pastReturns")
            .is_none()
    );
    let mut relabel = old.clone();
    relabel.as_object_mut().unwrap().remove("rejoinedPeriods");
    relabel["absentPeriods"] = json!(3);
    assert!(renewal(&f.d, relabel).is_err());
    assert_eq!(status(&f.d), before);
    let g = mixed(4);
    assert!(inspect(&g.d, absent(&g, 300, 1, 3)).is_err());
    let old = approve_group(&g, 300);
    assert!(renewal(&g.d, old).is_ok());
}

#[test]
fn r1486_old_group_depths_and_current_roster_substitutions_cannot_restore_a_departure() {
    let f = paid_again();
    let before = status(&f.d);
    assert!(inspect(&f.d, absent(&f, 300, 1, 3)).is_err());
    for key in [
        "reductions",
        "reviewedPeriods",
        "rejoinedPeriods",
        "repeatedPeriods",
    ] {
        let mut mix = absent(&f, 300, 1, 4);
        mix[key] = json!(4);
        assert!(renewal(&f.d, mix.clone()).is_err());
        mix.as_object_mut().unwrap().remove("absentPeriods");
        assert!(inspect(&f.d, mix).is_err());
    }
    for previous in [0, 2, 6, 7] {
        assert!(inspect(&f.d, absent(&f, 300, previous, 4)).is_err());
    }
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1486_depth_and_nullable_or_malformed_intervals_fail_at_the_wire() {
    let f = idle_again(4);
    let full = approve(&f, 300, 1, 3);
    for bad in [
        Value::Null,
        json!(2),
        json!(13),
        json!("3"),
        json!(3.1),
        json!(true),
    ] {
        for mut op in [absent(&f, 300, 1, 3), full.clone()] {
            op["absentPeriods"] = bad.clone();
            malformed_renewal(op);
        }
    }
    for n in 0..11 {
        let mut op = full.clone();
        let rows = &mut op["consents"][1]["original"]["reduction"]["periods"][1]["pastReturns"];
        match n {
            0 => *rows = Value::Null,
            1 => *rows = json!([]),
            2 => rows[0]["latestExit"] = Value::Null,
            3 => rows[0]["latestExit"] = json!(0),
            4 => rows[0]["latestExit"] = json!(5),
            5 => rows[0]["latestExit"] = json!("1"),
            6 => rows[0]["latestExit"] = json!(2),
            7 => rows[0]["leftStepsBack"] = json!(7),
            8 => rows[0]["leftStepsBack"] = json!(1),
            9 => rows[0]["unexpected"] = json!(true),
            _ => *rows = json!([rows[0], rows[0]]),
        }
        malformed_renewal(op);
    }
    assert!(renewal(&f.d, full).is_ok());
}

#[test]
fn r1486_each_alias_exit_pair_timestamp_and_historical_debit_is_bound() {
    let f = paid_again();
    let full = approve(&f, 300, 1, 4);
    let before = status(&f.d);
    for n in 0..15 {
        let mut op = full.clone();
        // Alias sort order is not an identity. B left most recently (step 1),
        // C and D left at step 4. Mutate each timestamp both on the bound
        // departure and on a different payer's otherwise valid timeline.
        let payer = match n {
            5 | 14 => 1,
            6 | 13 => 2,
            _ => 1 + n % 3,
        };
        let alias = f.payers[payer].alias();
        let row = op["consents"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["original"]["accountAlias"] == alias.as_str())
            .unwrap();
        let point = &mut row["original"]["reduction"];
        let periods = &mut point["periods"];
        match n {
            0 => periods[2]["pastReturns"][0]["accountAlias"] = json!(f.payers[0].alias()),
            1 => periods[2]["pastReturns"][0]["accountAlias"] = json!(f.payers[3].alias()),
            2 => periods[2]["pastReturns"][0]["leftStepsBack"] = json!(3),
            3 => periods[2]["pastReturns"][0]["latestExit"] = json!(2),
            4 => {
                periods[2]["pastReturns"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("latestExit");
            }
            5 | 13 => periods[0]["approvedAtMs"] = json!(602),
            6 | 14 => periods[3]["closedAtMs"] = json!(299),
            7 => periods[1]["after"] = json!(3),
            8 => point["stepsBack"] = json!(2),
            9 => {
                op.as_object_mut().unwrap().remove("absentPeriods");
            }
            10 => op["repeatedPeriods"] = json!(4),
            11 => op["absentPeriods"] = json!(5),
            _ => {
                let debit = op["consents"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|r| r["type"] == "readmitInactive")
                    .unwrap();
                debit["original"]["earlier"]["remainingNano"] = json!("237");
            }
        }
        if matches!(n, 2..=8) {
            // Malformed departure positions, missing exits, bound timestamps
            // and discontinuous rosters must fail before service execution.
            malformed_renewal(op);
        } else {
            // Well-formed substitutions must still reach the ledger checks.
            assert!(renewal(&f.d, op).is_err(), "{n}");
        }
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r1486_a_longer_window_even_with_identical_members_requires_a_fresh_review() {
    let f = idle_again(4);
    let shorter = approve(&f, 300, 1, 3);
    let mut longer = approve(&f, 300, 1, 4);
    assert_ne!(shorter["review"], longer["review"]);
    assert_ne!(
        shorter["consents"][1]["original"]["sourceReview"],
        longer["consents"][1]["original"]["sourceReview"]
    );
    let before = status(&f.d);
    longer["consents"][1] = shorter["consents"][1].clone();
    assert!(renewal(&f.d, longer).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1486_cancel_invalidates_parent_and_narrowed_approvals() {
    let f = idle_again(4);
    let full = approve(&f, 300, 1, 3);
    let pending = subset(&f, &full, &[f.payers[1].alias()]);
    let before = status(&f.d);
    let cancel = json!({"type":"cancel","ticket":full["ticket"]});
    assert_eq!(renewal(&f.d, cancel).unwrap()["status"], "cancelled");
    assert!(renewal(&f.d, pending).is_err());
    assert!(renewal(&f.d, full).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1486_revoking_the_first_departure_invalidates_every_subsequent_choice() {
    let f = idle_twice();
    let selected = subset(&f, &approve(&f, 300, 1, 5), &[f.payers[2].alias()]);
    let before = status(&f.d);
    f.d.owner.commit(|s| {
        assert_eq!(s.conn.execute("UPDATE audit_log SET decision='rejected' WHERE policy=?1 AND created_at=301",[DECISION]).unwrap(),1);
        Ok(())
    }).unwrap();
    assert!(renewal(&f.d, selected).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1486_omitted_account_identity_is_rechecked_before_a_subset_is_issued() {
    let f = paid_again();
    let full = approve(&f, 300, 1, 4);
    let before = status(&f.d);
    f.d.owner
        .commit(|s| {
            assert_eq!(
                s.conn
                    .execute(
                        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
                        []
                    )
                    .unwrap(),
                1
            );
            Ok(())
        })
        .unwrap();
    assert!(renewal(&f.d, request(&full, json!([f.payers[1].alias()]))).is_err());
    assert!(renewal(&f.d, full).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1486_an_omitted_policy_changed_by_a_trigger_rolls_back_the_entire_close() {
    let f = idle_again(4);
    let narrowed = subset(&f, &approve(&f, 300, 1, 3), &[f.payers[1].alias()]);
    let before = status(&f.d);
    f.d.owner.commit(|s| {
        s.conn.execute_batch(
            "CREATE TRIGGER change_omitted AFTER INSERT ON audit_log WHEN NEW.policy='budget.restricted.renewal.v1'
             BEGIN UPDATE budget_reservations SET warned_80=1 WHERE scope_key LIKE 'acct:verified-c|%' AND state='policy'; END;"
        ).unwrap();
        Ok(())
    }).unwrap();
    assert!(renewal(&f.d, narrowed).is_err());
    assert_eq!(status(&f.d), before);
}
