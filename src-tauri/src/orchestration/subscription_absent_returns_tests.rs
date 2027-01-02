//! Rebuilding a common policy after a member returned and left again.
//! Every period uses the actual ledger, signed personal reports and audit.
//! No account or alias supplied on the request can create a historical slot.
use super::*;

#[path = "subscription_remaining_tests.rs"]
mod remaining;
#[path = "subscription_repeated_last_tests.rs"]
mod repeated_last;
#[path = "subscription_staggered_tests.rs"]
mod staggered;

enum Step {
    Paid,
    Leave(Retirement),
    Return(Readmission, &'static [usize]),
}

fn close(f: &mut Joint, at: i64, previous: usize, costs: &[u128], step: Step) {
    let decision = match at {
        300 => REDUCED,
        400 => "1111111111111111111111111111111111111111111111111111111111111111",
        500 => "2222222222222222222222222222222222222222222222222222222222222222",
        600 => "3333333333333333333333333333333333333333333333333333333333333333",
        700 => "4444444444444444444444444444444444444444444444444444444444444444",
        800 => "5555555555555555555555555555555555555555555555555555555555555555",
        900 => "6666666666666666666666666666666666666666666666666666666666666666",
        1000 => "0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a",
        1100 => "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
        1200 => "0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c",
        1300 => "0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d",
        _ => unreachable!(),
    };
    let d = &f.d;
    let now = at + 1;
    d.owner
        .commit(|s| {
            let prior = OriginalFunding::load(s, &d.scope, at, f.review, previous, now)?;
            let mut members = Vec::new();
            let mut scopes = Vec::new();
            for (payer, &cost) in f.payers.iter().zip(costs) {
                let baseline = prior.payer(&payer.identity)?;
                let scope = payer.scope(&d.run);
                let id: String = s
                    .conn
                    .query_row(
                        "SELECT json_extract(value_json,'$.operation') FROM settings WHERE key=?1",
                        [budget_scope::personal_limit(&scope)],
                        |row| row.get(0),
                    )
                    .unwrap();
                let mut paid = Member::bind(s, &payer.identity, &d.run, payer.reset(), "250", &id)?;
                let turn = format!("turn-{}", at / 100 - 1);
                let turns = [((payer.dispatch.clone(), turn), cost)]
                    .into_iter()
                    .collect();
                paid.attach_paid(s, &scope, &d.scope, at, &turns, Some(&baseline), 101, now)?;
                members.push(paid);
                scopes.push(scope);
            }
            match step {
                Step::Paid => assert_eq!(previous, costs.len()),
                Step::Leave(kind) => {
                    let exits = prior.retiring(s, &scopes, &members, kind, now, false)?;
                    assert_eq!(exits.len(), previous - costs.len());
                }
                Step::Return(mode, which) => {
                    let mut candidates = prior.readmit(s, now, mode)?;
                    for &index in which {
                        let target = f.payers[index].scope(&d.run);
                        let found = candidates
                            .iter()
                            .position(|(_, _, scope)| *scope == target)
                            .unwrap();
                        let (proof, member, _) = candidates.remove(found);
                        assert_eq!(proof.account_alias, f.payers[index].alias());
                        members.push(member);
                    }
                }
            }
            let grant = Funding::new(
                s,
                decision.into(),
                &d.scope,
                at,
                at + 100,
                "100".into(),
                members,
            );
            let actor = AuthenticatedPrincipal::desktop_human("main", now);
            s.renew_funded_cycle(&actor, &d.scope, at, at + 100, 100, now, None, Some(&grant))?;
            grant.record(s, &d.scope, now)?;
            Ok(())
        })
        .unwrap();
    f.payers[0].settle_period(d, 10, (at / 100) as usize);
    f.review = decision;
}

fn paid_again() -> Joint {
    let mut f = rejoined();
    close(&mut f, 500, 2, &[10, 13], Step::Paid);
    close(&mut f, 600, 2, &[10], Step::Leave(Retirement::Inactive));
    f
}

// B was brought back for a complete period, but made no new payment.
// Their last debit is still the original 13. C and D did not re-enter.
fn idle_again(count: usize) -> Joint {
    let mut f = mixed(count);
    close(
        &mut f,
        400,
        1,
        &[10],
        Step::Return(Readmission::Group, &[1]),
    );
    close(&mut f, 500, 2, &[10], Step::Leave(Retirement::Inactive));
    f
}

fn idle_twice() -> Joint {
    let mut f = idle_again(4);
    close(
        &mut f,
        600,
        1,
        &[10],
        Step::Return(Readmission::Absent(3), &[1]),
    );
    close(&mut f, 700, 2, &[10], Step::Leave(Retirement::Inactive));
    f
}

fn absent(f: &Joint, limit: u128, active: usize, depth: usize) -> Value {
    let mut op = f.ask(limit);
    op["type"] = json!("readmitGroup");
    op["previousAccounts"] = json!(active);
    op["absentPeriods"] = json!(depth);
    op
}

fn approve(f: &Joint, limit: u128, active: usize, depth: usize) -> Value {
    let offer = inspect(&f.d, absent(f, limit, active, depth)).unwrap();
    let mut op = confirm(&offer);
    let mut names: Vec<_> = f.payers[active..].iter().map(Payer::alias).collect();
    names.sort();
    if active > 1 {
        op["previousAccounts"] = json!(active);
    }
    op["readmittedAccounts"] = json!(names);
    op["absentPeriods"] = json!(depth);
    op
}

fn original<'a>(op: &'a Value, payer: &Payer) -> &'a Value {
    let alias = payer.alias();
    &op["consents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["original"]["accountAlias"] == alias.as_str())
        .unwrap()["original"]
}

