use super::*;
use crate::orchestration::{
    budget_store::build_budget_scope_key,
    contract::{CreateRunParams, ORCHESTRATION_PROTOCOL_V1},
    service::OrchestrationService,
    store::now_ms,
};

#[test]
fn r53_composite_renewal_requires_explicit_inheritance_and_exact_owner() {
    let svc = OrchestrationService::open_in_memory("budget").unwrap();
    let now = now_ms();
    let main = AuthenticatedPrincipal::desktop_human("main", now);
    let other = AuthenticatedPrincipal::desktop_human("other", now);
    let old = now - 100;
    let next = now + 60_000;
    let scope = build_budget_scope_key("a", "codex", "local", "*", Some(old));
    let run = svc
        .commit(|s| {
            let (id, _) = s.create_run(
                &main.subject,
                &CreateRunParams {
                    project_id: "project".into(),
                    base_ref: "main".into(),
                    objective: "billing".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                now,
            )?;
            s.set_budget_policy(&scope, 100, None, old - 10)?;
            Ok(id)
        })
        .unwrap();
    let send = |id: &str, actor: &AuthenticatedPrincipal, command: &str, params: Value| {
        svc.execute(
            actor,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: command.into(),
                params,
            },
        )
    };
    let list = json!({"compositeForRun":run});
    assert!(!send("other-list", &other, "budget.status", list.clone()).ok);
    assert_eq!(
        send("list", &main, "budget.status", list).result.unwrap()["scopes"],
        json!([scope])
    );
    let mut proposal =
        json!({"scopeKey":scope,"limitNano":"110","resetAtMs":next,"renewExpectedResetAtMs":old});
    assert!(!send("implicit", &main, "budget.set", proposal.clone()).ok);
    proposal["inheritComposite"] = json!(true);
    assert!(!send("other", &other, "budget.set", proposal.clone()).ok);
    let receipt = send("explicit", &main, "budget.set", proposal.clone());
    assert!(receipt.ok, "{receipt:?}");
    assert_eq!(receipt.result.unwrap()["resetAtMs"], next);
    assert!(!send("stale", &main, "budget.set", proposal).ok);
    assert!(
        !send(
            "replace",
            &main,
            "budget.set",
            json!({"scopeKey":scope,"limitNano":"120","resetAtMs":next+1})
        )
        .ok
    );
    assert!(
        send(
            "limit",
            &main,
            "budget.set",
            json!({"scopeKey":scope,"limitNano":"120"})
        )
        .ok
    );
}

#[test]
fn r53_composite_preserves_unknown_and_late_charges_across_periods() {
    let mut s = OrchestrationStore::open_in_memory("periods").unwrap();
    let main = AuthenticatedPrincipal::desktop_human("main", 100);
    let scope = build_budget_scope_key("a", "codex", "local", "*", Some(200));
    s.set_budget_policy(&scope, 100, None, 101).unwrap();
    s.reserve_budget_turn(&scope, "first", "t", Some(50), true, 105)
        .unwrap();
    s.settle_budget_turn(&scope, "first", "t", 0, "unknown", 106)
        .unwrap();
    assert!(
        s.inherit_composite_cycle(&main, &scope, 200, 400, 100, 201)
            .is_err()
    );
    s.settle_budget_turn(&scope, "first", "t", 35, "settled", 202)
        .unwrap();
    s.inherit_composite_cycle(&main, &scope, 200, 400, 100, 203)
        .unwrap();
    s.conn
        .execute(
            "UPDATE budget_reservations SET settled_nano='45' WHERE dispatch_id='first'",
            [],
        )
        .unwrap();
    assert_eq!(
        s.query_budget_status(&scope)
            .unwrap()
            .late_settled_carry_nano,
        "10"
    );
    assert!(
        s.reserve_budget_turn(&scope, "excess", "t", Some(91), true, 204)
            .is_err()
    );
    s.inherit_composite_cycle(&main, &scope, 400, 600, 100, 401)
        .unwrap();
    assert_eq!(
        s.query_budget_status(&scope)
            .unwrap()
            .historical_settled_nano,
        "45"
    );
    assert_eq!(
        s.matching_budget_scopes(Some("r"), "Codex", "local", None)
            .unwrap(),
        vec![scope.clone()]
    );
    assert!(
        s.conn
            .execute(
                "DELETE FROM budget_cycle_rollovers WHERE previous_reset_at_ms=200",
                []
            )
            .is_err()
    );
    // Simulate a mismatched policy pointer without weakening the audit triggers.
    s.conn
        .execute(
            "UPDATE budget_reservations SET reset_at_ms=700 WHERE state='policy'",
            [],
        )
        .unwrap();
    assert!(s.query_budget_status(&scope).is_err());
}

#[test]
fn r53_composite_handles_stored_and_encoded_legacy_boundaries_without_inference() {
    let mut s = OrchestrationStore::open_in_memory("periods").unwrap();
    let main = AuthenticatedPrincipal::desktop_human("main", 100);
    let stable = build_budget_scope_key("a", "codex", "local", "*", None);
    s.set_budget_policy(&stable, 100, None, 101).unwrap();
    assert!(
        s.inherit_composite_cycle(&main, &stable, 200, 400, 100, 201)
            .is_err()
    );
    s.set_budget_policy(&stable, 100, Some(200), 110).unwrap();
    s.inherit_composite_cycle(&main, &stable, 200, 400, 100, 201)
        .unwrap();

    let encoded = build_budget_scope_key("b", "codex", "local", "*", Some(200));
    s.set_budget_policy(&encoded, 100, None, 101).unwrap();
    s.conn
        .execute(
            "UPDATE budget_reservations SET reset_at_ms=NULL WHERE scope_key=?1",
            [&encoded],
        )
        .unwrap();
    s.inherit_composite_cycle(&main, &encoded, 200, 400, 100, 201)
        .unwrap();
    assert_eq!(
        s.query_budget_status(&encoded).unwrap().reset_at_ms,
        Some(400)
    );
}

