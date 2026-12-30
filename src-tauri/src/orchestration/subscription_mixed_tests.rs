//! Each full previous group can have current contributors, a voluntary
//! exit among them, and a distinct set that made no closing payment.
use super::*;

fn roster(count: usize, historical: bool) -> Joint {
    let mut f = with_payers(true, count);
    if historical {
        for payer in &f.payers[2..] {
            payer.settle(&f.d, 15, false);
        }
        f.advance_members(true);
    } else {
        let n=f.d.owner.store_guard().unwrap().conn.execute(
            "UPDATE dispatches SET submission='prepared' WHERE id NOT IN ('dispatch-a','dispatch-b') AND state='fenced' AND slot_held=0",[]
        ).unwrap();
        assert_eq!(n, count - 2);
    }
    f
}

fn proposal(f: &Joint, leaving: usize, amount: u128) -> Value {
    let mut request = f.ask(amount);
    request["type"] = json!("recheckMixed");
    request["previousAccounts"] = json!(f.payers.len());
    request["retire"] = json!(if f.review == NEXT {
        "inactive"
    } else {
        "unused"
    });
    request["exitingAccounts"] = json!([f.payers[leaving].alias()]);
    request
}

fn decision(f: &Joint, leaving: usize, amount: u128) -> Value {
    let request = proposal(f, leaving, amount);
    let view = inspect(&f.d, request.clone()).unwrap();
    assert_eq!(view["combinedExit"], true);
    assert_eq!(view["previousFunding"], f.review);
    assert_eq!(view["exitingAccounts"], request["exitingAccounts"]);
    let mut op = confirm(&view);
    op["previousAccounts"] = json!(f.payers.len());
    op["combinedExit"] = json!(true);
    op["exitingAccounts"] = view["exitingAccounts"].clone();
    op[if f.review == NEXT {
        "retireInactive"
    } else {
        "retireUnused"
    }] = json!(true);
    op
}

#[test]
fn r931_mixed_renewal_keeps_exactly_the_chosen_current_payer_and_all_original_personal_balances() {
    for (count, leaving) in [(3, 0), (7, 1)] {
        let f = roster(count, false);
        let d = &f.d;
        let kept = 1 - leaving;
        let available = [240, 237][kept];
        let before = status(d);
        assert!(inspect(d, proposal(&f, leaving, available + 1)).is_err());
        assert_eq!(status(d), before);
        let op = decision(&f, leaving, available);
        let all = op["consents"].as_array().unwrap();
        assert_eq!(all.len(), count);
        assert!(
            all[..2]
                .iter()
                .any(|c| c["type"] == "leave" && c["accountAlias"] == f.payers[leaving].alias())
        );
        assert!(
            all[..2]
                .iter()
                .any(|c| c["type"] == "continue" && c["accountAlias"] == f.payers[kept].alias())
        );
        let mut expected = f.payers[2..].iter().map(Payer::alias).collect::<Vec<_>>();
        expected.sort();
        for (row, alias) in all[2..].iter().zip(&expected) {
            assert_eq!(row["type"], "unused");
            assert_eq!(row["original"]["accountAlias"], alias.as_str());
            assert!(row["original"].get("earlier").is_none());
        }
        let receipt = renewal(d, op.clone()).unwrap();
        assert_eq!(receipt["combinedExit"], true);
        assert_eq!(receipt["retireUnused"], true);
        assert!(receipt.get("retireInactive").is_none());
        assert_eq!(receipt["consents"], op["consents"]);
        assert_eq!(receipt["previousAccounts"], count);
        assert_eq!(receipt["exitingAccounts"], op["exitingAccounts"]);
        assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 1);
        assert_eq!(receipt["budget"]["historicalSettledNano"], "23");
        assert!(renewal(d, op).is_err());
        let mut s = d.owner.store_guard().unwrap();
        for (i, p) in f.payers.iter().enumerate().filter(|(i, _)| *i != kept) {
            let scope = p.scope(&d.run);
            let previous = s.query_budget_status(&scope).unwrap();
            assert!(
                reserve(
                    &mut s,
                    &d.scope,
                    &scope,
                    &format!("past-{i}"),
                    p.identity.clone(),
                    &"a".repeat(64),
                    1
                )
                .is_err()
            );
            let current = s.query_budget_status(&scope).unwrap();
            assert_eq!(current.reserved_nano, "0");
            assert_eq!(current.total_committed_nano, previous.total_committed_nano);
            assert_eq!(current.limit_nano, "250");
        }
        let payer = &f.payers[kept];
        reserve(
            &mut s,
            &d.scope,
            &payer.scope(&d.run),
            "kept",
            payer.identity.clone(),
            &"a".repeat(64),
            available,
        )
        .unwrap();
        assert_eq!(
            s.query_budget_status(&d.scope).unwrap().reserved_nano,
            available.to_string()
        );
    }
}