#[test]
fn r1486_current_absence_keeps_both_paid_turns_and_one_available_balance() {
    let f = paid_again();
    let before = status(&f.d);
    assert!(inspect(&f.d, absent(&f, 915, 1, 4)).is_err());
    let op = approve(&f, 914, 1, 4);
    assert_eq!(op["consents"][0]["remainingNano"], "190");
    let b = original(&op, &f.payers[1]);
    assert_eq!(
        b["earlier"],
        json!({"settledNano":"26","turns":2,"periods":2,"remainingNano":"224"})
    );
    assert_eq!(b["reduction"]["stepsBack"], 1);
    let periods = json!([
        {"closedAtMs":600,"approvedAtMs":601,"before":2,"after":1},
        {"closedAtMs":500,"approvedAtMs":501,"before":2,"after":2},
        {"closedAtMs":400,"approvedAtMs":401,"before":1,"after":2,
            "pastReturns":[{"accountAlias":f.payers[1].alias(),"leftStepsBack":4,"latestExit":1}]},
        {"closedAtMs":300,"approvedAtMs":301,"before":4,"after":1}
    ]);
    assert_eq!(b["reduction"]["periods"], periods);
    for payer in &f.payers[2..] {
        let row = original(&op, payer);
        assert!(row.get("earlier").is_none());
        assert_eq!(row["reduction"]["stepsBack"], 4);
        assert_eq!(row["reduction"]["periods"], periods);
    }
    assert_eq!(status(&f.d), before);
    let receipt = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(receipt["consents"], op["consents"]);
    assert_eq!(receipt["readmittedAccounts"], op["readmittedAccounts"]);
    assert_eq!(receipt["absentPeriods"], 4);
    assert!(receipt.get("repeatedPeriods").is_none());
    assert_eq!(receipt["budget"]["limitNano"], "914");
    assert_eq!(receipt["budget"]["historicalSettledNano"], "86");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 4);
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1486_a_sole_missing_contributor_needs_a_distinct_group_receipt() {
    let mut f = reduced();
    let mode = Readmission::Single(Retirement::Inactive);
    close(&mut f, 400, 1, &[10], Step::Return(mode, &[1]));
    close(&mut f, 500, 2, &[10], Step::Leave(Retirement::Inactive));
    let before = status(&f.d);
    assert!(inspect(&f.d, open(&f, 437)).is_err());
    assert!(inspect(&f.d, absent(&f, 438, 1, 3)).is_err());
    let op = approve(&f, 437, 1, 3);
    let alias = f.payers[1].alias();
    assert_eq!(op["readmittedAccounts"], json!([alias]));
    assert_eq!(status(&f.d), before);
    let reply = renewal(&f.d, op).unwrap();
    assert_eq!(reply["absentPeriods"], 3);
    assert_eq!(reply["readmittedAccounts"], json!([alias]));
    assert!(reply.get("readmittedAccount").is_none());
    assert_eq!(reply["budget"]["historicalSettledNano"], "63");
    assert_eq!(reply["budget"]["limitNano"], "437");
}

