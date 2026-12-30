//! Consecutive closing windows on one account. Use the real paired
//! reservations, local approval ledger, invoice and entitlement reader.
use super::*;

const SECOND: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

fn history() -> (Data, String) {
    let (d, cap) = seed_paid(1, true);
    let dispatch: String = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT dispatch_id FROM budget_reservations WHERE scope_key=?1 AND turn_id='turn-1'",
            [&cap],
            |r| r.get(0),
        )
        .unwrap();
    d.owner
        .commit(|s| {
            let posted = |store: &OrchestrationStore, turn: &str| -> (i64, i64) {
                store.conn.query_row(
                    "SELECT b.updated_at_ms, r.updated_at_ms FROM budget_reservations b
                     JOIN budget_reservations r ON b.dispatch_id=r.dispatch_id AND b.turn_id=r.turn_id
                     WHERE b.dispatch_id=?1 AND b.turn_id=?2 AND b.scope_key=?3 AND r.scope_key=?4
                       AND b.state='settled' AND r.state='settled'",
                    params![dispatch, turn, cap, d.scope],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                ).unwrap()
            };
            let first = posted(s, "turn-1");
            let approved = crate::orchestration::budget_cycles::restricted::OriginalFunding::load(
                s, &d.scope, 200, PREVIOUS, 1, 201,
            )?;
            let previous = approved.payer(&account(&d))?;
            let mut member = previous.0.clone();
            member.attach_paid(
                s,
                &cap,
                &d.scope,
                200,
                &[((dispatch.clone(), String::from("turn-1")), 10)]
                    .into_iter()
                    .collect(),
                Some(&previous),
                101,
                201,
            )?;
            approved.verify_member(s, &cap, &member)?;
            let owner = AuthenticatedPrincipal::desktop_human("main", 201);
            let grant = Funding::new(
                s,
                SECOND.into(),
                &d.scope,
                200,
                300,
                "200".into(),
                vec![member],
            );
            s.renew_funded_cycle(&owner, &d.scope, 200, 300, 200, 201, None, Some(&grant))?;
            grant.record(s, &d.scope, 201)?;
            s.reserve_budget_turn(&cap, &dispatch, "another", Some(20), true, 204)?;
            with_test_claim(&dispatch, account(&d), "a".repeat(64), || {
                s.reserve_budget_turn(&d.scope, &dispatch, "another", Some(20), true, 204)
            })?;
            s.record_reservation_request_link(
                &dispatch,
                "another",
                Some("another"),
                Some("later"),
                Some("later-bill"),
                204,
            )?;
            let mut bill = d.f.invoice(&dispatch);
            bill["cycleEndMs"] = d.previous["cycleEndMs"].clone();
            bill["reservationTurnId"] = json!("another");
            bill["nativeTurn"] = json!("later");
            bill["receiptId"] = json!("later-bill");
            bill["meteredAtMs"] = json!(205);
            bill["issuedAtMs"] = json!(208);
            bill["subscription"] = json!({"planId":"monthly","coveredNano":"4"});
            bill["totalNano"] = json!("13");
            s.stage_statement(&d.f.sign(trust::INVOICE_DOMAIN, &bill), 210)?;
            s.settle_dispatch_budgets(&dispatch, "unknown", 210)?;
            s.reconcile_dispatch_budgets_from_ledger(&dispatch, 211)?;
            assert_eq!(posted(s, "turn-1"), first);
            assert_eq!(posted(s, "another"), (211, 211));
            s.reconcile_dispatch_budgets_from_ledger(&dispatch, 212)?;
            assert_eq!(posted(s, "turn-1"), first);
            assert_eq!(posted(s, "another"), (211, 211));
            assert_eq!(s.query_budget_status(&cap)?.settled_nano, "23");
            Ok(())
        })
        .unwrap();
    let mut current = covered(d.previous.clone(), 11);
    current["observedAtMs"] = json!(220);
    current["issuedAtMs"] = json!(221);
    current["revision"] = json!(2);
    d.install(&current);
    assert_eq!(status(&d)["settledNano"], "13");
    (d, cap)
}

fn next_terms(d: &Data, amount: u128) -> Value {
    let mut op = request(d, amount);
    op["previousFunding"] = json!(SECOND);
    op
}