#[test]
fn r931_voluntary_exit_cannot_reset_any_earlier_payments_or_replace_a_historical_retirement() {
    let f = roster(3, true);
    let d = &f.d;
    let before = status(d);
    let mut mismatch = proposal(&f, 1, 230);
    mismatch["retire"] = json!("unused");
    assert!(inspect(d, mismatch).is_err());
    assert!(inspect(d, proposal(&f, 1, 231)).is_err());
    assert_eq!(status(d), before);
    let op = decision(&f, 1, 230);
    let rows = op["consents"].as_array().unwrap();
    assert!(
        rows[..2].iter().any(|r| r["type"] == "carry"
            && r["earlierNano"] == "10"
            && r["remainingNano"] == "230")
    );
    assert!(
        rows[..2].iter().any(|r| r["type"] == "leave"
            && r["earlierNano"] == "13"
            && r["remainingNano"] == "224")
    );
    assert_eq!(rows[2]["type"], "inactive");
    assert_eq!(
        rows[2]["original"]["earlier"],
        json!({"settledNano":"15","remainingNano":"235","turns":1,"periods":1})
    );
    let receipt = renewal(d, op).unwrap();
    assert_eq!(receipt["combinedExit"], true);
    assert_eq!(receipt["retireInactive"], true);
    assert_eq!(receipt["previousFunding"], NEXT);
    assert_eq!(receipt["budget"]["historicalSettledNano"], "61");
    assert_eq!(receipt["budget"]["restrictedFunding"]["accounts"], 1);
}

#[test]
fn r931_old_or_combined_mismatched_commands_cannot_inherit_an_ordered_exit() {
    let f = roster(4, false);
    let d = &f.d;
    let before = status(d);
    for alias in [f.payers[2].alias(), f.payers[3].alias(), "0".repeat(16)] {
        let mut invalid = proposal(&f, 0, 1);
        invalid["exitingAccounts"] = json!([alias]);
        assert!(inspect(d, invalid).is_err());
    }
    let mut both = vec![f.payers[0].alias(), f.payers[1].alias()];
    both.sort();
    let mut invalid = proposal(&f, 1, 1);
    invalid["exitingAccounts"] = json!(both);
    assert!(inspect(d, invalid).is_err());
    let mut wrong = proposal(&f, 0, 1);
    wrong["type"] = json!("recheckSubset");
    wrong.as_object_mut().unwrap().remove("retire");
    assert!(inspect(d, wrong).is_err());
    let approve = decision(&f, 0, 1);
    for index in 0..8 {
        let mut changed = approve.clone();
        match index {
            0 => {
                changed.as_object_mut().unwrap().remove("combinedExit");
            }
            1 => {
                changed.as_object_mut().unwrap().remove("retireUnused");
            }
            2 => changed["retireInactive"] = json!(true),
            3 => changed["previousAccounts"] = json!(3),
            4 => changed["exitingAccounts"] = json!([f.payers[1].alias()]),
            5 => changed["consents"].as_array_mut().unwrap().swap(2, 3),
            6 => changed["consents"][2]["original"]["sourceReview"] = json!("f".repeat(64)),
            _ => {
                changed["consents"].as_array_mut().unwrap().pop();
            }
        }
        assert!(renewal(d, changed).is_err(), "{index}");
        assert_eq!(status(d), before);
    }
    assert!(renewal(d, json!({"type":"cancel","ticket":approve["ticket"]})).is_ok());
    assert!(renewal(d, approve).is_err());
    assert_eq!(status(d), before);
}

#[test]
fn r931_modified_payment_or_retirement_after_the_commit_starts_rolls_back_the_entire_group() {
    for sql in [
        "UPDATE budget_reservations SET reserved_nano='14' WHERE dispatch_id='dispatch-b' AND scope_key LIKE 'acct:%'",
        "UPDATE budget_reservations SET limit_nano='249' WHERE dispatch_id='__policy__' AND scope_key LIKE 'acct:verified-c|%'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
    ] {
        let f = roster(3, false);
        let d = &f.d;
        let before = status(d);
        let cmd = decision(&f, 1, 30);
        d.owner.store_guard().unwrap().conn.execute_batch(&format!(
            "CREATE TRIGGER tamper_group AFTER INSERT ON audit_log WHEN NEW.policy='budget.restricted.renewal.v1'
              BEGIN {sql}; END;"
        )).unwrap();
        assert!(renewal(d, cmd.clone()).is_err(), "{sql}");
        assert_eq!(before, status(d));
        assert!(renewal(d, cmd).is_err());
        let s = d.owner.store_guard().unwrap();
        assert_eq!(
            s.query_budget_status(&f.payers[2].scope(&d.run))
                .unwrap()
                .limit_nano,
            "250"
        );
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT count(*) FROM dispatch_billing_pins WHERE dispatch_id='dispatch-c'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
    }
}