#[test]
fn r1486_repeated_dormancy_preserves_the_original_charge_across_two_unpaid_returns() {
    let f = idle_twice();
    for depth in [3, 4] {
        assert!(inspect(&f.d, absent(&f, 300, 1, depth)).is_err());
    }
    let op = approve(&f, 917, 1, 5);
    let b = original(&op, &f.payers[1]);
    assert_eq!(
        b["earlier"],
        json!({"settledNano":"13","turns":1,"periods":1,"remainingNano":"237"})
    );
    let history = &b["reduction"]["periods"];
    assert_eq!(history.as_array().unwrap().len(), 5);
    for (index, left) in [(1, 3), (3, 5)] {
        assert_eq!(
            history[index]["pastReturns"],
            json!([
                {"accountAlias":f.payers[1].alias(),"leftStepsBack":left,"latestExit":1}
            ])
        );
    }
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["historicalSettledNano"], "83");
    assert_eq!(receipt["budget"]["limitNano"], "917");
}

#[test]
fn r1486_active_and_absent_returns_at_one_close_are_separately_identified() {
    let mut f = mixed(4);
    close(
        &mut f,
        400,
        1,
        &[10],
        Step::Return(Readmission::Group, &[1, 2]),
    );
    f.payers[1].settle_payment(&f.d, 13, 4, 2);
    close(&mut f, 500, 3, &[10, 13], Step::Leave(Retirement::Unused));
    f.payers[1].settle_payment(&f.d, 13, 5, 3);
    let op = approve(&f, 911, 2, 3);
    let mut returns = vec![
        json!({"accountAlias":f.payers[1].alias(),"leftStepsBack":3}),
        json!({"accountAlias":f.payers[2].alias(),"leftStepsBack":3,"latestExit":1}),
    ];
    returns.sort_by_key(|row| row["accountAlias"].as_str().unwrap().to_owned());
    let c = original(&op, &f.payers[2]);
    assert_eq!(c["reduction"]["periods"][1]["pastReturns"], json!(returns));
    assert_eq!(c["reduction"]["stepsBack"], 1);
    assert_eq!(original(&op, &f.payers[3])["reduction"]["stepsBack"], 3);
    assert_eq!(op["previousAccounts"], 2);
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["historicalSettledNano"], "89");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 4);
}

#[test]
fn r1486_six_missing_members_include_the_latest_departure_once() {
    let f = idle_again(7);
    let op = approve(&f, 1687, 1, 3);
    assert_eq!(op["consents"].as_array().unwrap().len(), 7);
    assert_eq!(op["readmittedAccounts"].as_array().unwrap().len(), 6);
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["limitNano"], "1687");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 7);
}