#[test]
fn r781_all_prior_payments_stay_with_the_original_account_and_no_period_can_reissue_them() {
    let (d, cap) = history();
    assert!(inspect(&d, next_terms(&d, 228)).is_err());
    assert!(inspect(&d, request(&d, 1)).is_err());
    let mut op = recheck(&d);
    op["previousFunding"] = json!(SECOND);
    let view = done(&d, read(&d, op).unwrap()).unwrap();
    assert_eq!(view["turns"], 1);
    assert_eq!(
        view["priorUsage"],
        json!({"settledNano":"10","periods":1,"turns":1})
    );
    assert_eq!(view["previousFunding"], SECOND);
    let preview = inspect(&d, next_terms(&d, 227)).unwrap();
    let member = &preview["consents"][0];
    assert_eq!(member["type"], "carry");
    assert_eq!(member["limitNano"], "250");
    assert_eq!(member["earlierNano"], "10");
    assert_eq!(member["earlierTurns"], 1);
    assert_eq!(member["earlierPeriods"], 1);
    assert_eq!(member["settledNano"], "13");
    assert_eq!(member["turns"], 1);
    assert_eq!(member["remainingNano"], "227");
    let applied = activate(&d, &preview);
    assert_eq!(applied["previousFunding"], SECOND);
    assert_eq!(applied["budget"]["historicalSettledNano"], "23");
    assert_eq!(
        applied["budget"]["closedPeriods"].as_array().unwrap().len(),
        3
    );
    let mut s = d.owner.store_guard().unwrap();
    reserve(
        &mut s,
        &d.scope,
        &cap,
        "next",
        account(&d),
        &"a".repeat(64),
        227,
    )
    .unwrap();
    assert_eq!(
        s.query_budget_status(&cap).unwrap().total_committed_nano,
        "250"
    );
}

#[test]
fn r781_carry_requires_previous_count_and_amount_even_when_the_disclosed_sum_is_unchanged() {
    let (d, _) = history();
    let preview = inspect(&d, next_terms(&d, 100)).unwrap();
    let before = status(&d);
    for index in 0..4 {
        let mut op = confirm(&preview);
        let consent = &mut op["consents"][0];
        match index {
            0 => consent["earlierTurns"] = json!(2),
            1 => consent["earlierPeriods"] = json!(2),
            2 => {
                consent["earlierNano"] = json!("9");
                consent["settledNano"] = json!("14");
            }
            _ => {
                consent["type"] = json!("continue");
                consent["remainingNano"] = json!("237");
                for field in ["earlierTurns", "earlierNano", "earlierPeriods"] {
                    consent.as_object_mut().unwrap().remove(field);
                }
            }
        }
        assert!(renewal(&d, op).is_err());
        assert_eq!(status(&d), before);
    }
    activate(&d, &preview);
}

#[test]
fn r781_change_to_an_old_pair_after_approval_stops_a_new_turn_and_rolls_back_its_account_reservation()
 {
    let (d, cap) = history();
    let preview = inspect(&d, next_terms(&d, 120)).unwrap();
    activate(&d, &preview);
    let mut s = d.owner.store_guard().unwrap();
    // Both rows stay equal while their old approval witness changes.
    assert_eq!(
        s.conn
            .execute(
                "UPDATE budget_reservations SET updated_at_ms=updated_at_ms+1
            WHERE scope_key IN (?1,?2) AND turn_id='turn-1'",
                [&cap, &d.scope],
            )
            .unwrap(),
        2
    );
    assert!(
        reserve(
            &mut s,
            &d.scope,
            &cap,
            "rejected",
            account(&d),
            &"a".repeat(64),
            20
        )
        .is_err()
    );
    assert_eq!(s.query_budget_status(&cap).unwrap().reserved_nano, "0");
    assert_eq!(s.query_budget_status(&d.scope).unwrap().reserved_nano, "0");
}

#[test]
fn r781_a_newly_changed_earlier_period_cannot_be_approved_by_restarting_the_review() {
    let (d, cap) = history();
    let preview = inspect(&d, next_terms(&d, 120)).unwrap();
    assert_eq!(d.owner.store_guard().unwrap().conn.execute(
        "UPDATE budget_reservations SET updated_at_ms=updated_at_ms+1 WHERE scope_key=?1 AND turn_id='turn-1'",
        [&cap],
    ).unwrap(),1);
    assert!(renewal(&d, confirm(&preview)).is_err());
    assert!(inspect(&d, next_terms(&d, 120)).is_err());
    assert_eq!(status(&d)["restrictedFunding"]["review"], SECOND);
}
