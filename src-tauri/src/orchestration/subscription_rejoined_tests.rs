//! A and B contribute to the first close. B, C and D leave after
//! the next period. B alone is approved to return and pays again.
use super::*;

#[path = "subscription_absent_returns_tests.rs"]
mod absent;
#[path = "subscription_repeated_tests.rs"]
mod repeated;
use crate::orchestration::budget_cycles::restricted::Readmission;

const RESTORED: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

fn rejoined() -> Joint {
    let mut f = mixed(4);
    let d = &f.d;
    let a = &f.payers[0];
    let b = &f.payers[1];
    d.owner
        .commit(|s| {
            let prior = OriginalFunding::load(s, &d.scope, 400, REDUCED, 1, 401)?;
            let baseline = prior.payer(&a.identity)?;
            let cap = a.scope(&d.run);
            let operation: String = s
                .conn
                .query_row(
                    "SELECT json_extract(value_json,'$.operation') FROM settings WHERE key=?1",
                    [budget_scope::personal_limit(&cap)],
                    |row| row.get(0),
                )
                .unwrap();
            let mut paid = Member::bind(s, &a.identity, &d.run, a.reset(), "250", &operation)?;
            let turns = [((a.dispatch.clone(), "turn-3".into()), 10)]
                .into_iter()
                .collect();
            paid.attach_paid(s, &cap, &d.scope, 400, &turns, Some(&baseline), 101, 401)?;
            let candidates = prior.readmit(s, 401, Readmission::Group)?;
            assert_eq!(candidates.len(), 3);
            let (_, restored, scope) = candidates
                .into_iter()
                .find(|(_, _, scope)| *scope == b.scope(&d.run))
                .unwrap();
            assert_eq!(scope, b.scope(&d.run));
            let grant = Funding::new(
                s,
                RESTORED.into(),
                &d.scope,
                400,
                500,
                "200".into(),
                vec![paid, restored],
            );
            let actor = AuthenticatedPrincipal::desktop_human("main", 401);
            s.renew_funded_cycle(&actor, &d.scope, 400, 500, 200, 401, None, Some(&grant))?;
            grant.record(s, &d.scope, 401)?;
            Ok(())
        })
        .unwrap();
    a.settle_period(d, 10, 4);
    b.settle_payment(d, 13, 4, 2);
    f.review = RESTORED;
    f
}

fn review(f: &Joint, limit: u128, depth: usize) -> Value {
    let mut op = f.ask(limit);
    op["type"] = json!("readmitGroup");
    op["rejoinedPeriods"] = json!(depth);
    op
}

fn ready_group(f: &Joint, amount: u128, depth: usize) -> Value {
    let offer = inspect(&f.d, review(f, amount, depth)).unwrap();
    let mut accepted = confirm(&offer);
    let mut names: Vec<_> = f.payers[2..].iter().map(Payer::alias).collect();
    names.sort();
    accepted["previousAccounts"] = json!(2);
    accepted["readmittedAccounts"] = json!(names);
    accepted["rejoinedPeriods"] = json!(depth);
    accepted
}

#[test]
fn r1406_restore_only_missing_members_after_an_earlier_partial_return() {
    let f = rejoined();
    let before = status(&f.d);
    // A spent 40 and B spent 26. B cannot also appear among the two
    // dormant personal policies, each still worth exactly 250.
    assert!(inspect(&f.d, review(&f, 935, 2)).is_err());
    let op = ready_group(&f, 934, 2);
    let rows = op["consents"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    let history = json!([
        {"closedAtMs":400, "approvedAtMs":401, "before":1, "after":2,
         "rejoined":[{"accountAlias":f.payers[1].alias(), "leftStepsBack":2}]},
        {"closedAtMs":300, "approvedAtMs":301, "before":4, "after":1}
    ]);
    for row in &rows[2..] {
        assert_eq!(row["type"], "readmit");
        assert_eq!(
            row["original"]["reduction"],
            json!({
                "stepsBack":2,"closedAtMs":300,"approvedAtMs":301,"periods":history
            })
        );
    }
    assert_eq!(status(&f.d), before);
    let result = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(result["consents"], op["consents"]);
    assert_eq!(result["rejoinedPeriods"], 2);
    assert!(result.get("reviewedPeriods").is_none() && result.get("reductions").is_none());
    assert_eq!(result["budget"]["historicalSettledNano"], "66");
    assert_eq!(result["budget"]["limitNano"], "934");
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 4);
    assert!(renewal(&f.d, op).is_err());
}

fn malformed_renewal(op: Value) {
    let action = json!({"type":"restrictedRenewal","operation":op});
    let request = json!({"generation":"generation-a","action":action});
    assert!(serde_json::from_value::<Request>(request).is_err());
}

