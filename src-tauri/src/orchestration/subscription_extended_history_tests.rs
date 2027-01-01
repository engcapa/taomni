//! Verify all three continuous histories above six approvals against
//! independent payment evidence. Strict reductions still need one
//! additional payer per close, and never exceed the original seven.
use super::*;

fn interval(key: &str, depth: usize) -> (Joint, usize, u128) {
    let (mut f, first, active, mut payments) = match key {
        "reviewedPeriods" => (mixed(4), 4, 1, 1),
        "rejoinedPeriods" => (rejoined(), 5, 2, 2),
        "repeatedPeriods" => (super::super::repeated::second_return(), 8, 2, 3),
        _ => unreachable!(),
    };
    for period in first..=depth + 1 {
        let costs = [10, 13];
        close(
            &mut f,
            period as i64 * 100,
            active,
            &costs[..active],
            Step::Paid,
        );
        if active == 2 {
            payments += 1;
            f.payers[1].settle_payment(&f.d, 13, period, payments);
        }
    }
    let spent = 10 * (depth + 1) + 13 * payments;
    (f, active, spent as u128)
}

fn request_for(f: &Joint, key: &str, active: usize, depth: usize, amount: u128) -> Value {
    let mut op = f.ask(amount);
    op["type"] = json!("readmitGroup");
    op["previousAccounts"] = json!(active);
    op[key] = json!(depth);
    op
}

fn accept(f: &Joint, key: &str, active: usize, depth: usize, amount: u128) -> Value {
    let offer = inspect(&f.d, request_for(f, key, active, depth, amount)).unwrap();
    let mut op = confirm(&offer);
    let mut names: Vec<_> = f.payers[active..].iter().map(Payer::alias).collect();
    names.sort();
    op["readmittedAccounts"] = json!(names);
    if active > 1 {
        op["previousAccounts"] = json!(active);
    }
    op[key] = json!(depth);
    op
}

fn settle_interval(key: &str, returns: usize, depths: &[usize]) {
    for &depth in depths {
        let (f, active, spent) = interval(key, depth);
        let original = status(&f.d);
        let remaining = 1000 - spent;
        assert!(inspect(&f.d, request_for(&f, key, active, depth, remaining + 1)).is_err());
        let decision = accept(&f, key, active, depth, remaining);
        let rows = decision["consents"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        for row in &rows[active..] {
            let point = &row["original"]["reduction"];
            let steps = point["periods"].as_array().unwrap();
            assert_eq!(steps.len(), depth);
            assert_eq!(steps[depth - 1]["closedAtMs"], 200);
            assert_eq!(point["stepsBack"], depth - 1);
            assert_eq!(
                steps
                    .iter()
                    .filter(|step| step.get("rejoined").is_some())
                    .count(),
                returns
            );
            assert!(steps.iter().all(|step| step.get("pastReturns").is_none()));
        }
        assert_eq!(status(&f.d), original);
        let receipt = renewal(&f.d, decision.clone()).unwrap();
        assert_eq!(receipt[key], depth);
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            spent.to_string()
        );
        assert_eq!(receipt["budget"]["limitNano"], remaining.to_string());
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 4);
        assert!(renewal(&f.d, decision).is_err());
    }
}

#[test]
fn r1601_unchanged_rosters_preserve_each_original_limit_across_eight_approvals() {
    settle_interval("reviewedPeriods", 0, &[7, 8]);
}

#[test]
fn r1602_current_payer_returns_bind_both_sides_of_the_original_gap() {
    settle_interval("rejoinedPeriods", 1, &[7, 8]);
}

#[test]
fn r1602_multiple_returns_never_give_one_payer_an_extra_balance() {
    settle_interval("repeatedPeriods", 2, &[7, 8]);
}