#[test]
fn r1486_an_omitted_unused_limit_cannot_fund_the_reapproved_member() {
    let f = paid_again();
    let before = status(&f.d);
    let excess = approve(&f, 415, 1, 4);
    let only = [f.payers[1].alias()];
    assert!(renewal(&f.d, request(&excess, json!(only))).is_err());
    let full = approve(&f, 414, 1, 4);
    let op = subset(&f, &full, &only);
    assert_eq!(op["consents"].as_array().unwrap().len(), 2);
    assert_eq!(
        original(&op, &f.payers[1])["earlier"]["remainingNano"],
        "224"
    );
    assert_eq!(status(&f.d), before);
    assert!(renewal(&f.d, full).is_err());
    let reply = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(reply["absentPeriods"], 4);
    assert_eq!(reply["groupReview"], op["groupReview"]);
    assert_eq!(reply["readmittedAccounts"], json!(only));
    assert_eq!(reply["budget"]["restrictedFunding"]["accounts"], 2);
    assert_eq!(reply["budget"]["limitNano"], "414");
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1486_omitting_the_returned_member_keeps_their_history_on_other_candidates() {
    let f = idle_twice();
    let full = approve(&f, 430, 1, 6);
    let op = subset(&f, &full, &[f.payers[3].alias()]);
    let periods = &original(&op, &f.payers[3])["reduction"]["periods"];
    assert_eq!(periods.as_array().unwrap().len(), 6);
    assert_eq!(
        periods[3]["pastReturns"][0]["accountAlias"],
        f.payers[1].alias()
    );
    let receipt = renewal(&f.d, op).unwrap();
    assert_eq!(receipt["budget"]["historicalSettledNano"], "83");
    assert_eq!(receipt["budget"]["limitNano"], "430");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 2);
}

#[test]
fn r1551_eight_renewals_bind_oldest_history_once_to_the_original_payers() {
    for depth in [7, 8] {
        let mut f = idle_twice();
        close(&mut f, 800, 1, &[10], Step::Paid);
        if depth == 8 {
            close(&mut f, 900, 1, &[10], Step::Paid);
        }
        let spent = 83 + 10 * (depth as u128 - 6);
        let remaining = 1000 - spent;
        let before = status(&f.d);
        assert!(inspect(&f.d, absent(&f, remaining + 1, 1, depth)).is_err());
        let op = approve(&f, remaining, 1, depth);
        let original_payer = original(&op, &f.payers[1]);
        assert_eq!(original_payer["earlier"]["remainingNano"], "237");
        let periods = &original_payer["reduction"]["periods"];
        assert_eq!(periods.as_array().unwrap().len(), depth);
        assert_eq!(periods[depth - 1]["closedAtMs"], 200);
        assert_eq!(
            periods[depth - 3]["pastReturns"][0]["latestExit"],
            depth - 5
        );
        assert_eq!(
            periods[depth - 3]["pastReturns"][0]["leftStepsBack"],
            depth - 1
        );
        assert_eq!(status(&f.d), before);
        let receipt = renewal(&f.d, op.clone()).unwrap();
        assert_eq!(receipt["absentPeriods"], depth);
        assert_eq!(
            receipt["budget"]["historicalSettledNano"],
            spent.to_string()
        );
        assert_eq!(receipt["budget"]["limitNano"], remaining.to_string());
        assert!(renewal(&f.d, op).is_err());
    }
}

#[test]
fn r1552_no_relabelled_or_truncated_history_can_replace_the_eight_reviewed_closes() {
    let mut f = idle_twice();
    close(&mut f, 800, 1, &[10], Step::Paid);
    close(&mut f, 900, 1, &[10], Step::Paid);
    let before = status(&f.d);
    for kind in ["date", "truncated", "depth", "current"] {
        let mut op = approve(&f, 300, 1, 8);
        let periods = &mut op["consents"][1]["original"]["reduction"]["periods"];
        match kind {
            "date" => periods[7]["approvedAtMs"] = json!(202),
            "truncated" => {
                periods.as_array_mut().unwrap().pop();
            }
            "depth" => op["absentPeriods"] = json!(7),
            "current" => op["previousAccounts"] = json!(2),
            _ => unreachable!(),
        }
        assert!(renewal(&f.d, op).is_err(), "{kind}");
        assert_eq!(status(&f.d), before);
    }
    let offer = approve(&f, 380, 1, 8);
    let reduced = subset(&f, &offer, &[f.payers[1].alias()]);
    assert_eq!(reduced["absentPeriods"], 8);
    assert_eq!(
        original(&reduced, &f.payers[1])["reduction"]["periods"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert_eq!(
        renewal(&f.d, reduced).unwrap()["budget"]["limitNano"],
        "380"
    );
}

#[path = "subscription_absent_rejections_tests.rs"]
mod rejected;

#[path = "subscription_extended_history_tests.rs"]
mod extended;

#[path = "subscription_single_gap_tests.rs"]
mod single_gap;
