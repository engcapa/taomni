//! A and B pay. B, C and D leave. B returns, pays, leaves, then
//! returns and pays a third time. Only C and D can still be restored.
use super::*;

const TWO_PAID: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const A_ONLY: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const BOTH: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";

pub(super) fn second_return() -> Joint {
    let mut f = rejoined();
    let d = &f.d;
    for (close, previous, decision, prior_count) in [
        (500, RESTORED, TWO_PAID, 2),
        (600, TWO_PAID, A_ONLY, 2),
        (700, A_ONLY, BOTH, 1),
    ] {
        let now = close + 1;
        d.owner
            .commit(|s| {
                let prior = OriginalFunding::load(s, &d.scope, close, previous, prior_count, now)?;
                let mut contributors = Vec::new();
                let mut caps = Vec::new();
                for (member, cost) in
                    f.payers
                        .iter()
                        .zip([10, 13])
                        .take(if close == 500 { 2 } else { 1 })
                {
                    let baseline = prior.payer(&member.identity)?;
                    let cap = member.scope(&d.run);
                    let id:String = s.conn.query_row(
                    "SELECT json_extract(value_json,'$.operation') FROM settings WHERE key=?1",
                    [budget_scope::personal_limit(&cap)],|row| row.get(0),
                ).unwrap();
                    let mut paid =
                        Member::bind(s, &member.identity, &d.run, member.reset(), "250", &id)?;
                    let turn = format!("turn-{}", close / 100 - 1);
                    let turns = [((member.dispatch.clone(), turn), cost)]
                        .into_iter()
                        .collect();
                    paid.attach_paid(s, &cap, &d.scope, close, &turns, Some(&baseline), 101, now)?;
                    contributors.push(paid);
                    caps.push(cap);
                }
                if close == 600 {
                    let exits = prior.retiring(
                        s,
                        &caps,
                        &contributors,
                        Retirement::Inactive,
                        now,
                        false,
                    )?;
                    assert_eq!(exits.len(), 1);
                    assert_eq!(exits[0].account_alias, f.payers[1].alias());
                }
                if close == 700 {
                    let mut missing =
                        prior.readmit(s, now, Readmission::Single(Retirement::Inactive))?;
                    assert_eq!(missing.len(), 1);
                    let (proof, restored, _) = missing.pop().unwrap();
                    assert_eq!(proof.account_alias, f.payers[1].alias());
                    contributors.push(restored);
                }
                let next = Funding::new(
                    s,
                    decision.into(),
                    &d.scope,
                    close,
                    close + 100,
                    "200".into(),
                    contributors,
                );
                let actor = AuthenticatedPrincipal::desktop_human("main", now);
                s.renew_funded_cycle(
                    &actor,
                    &d.scope,
                    close,
                    close + 100,
                    200,
                    now,
                    None,
                    Some(&next),
                )?;
                next.record(s, &d.scope, now)?;
                Ok(())
            })
            .unwrap();
        f.payers[0].settle_period(d, 10, (close / 100) as usize);
    }
    f.payers[1].settle_payment(d, 13, 7, 3);
    f.review = BOTH;
    f
}

fn request_history(f: &Joint, slots: u128, depth: usize) -> Value {
    let mut op = f.ask(slots);
    op["type"] = json!("readmitGroup");
    op["repeatedPeriods"] = json!(depth);
    op
}

fn reviewed(f: &Joint, limit: u128, depth: usize) -> Value {
    let offer = inspect(&f.d, request_history(f, limit, depth)).unwrap();
    let mut op = confirm(&offer);
    let mut names: Vec<_> = f.payers[2..].iter().map(Payer::alias).collect();
    names.sort();
    op["previousAccounts"] = json!(2);
    op["readmittedAccounts"] = json!(names);
    op["repeatedPeriods"] = json!(depth);
    op
}