#[test]
fn r1603_an_extended_review_cannot_replace_a_strict_series_or_mix_projection_types() {
    let key = "repeatedPeriods";
    let (f, active, _) = interval(key, 8);
    let before = status(&f.d);
    for field in [
        "reviewedPeriods",
        "rejoinedPeriods",
        "repeatedPeriods",
        "absentPeriods",
    ] {
        malformed_renewal(request_for(&f, field, active, 13, 200));
    }
    malformed_renewal(request_for(&f, "reductions", 1, 7, 200));
    assert!(inspect(&f.d, request_for(&f, "rejoinedPeriods", active, 8, 200)).is_err());
    let full = accept(&f, key, active, 8, 200);
    for fault in 0..6 {
        let mut wrong = full.clone();
        let point = &mut wrong["consents"][2]["original"]["reduction"];
        match fault {
            0 => point["stepsBack"] = json!(8),
            1 => point["periods"][7]["approvedAtMs"] = json!(301),
            2 => point["periods"][2]["rejoined"][0]["leftStepsBack"] = json!(7),
            3 => point["periods"][7]["before"] = json!(8),
            4 => point["periods"][2]["pastReturns"] = point["periods"][2]["rejoined"].clone(),
            _ => point["periods"][5]["rejoined"][0]["accountAlias"] = json!("X"),
        }
        malformed_renewal(wrong);
    }
    for fault in 0..3 {
        let mut wrong = accept(&f, key, active, 8, 200);
        match fault {
            0 => wrong[key] = json!(7),
            1 => wrong["reviewedPeriods"] = json!(8),
            _ => {
                wrong["consents"][3]["original"]["reduction"]["periods"][7]["approvedAtMs"] =
                    json!(202)
            }
        }
        assert!(renewal(&f.d, wrong).is_err());
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r1761_each_longer_interval_reconciles_the_same_original_group_without_new_credit() {
    for (mode, returns) in [
        ("reviewedPeriods", 0),
        ("rejoinedPeriods", 1),
        ("repeatedPeriods", 2),
    ] {
        settle_interval(mode, returns, &[9, 10, 11, 12]);
    }
}

#[test]
fn r1762_twelve_approvals_bind_the_oldest_absent_debit_after_narrowing() {
    // A pays 13 times. B is absent again after two returns without a new
    // payment. C and D's unspent ceilings never transfer to A and B.
    let mut f = idle_twice();
    for period in 8..=13 {
        close(&mut f, period * 100, 1, &[10], Step::Paid);
    }
    let before = status(&f.d);
    let only_b = [f.payers[1].alias()];
    let excessive = approve(&f, 358, 1, 12);
    assert!(renewal(&f.d, request(&excessive, json!(only_b))).is_err());
    let full = approve(&f, 357, 1, 12);
    let narrowed = subset(&f, &full, &only_b);
    assert_eq!(narrowed["absentPeriods"], 12);
    let b = original(&narrowed, &f.payers[1]);
    assert_eq!(b["earlier"]["settledNano"], "13");
    assert_eq!(b["earlier"]["remainingNano"], "237");
    let steps = &b["reduction"]["periods"];
    assert_eq!(steps.as_array().unwrap().len(), 12);
    assert_eq!(steps[11]["closedAtMs"], 200);
    assert_eq!(steps[9]["pastReturns"][0]["leftStepsBack"], 11);
    assert_eq!(steps[9]["pastReturns"][0]["latestExit"], 7);
    assert_eq!(status(&f.d), before);
    assert!(renewal(&f.d, full).is_err());
    let receipt = renewal(&f.d, narrowed.clone()).unwrap();
    assert_eq!(receipt["budget"]["historicalSettledNano"], "143");
    assert_eq!(receipt["budget"]["limitNano"], "357");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
    assert!(renewal(&f.d, narrowed).is_err());
}

#[test]
fn r1763_a_long_review_rejects_missing_or_substituted_prior_approvals() {
    let mode = "repeatedPeriods";
    let (f, active, _) = interval(mode, 12);
    let before = status(&f.d);
    let full = accept(&f, mode, active, 12, 200);
    for fault in 0..4 {
        let mut op = full.clone();
        let periods = &mut op["consents"][2]["original"]["reduction"]["periods"];
        match fault {
            0 => periods.as_array_mut().unwrap().push(json!({
                "before":4, "after":4, "closedAtMs":100, "approvedAtMs":101
            })),
            1 => periods[9]["rejoined"][0]["leftStepsBack"] = json!(12),
            2 => periods[11]["approvedAtMs"] = json!(300),
            _ => op[mode] = json!(13),
        }
        malformed_renewal(op);
    }
    for fault in 0..3 {
        let mut op = accept(&f, mode, active, 12, 200);
        match fault {
            0 => op[mode] = json!(11),
            1 => {
                op["consents"][2]["original"]["reduction"]["periods"][11]["approvedAtMs"] =
                    json!(202)
            }
            _ => {
                op["consents"][3]["original"]["reduction"]["periods"][9]["rejoined"][0]["accountAlias"] =
                    json!(f.payers[0].alias())
            }
        }
        assert!(renewal(&f.d, op).is_err());
        assert_eq!(status(&f.d), before);
    }
}
