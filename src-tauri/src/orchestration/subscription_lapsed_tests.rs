//! Lapsed personal terms remain evidence. No amount is revived or
//! transferred and no provider or real login is contacted.
use super::*;

fn dormant(history: bool) -> Joint {
    let mut f = with_deadlines(history, 2, &[(1, if history { 300 } else { 200 })]);
    if history {
        f.advance_members(false);
    } else {
        let changed =
            f.d.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(
                    "UPDATE dispatches SET submission='prepared' WHERE id='dispatch-b'
              AND state='fenced' AND slot_held=0",
                    [],
                )
                .unwrap();
        assert_eq!(changed, 1);
    }
    f
}

fn start(f: &Joint, amount: Option<u128>) -> Value {
    let mut op = amount.map_or_else(|| f.open(), |n| f.ask(n));
    op["type"] = json!("recheckLapsed");
    op["previousAccounts"] = json!(f.payers.len());
    op
}

fn approve(f: &Joint, amount: u128) -> Value {
    let view = inspect(&f.d, start(f, Some(amount))).unwrap();
    let mut op = confirm(&view);
    op["previousAccounts"] = json!(f.payers.len());
    op["retireLapsed"] = json!(true);
    op
}

#[test]
fn r951_expiry_exactly_at_close_requires_a_new_approval_without_reactivating_the_old_limit() {
    for past in [false, true] {
        let f = dormant(past);
        let d = &f.d;
        let ev = done(d, read(d, start(&f, None)).unwrap()).unwrap();
        let rows = ev["lapsedAccounts"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row["lapsed"], true);
        assert_eq!(row["accountAlias"], f.payers[1].alias());
        assert_eq!(row["resetAtMs"], if past { 300 } else { 200 });
        assert_eq!(row["limitNano"], "250");
        assert!(ev.get("inactiveAccounts").is_none() && ev.get("unusedAccounts").is_none());
        if past {
            assert_eq!(
                row["earlier"],
                json!({"settledNano":"13","remainingNano":"237","periods":1,"turns":1})
            );
        } else {
            assert!(row.get("earlier").is_none());
        }
        let amount = if past { 230 } else { 240 };
        assert!(inspect(d, start(&f, Some(amount + 1))).is_err());
        let op = approve(&f, amount);
        assert_eq!(op["consents"][1]["type"], "lapsed");
        assert_eq!(op["consents"][1]["original"], *row);
        let applied = renewal(d, op.clone()).unwrap();
        assert_eq!(applied["retireLapsed"], true);
        assert_eq!(applied["previousAccounts"], 2);
        assert_eq!(applied["budget"]["restrictedFunding"]["accounts"], 1);
        assert_eq!(
            applied["budget"]["historicalSettledNano"],
            if past { "33" } else { "10" }
        );
        assert!(renewal(d, op).is_err());
        let mut store = d.owner.store_guard().unwrap();
        let participant = &f.payers[1];
        let old = participant.scope(&d.run);
        let status = store.query_budget_status(&old).unwrap();
        assert_eq!(status.total_committed_nano, if past { "13" } else { "0" });
        assert_eq!(status.reset_at_ms, Some(participant.reset()));
        assert!(
            reserve(
                &mut store,
                &d.scope,
                &old,
                "expired",
                participant.identity.clone(),
                &"a".repeat(64),
                1
            )
            .is_err()
        );
    }
}

#[test]
fn r951_old_requests_and_forged_elapsed_receipts_cannot_inherit_the_original_payers() {
    let f = dormant(true);
    let prior = status(&f.d);
    for kind in ["recheckGroup", "recheckUnused", "recheckInactive"] {
        let mut op = start(&f, Some(10));
        op["type"] = json!(kind);
        assert!(inspect(&f.d, op).is_err());
    }
    let exact = approve(&f, 10);
    for i in 0..8 {
        let mut wrong = exact.clone();
        match i {
            0 => {
                wrong.as_object_mut().unwrap().remove("retireLapsed");
            }
            1 => wrong["retireInactive"] = json!(true),
            2 => wrong["retireUnused"] = json!(true),
            3 => wrong["consents"][1]["type"] = json!("inactive"),
            4 => wrong["consents"][1]["original"]["lapsed"] = json!(false),
            5 => wrong["consents"][1]["original"]["resetAtMs"] = json!(299),
            6 => wrong["consents"][1]["original"]["earlier"]["remainingNano"] = json!("250"),
            _ => {
                wrong["consents"][1]["original"]
                    .as_object_mut()
                    .unwrap()
                    .remove("lapsed");
            }
        }
        assert!(renewal(&f.d, wrong).is_err(), "{i}");
    }
    assert_eq!(status(&f.d), prior);
    for value in [Value::Null, json!(false), json!("true"), json!(1)] {
        let mut invalid = exact.clone();
        invalid["retireLapsed"] = value;
        let wire = json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":invalid}});
        assert!(
            serde_json::from_value::<crate::orchestration::billing_receipts::entitlement::Request>(
                wire
            )
            .is_err()
        );
    }
}