#[test]
fn r1446_two_absences_share_one_verified_payer_but_do_not_multiply_the_available_balance() {
    let f = second_return();
    let before = status(&f.d);
    assert!(inspect(&f.d, request_history(&f, 892, 5)).is_err());
    let op = reviewed(&f, 891, 5);
    let alias = f.payers[1].alias();
    let rows = op["consents"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for row in &rows[2..] {
        assert_eq!(row["type"], "readmit");
        assert_ne!(row["original"]["accountAlias"], alias);
        let point = &row["original"]["reduction"];
        assert_eq!(point["stepsBack"], 5);
        assert_eq!(
            point["periods"],
            json!([
                {"closedAtMs":700,"approvedAtMs":701,"before":1,"after":2,
                 "rejoined":[{"accountAlias":alias,"leftStepsBack":2}]},
                {"closedAtMs":600,"approvedAtMs":601,"before":2,"after":1},
                {"closedAtMs":500,"approvedAtMs":501,"before":2,"after":2},
                {"closedAtMs":400,"approvedAtMs":401,"before":1,"after":2,
                 "rejoined":[{"accountAlias":alias,"leftStepsBack":5}]},
                {"closedAtMs":300,"approvedAtMs":301,"before":4,"after":1},
            ])
        );
    }
    assert_eq!(status(&f.d), before);
    let receipt = renewal(&f.d, op.clone()).unwrap();
    assert_eq!(receipt["consents"], op["consents"]);
    assert_eq!(receipt["repeatedPeriods"], 5);
    assert!(receipt.get("rejoinedPeriods").is_none());
    assert_eq!(receipt["budget"]["historicalSettledNano"], "109");
    assert_eq!(receipt["budget"]["limitNano"], "891");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 4);
    assert!(renewal(&f.d, op).is_err());
}

#[test]
fn r1446_old_depth_and_incomplete_or_combined_approvals_do_not_expand() {
    let f = second_return();
    let before = status(&f.d);
    for shorter in 2..=4 {
        assert!(inspect(&f.d, request_history(&f, 250, shorter)).is_err());
    }
    assert!(inspect(&f.d, review(&f, 250, 5)).is_err());
    for key in ["reductions", "reviewedPeriods", "rejoinedPeriods"] {
        let mut mixed = request_history(&f, 250, 5);
        mixed[key] = json!(5);
        assert!(renewal(&f.d, mixed).is_err());
    }
    for bad in [
        Value::Null,
        json!(1),
        json!(13),
        json!(true),
        json!("5"),
        json!(5.5),
    ] {
        let mut op = request_history(&f, 250, 5);
        op["repeatedPeriods"] = bad;
        malformed_renewal(op);
    }
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1446_one_return_cannot_be_relabeled_as_two() {
    let f = rejoined();
    let before = status(&f.d);
    assert!(inspect(&f.d, request_history(&f, 250, 4)).is_err());
    let mut op = ready_group(&f, 250, 2);
    op["repeatedPeriods"] = json!(4);
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
}

#[test]
fn r1446_both_exits_and_returns_are_pinned_on_every_proposed_account() {
    let f = second_return();
    let approved = reviewed(&f, 300, 5);
    let before = status(&f.d);
    for i in 0..9 {
        let mut op = approved.clone();
        let chain = &mut op["consents"][2 + i % 2]["original"]["reduction"]["periods"];
        match i {
            0 => chain[0]["rejoined"][0]["leftStepsBack"] = json!(5),
            1 => chain[3]["rejoined"][0]["leftStepsBack"] = json!(2),
            2 => chain[3]["rejoined"][0]["accountAlias"] = json!(f.payers[0].alias()),
            3 => chain[1]["before"] = json!(3),
            4 => chain[2]["approvedAtMs"] = json!(502),
            5 => chain[4]["closedAtMs"] = json!(299),
            6 => {
                op.as_object_mut().unwrap().remove("repeatedPeriods");
            }
            7 => op["rejoinedPeriods"] = json!(5),
            _ => op["repeatedPeriods"] = json!(6),
        }
        // Overlapping exits, broken continuity and mismatched exit dates fail on input.
        if matches!(i, 0 | 1 | 3 | 5) {
            malformed_renewal(op);
        } else {
            assert!(renewal(&f.d, op).is_err(), "{i}");
        }
        assert_eq!(status(&f.d), before);
    }
}

#[test]
fn r1446_a_partial_choice_retains_every_original_absence_and_only_one_balance() {
    let f = second_return();
    let alias = f.payers[3].alias();
    let full = reviewed(&f, 641, 6);
    let narrow = subset(&f, &full, std::slice::from_ref(&alias));
    let result = renewal(&f.d, narrow).unwrap();
    assert_eq!(result["repeatedPeriods"], 6);
    assert_eq!(result["readmittedAccounts"], json!([alias]));
    assert_eq!(result["budget"]["historicalSettledNano"], "109");
    assert_eq!(result["budget"]["limitNano"], "641");
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 3);
}

#[test]
fn r1446_a_withdrawn_first_exit_invalidates_a_later_selected_restore() {
    let f = second_return();
    let pending = subset(&f, &reviewed(&f, 300, 5), &[f.payers[2].alias()]);
    let before = status(&f.d);
    f.d.owner.commit(|s| {
        assert_eq!(s.conn.execute("UPDATE audit_log SET decision='rejected' WHERE policy=?1 AND created_at=301",[DECISION]).unwrap(),1);
        Ok(())
    }).unwrap();
    assert!(renewal(&f.d, pending).is_err());
    assert_eq!(status(&f.d), before);
}