#[test]
fn r1406_no_implicit_opt_in_or_ambiguous_history_format() {
    let f = rejoined();
    let before = status(&f.d);
    for invalid in [Value::Null, json!(1), json!(7), json!("2"), json!(2.5)] {
        let mut op = review(&f, 300, 2);
        op["rejoinedPeriods"] = invalid;
        malformed_renewal(op);
    }
    let mut wrong_type = review(&f, 300, 2);
    wrong_type["type"] = json!("readmitUnused");
    malformed_renewal(wrong_type);
    for (key, value) in [
        ("reviewedPeriods", json!(2)),
        ("reductions", json!(2)),
        ("previousAccounts", json!(1)),
        ("previousAccounts", json!(6)),
    ] {
        let mut op = review(&f, 300, 2);
        op[key] = value;
        assert!(renewal(&f.d, op).is_err(), "{key}");
    }
    for old in [None, Some("reductions"), Some("reviewedPeriods")] {
        let mut op = review(&f, 300, 2);
        op.as_object_mut().unwrap().remove("rejoinedPeriods");
        if let Some(key) = old {
            op[key] = json!(2);
        }
        assert!(inspect(&f.d, op).is_err());
    }
    assert!(inspect(&f.d, review(&f, 300, 4)).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1406_a_wider_review_keeps_the_same_exit_but_has_independent_evidence() {
    let f = rejoined();
    let shorter = ready_group(&f, 300, 2);
    let longer = ready_group(&f, 300, 3);
    assert_ne!(shorter["review"], longer["review"]);
    assert_ne!(
        shorter["consents"][2]["original"]["sourceReview"],
        longer["consents"][2]["original"]["sourceReview"]
    );
    assert_eq!(
        longer["consents"][2]["original"]["reduction"]["periods"][2],
        json!({"closedAtMs":200, "approvedAtMs":201, "before":4, "after":4})
    );
    let before = status(&f.d);
    let mut swapped = longer.clone();
    swapped["consents"][2] = shorter["consents"][2].clone();
    assert!(renewal(&f.d, swapped).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1406_rejoining_payer_identity_dates_and_direction_are_part_of_consent() {
    let f = rejoined();
    let full = ready_group(&f, 300, 2);
    let before = status(&f.d);
    for i in 0..10 {
        let mut op = full.clone();
        let step = &mut op["consents"][2]["original"]["reduction"]["periods"][0];
        match i {
            0 => step["rejoined"][0]["accountAlias"] = json!(f.payers[0].alias()),
            1 => step["rejoined"][0]["leftStepsBack"] = json!(1),
            2 => step["rejoined"] = json!([]),
            3 => step["rejoined"] = Value::Null,
            4 => step["approvedAtMs"] = json!(402),
            5 => step["after"] = json!(3),
            6 => {
                step.as_object_mut().unwrap().remove("rejoined");
            }
            7 => {
                op.as_object_mut().unwrap().remove("rejoinedPeriods");
            }
            8 => op["reviewedPeriods"] = json!(2),
            _ => op["rejoinedPeriods"] = json!(3),
        }
        // Invalid presence or cardinality fails on the wire. The remaining
        // mutations must reach the consent check and leave the budget intact.
        if matches!(i, 2 | 3) {
            malformed_renewal(op);
            continue;
        }
        assert!(renewal(&f.d, op).is_err(), "{i}");
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r1406_narrowing_keeps_the_other_return_and_the_two_current_balances_separate() {
    let f = rejoined();
    let names = [f.payers[2].alias()];
    let full = ready_group(&f, 685, 2);
    assert!(renewal(&f.d, request(&full, json!(names))).is_err());
    let op = subset(&f, &ready_group(&f, 684, 2), &names);
    let result = renewal(&f.d, op).unwrap();
    assert_eq!(result["rejoinedPeriods"], 2);
    assert_eq!(result["readmittedAccounts"], json!(names));
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 3);
    assert_eq!(result["budget"]["limitNano"], "684");
    assert_eq!(result["budget"]["historicalSettledNano"], "66");
}

#[test]
fn r1406_changed_intervening_payment_approval_cancels_even_a_narrowed_choice() {
    let f = rejoined();
    let op = subset(&f, &ready_group(&f, 300, 2), &[f.payers[2].alias()]);
    let before = status(&f.d);
    f.d.owner
        .commit(|s| {
            assert_eq!(s.conn.execute(
            "UPDATE audit_log SET decision='rejected' WHERE policy=?1 AND created_at=301",
            [DECISION],
        ).unwrap(), 1);
            Ok(())
        })
        .unwrap();
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
}