#[test]
fn r951_a_lapsed_limit_needs_an_unbroken_charge_free_exit_and_at_least_one_live_contributor() {
    for statement in [
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-b'",
        "UPDATE dispatches SET submission='accepted' WHERE id='dispatch-b'",
        "DELETE FROM budget_reservations WHERE scope_key LIKE 'acct:verified-b|%'",
        "UPDATE budget_reservations SET warned_80=1 WHERE scope_key LIKE 'acct:verified-b|%'",
    ] {
        let f = dormant(false);
        assert_eq!(
            f.d.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(statement, [])
                .unwrap(),
            1
        );
        assert!(inspect(&f.d, start(&f, Some(1))).is_err(), "{statement}");
    }
    let full = joint(true);
    assert!(inspect(&full.d, start(&full, Some(10))).is_err());
    assert!(inspect(&full.d, full.ask(10)).is_ok());
    for elapsed in [vec![(0, 200)], vec![(0, 200), (1, 200)]] {
        let f = with_deadlines(true, 2, &elapsed);
        assert!(inspect(&f.d, start(&f, Some(10))).is_err());
    }
}

#[test]
fn r951_a_mixed_reduction_honors_both_active_and_elapsed_inactive_members_without_reassignment() {
    let f = with_deadlines(true, 4, &[(2, 201)]);
    assert_eq!(f.d.owner.store_guard().unwrap().conn.execute(
        "UPDATE dispatches SET submission='prepared' WHERE id IN ('dispatch-c','dispatch-d')", []
    ).unwrap(),2);
    let mut op = start(&f, Some(237));
    op["type"] = json!("recheckMixed");
    op["retire"] = json!("lapsed");
    op["exitingAccounts"] = json!([f.payers[0].alias()]);
    let view = inspect(&f.d, op.clone()).unwrap();
    let absent = view["lapsedAccounts"].as_array().unwrap();
    assert_eq!(absent.len(), 2);
    assert_eq!(absent.iter().filter(|v| v["lapsed"] == true).count(), 1);
    assert_eq!(absent.iter().filter(|v| v["lapsed"] == false).count(), 1);
    assert_eq!(view["combinedExit"], true);
    let mut approval = confirm(&view);
    approval["previousAccounts"] = json!(4);
    approval["combinedExit"] = json!(true);
    approval["retireLapsed"] = json!(true);
    approval["exitingAccounts"] = op["exitingAccounts"].clone();
    let result = renewal(&f.d, approval).unwrap();
    assert_eq!(result["budget"]["restrictedFunding"]["accounts"], 1);
    assert_eq!(result["budget"]["limitNano"], "237");
    assert_eq!(result["combinedExit"], true);
    assert_eq!(result["retireLapsed"], true);
}

#[test]
fn r951_lapsed_history_mutation_in_the_approval_transaction_restores_both_ledger_rows() {
    let f = dormant(true);
    let op = approve(&f, 100);
    let before = status(&f.d);
    f.d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER change_prior_debit AFTER INSERT ON audit_log
         WHEN NEW.policy='budget.restricted.renewal.v1'
         BEGIN
           UPDATE budget_reservations SET settled_nano='12'
             WHERE dispatch_id='dispatch-b' AND turn_id='turn-1' AND state='settled';
         END;",
        )
        .unwrap();
    assert!(renewal(&f.d, op).is_err());
    assert_eq!(status(&f.d), before);
    let s = f.d.owner.store_guard().unwrap();
    let original:i64=s.conn.query_row(
        "SELECT COUNT(*) FROM budget_reservations WHERE dispatch_id='dispatch-b' AND turn_id='turn-1' AND settled_nano='13'",[],|r|r.get(0)
    ).unwrap();
    assert_eq!(original, 2);
}