#[test]
fn r82_renewal_requires_current_closing_amounts_before_archiving() {
    let svc = OrchestrationService::open_in_memory("r82").unwrap();
    let now = now_ms();
    let owner = AuthenticatedPrincipal::desktop_human("main", now);
    let old = now - 100;
    let next = now + 60_000;
    let scope = "source:codex";
    svc.commit(|s| {
        s.set_budget_policy(scope, 100, Some(old), old - 10)?;
        s.reserve_budget_turn(scope, "d", "t", Some(20), true, old - 9)?;
        s.settle_budget_turn(scope, "d", "t", 20, "settled", old - 8)?;
        Ok(())
    })
    .unwrap();
    let send = |id: &str, command: &str, params: Value| {
        svc.execute(
            &owner,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: command.into(),
                params,
            },
        )
    };
    let read = |id: &str| {
        send(id, "budget.status", json!({"scopeKey":scope}))
            .result
            .unwrap()
    };
    let first = read("first");
    let mut renewal =
        json!({"scopeKey":scope,"limitNano":"105","resetAtMs":next,"renewExpectedResetAtMs":old});
    assert!(!send("missing", "budget.set", renewal.clone()).ok);
    assert!(
        !send(
            "ordinary",
            "budget.set",
            json!({"scopeKey":scope,"limitNano":"105","renewalReview":first["renewalReview"]})
        )
        .ok
    );
    renewal["renewalReview"] = first["renewalReview"].clone();
    assert_eq!(renewal["renewalReview"].as_str().unwrap().len(), 64);
    // Model a late correction to the reviewed charge with no deadline change.
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE budget_reservations SET settled_nano='21' WHERE dispatch_id='d'",
                [],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let rejected = send("stale", "budget.set", renewal.clone());
    assert_eq!(
        rejected.error.unwrap().message_key,
        "orch.error.budgetClosingChanged"
    );
    let updated = read("updated");
    assert_eq!(updated["resetAtMs"], old);
    assert_eq!(updated["closedPeriods"], json!([]));
    assert_ne!(first["renewalReview"], updated["renewalReview"]);
    renewal["renewalReview"] = updated["renewalReview"].clone();
    let receipt = send("confirmed", "budget.set", renewal.clone())
        .result
        .unwrap();
    assert_eq!(receipt["closedPeriods"][0]["closingSettledNano"], "21");
    assert_eq!(receipt["historicalSettledNano"], "21");
    assert_ne!(receipt["renewalReview"], updated["renewalReview"]);
    assert!(send("confirmed", "budget.set", renewal).ok);
    assert_eq!(read("final")["closedPeriods"].as_array().unwrap().len(), 1);
}

#[test]
fn r103_offsetting_turn_corrections_invalidate_review_even_when_the_total_is_unchanged() {
    let svc = OrchestrationService::open_in_memory("r103").unwrap();
    let now = now_ms();
    let owner = AuthenticatedPrincipal::desktop_human("main", now);
    let scope = "source:codex";
    let old = now - 100;
    svc.commit(|s| {
        s.set_budget_policy(scope, 100, Some(old), old - 10)?;
        for (id, amount) in [("a", 20), ("b", 30)] {
            s.reserve_budget_turn(scope, id, "t", Some(amount), true, old - 9)?;
            s.settle_budget_turn(scope, id, "t", amount, "settled", old - 8)?;
        }
        Ok(())
    })
    .unwrap();
    let send = |id: &str, cmd: &str, params: Value| {
        svc.execute(
            &owner,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: cmd.into(),
                params,
            },
        )
    };
    let read = |id: &str| {
        send(id, "budget.status", json!({"scopeKey":scope}))
            .result
            .unwrap()
    };
    let prior = read("before");
    svc.commit(|s|{
        s.conn.execute("UPDATE budget_reservations SET settled_nano=CASE dispatch_id WHEN 'a' THEN '21' ELSE '29' END
            WHERE dispatch_id IN ('a','b')",[]).unwrap();
        Ok(())
    }).unwrap();
    let current = read("after");
    assert_eq!(current["settledNano"], "50");
    assert_eq!(current["settledNano"], prior["settledNano"]);
    let renew = |review: &Value| {
        json!({"scopeKey":scope,"limitNano":"105","resetAtMs":now+60_000,
        "renewExpectedResetAtMs":old,"renewalReview":review["renewalReview"]})
    };
    let stale = send("stale", "budget.set", renew(&prior));
    assert!(
        !stale.ok,
        "same aggregate must not approve a different turn allocation"
    );
    assert_eq!(
        stale.error.unwrap().message_key,
        "orch.error.budgetClosingChanged"
    );
    assert_ne!(current["renewalReview"], prior["renewalReview"]);
    assert!(send("approved", "budget.set", renew(&current)).ok);
}