#[test]
fn r931_only_explicit_mixed_wire_forms_can_request_a_nonempty_current_subset() {
    let f = roster(3, false);
    let valid = proposal(&f, 1, 20);
    let decode = |operation: Value| {
        serde_json::from_value::<crate::orchestration::billing_receipts::entitlement::Request>(
            json!({"generation":"generation-a","action":{"type":"restrictedRenewal","operation":operation}})
        ).is_ok()
    };
    assert!(decode(valid.clone()));
    for key in [
        "retire",
        "previousAccounts",
        "previousFunding",
        "exitingAccounts",
    ] {
        let mut other = valid.clone();
        other.as_object_mut().unwrap().remove(key);
        assert!(!decode(other));
    }
    for bad in [json!(null), json!(true), json!("historical"), json!("")] {
        let mut wrong = valid.clone();
        wrong["retire"] = bad;
        assert!(!decode(wrong));
    }
    let ok = decision(&f, 1, 20);
    for bad in [json!(null), json!(false), json!(1)] {
        let mut wrong = ok.clone();
        wrong["combinedExit"] = bad;
        assert!(!decode(wrong));
    }
}

#[test]
fn r931_same_provider_only_excludes_an_exited_sibling_with_paired_original_charges() {
    use crate::orchestration::billing_admission::proof_key;
    let f = roster(3, false);
    let absent = &f.payers[2];
    let account = absent.scope(&f.d.run);
    let key = proof_key(&absent.identity).unwrap();
    assert_eq!(f.payers[0].identity.provider, absent.identity.provider);
    let s = f.d.owner.store_guard().unwrap();
    assert!(
        s.conn
            .execute(
                "DELETE FROM billing_turn_statements WHERE dispatch_id='dispatch-a'",
                []
            )
            .is_err()
    );
    // Ordinary renewal keeps the broad, pre-admission actor check.
    assert!(s.budget_scope_has_unresolved_actor(&account).unwrap());
    assert!(
        !s.restricted_actor_unresolved(&account, &f.d.scope, &key)
            .unwrap()
    );
    for (scope, wrong) in [
        (&f.d.scope[..], proof_key(&f.payers[0].identity).unwrap()),
        ("run:different", key.clone()),
        (&f.d.scope[..], "f".repeat(64)),
    ] {
        assert!(
            s.restricted_actor_unresolved(&account, scope, &wrong)
                .unwrap_or(true)
        );
    }
}

#[test]
fn r931_an_unpaired_signed_sibling_or_foreign_policy_cannot_be_called_unrelated() {
    use crate::orchestration::billing_admission::proof_key;
    for mutation in [
        "UPDATE budget_reservations SET reserved_nano='21' WHERE scope_key LIKE 'acct:verified-a|%' AND state='settled'",
        "DELETE FROM budget_reservations WHERE scope_key LIKE 'acct:verified-a|%' AND state='settled'",
        "UPDATE budget_reservations SET state='unknown' WHERE scope_key LIKE 'run:%' AND dispatch_id='dispatch-a'",
        "UPDATE dispatches SET submission='sent_unobserved' WHERE id='dispatch-a'",
        "DELETE FROM dispatch_billing_pins WHERE dispatch_id='dispatch-a'",
        "DELETE FROM fenced_turn_final_costs WHERE dispatch_id='dispatch-a'",
        "DELETE FROM audit_log WHERE policy='budget.restricted.renewal.v1'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.accountScope','verified-c') WHERE active_dispatch_id='dispatch-a'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.budgetScopeKey','run:foreign') WHERE active_dispatch_id='dispatch-a'",
    ] {
        let f = roster(3, false);
        let absent = &f.payers[2];
        let account = absent.scope(&f.d.run);
        let key = proof_key(&absent.identity).unwrap();
        let s = f.d.owner.store_guard().unwrap();
        assert!(
            !s.restricted_actor_unresolved(&account, &f.d.scope, &key)
                .unwrap()
        );
        assert_eq!(s.conn.execute(mutation, []).unwrap(), 1, "{mutation}");
        assert!(
            s.restricted_actor_unresolved(&account, &f.d.scope, &key)
                .unwrap_or(true),
            "{mutation}"
        );
    }
}
