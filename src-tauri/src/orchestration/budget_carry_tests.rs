use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
    service::OrchestrationService,
    store::now_ms,
};
use serde_json::{Value, json};

const SCOPE: &str = "source:codex";

fn seed(s: &mut OrchestrationStore, reset: i64) {
    s.set_budget_policy(SCOPE, 200, Some(reset), reset - 50)
        .unwrap();
    s.conn.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,
          policy_version,state,created_at) VALUES('r','p','main','objective','desktop-human','codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,
          created_at,updated_at) VALUES('t','r','task','codex','main','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,
          grant_set_id,state,submission,slot_held,created_at)
          VALUES('d','t',1,'codex','local','wt','g','active','sent_unobserved',1,1);"
    ).unwrap();
    s.reserve_budget_turn(SCOPE, "d", "turn-1", Some(85), false, reset - 30)
        .unwrap();
    s.reserve_budget_turn(SCOPE, "past", "t", Some(10), false, reset - 29)
        .unwrap();
    s.settle_budget_turn(SCOPE, "past", "t", 8, "settled", reset - 25)
        .unwrap();
}

fn plan(s: &OrchestrationStore) -> Option<Plan> {
    s.carry_plan(&s.query_budget_status(SCOPE).unwrap())
        .unwrap()
}

#[test]
fn r92_only_reviewed_holds_roll_and_remain_blocked_until_exit_and_reconciliation() {
    let svc = OrchestrationService::open_in_memory("g").unwrap();
    let now = now_ms();
    let old = now - 1000;
    let next = now + 60_000;
    svc.commit(|s| {
        seed(s, old);
        Ok(())
    })
    .unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", now);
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
    let inspect = |id: &str| {
        send(id, &owner, "budget.status", json!({"scopeKey":SCOPE}))
            .result
            .unwrap()
    };
    let before = inspect("before");
    assert_eq!(before["actorRecoveryRequired"], true);
    assert_eq!(before["carryReview"].as_str().unwrap().len(), 64);
    let mut p = json!({"scopeKey":SCOPE,"renewExpectedResetAtMs":old,"resetAtMs":next,
        "limitNano":"100","renewalReview":before["renewalReview"]});
    assert!(!send("ordinary", &owner, "budget.set", p.clone()).ok);
    p["carryReview"] = before["carryReview"].clone();
    assert!(
        !send(
            "detached",
            &AuthenticatedPrincipal::desktop_human("other", now),
            "budget.set",
            p.clone()
        )
        .ok
    );
    svc.commit(|s| {
        s.conn
            .execute("UPDATE dispatches SET state='stopping'", [])
            .unwrap();
        Ok(())
    })
    .unwrap();
    assert!(!send("stale", &owner, "budget.set", p.clone()).ok);
    let current = inspect("again");
    assert_eq!(before["renewalReview"], current["renewalReview"]);
    assert_ne!(before["carryReview"], current["carryReview"]);
    p["carryReview"] = current["carryReview"].clone();
    let reply = send("confirmed", &owner, "budget.set", p.clone());
    assert!(reply.ok, "{:?}", reply.error);
    let renewed = reply.result.unwrap();
    assert_eq!(renewed["resetAtMs"], next);
    assert_eq!(renewed["reservedNano"], "85");
    assert_eq!(renewed["previousPeriodUnresolved"], true);
    assert_eq!(renewed["blocked"], true);
    assert_eq!(renewed["warned80"], true);
    assert_eq!(renewed["historicalSettledNano"], "8");
    let history = renewed["closedPeriods"][0].clone();
    assert_eq!(history["closingReservedNano"], "85");
    assert_eq!(history["closingUnknownNano"], "0");
    assert!(send("confirmed", &owner, "budget.set", p.clone()).ok);
    assert!(!send("replay", &owner, "budget.set", p).ok);
    svc.commit(|s| {
        assert!(
            s.reserve_budget_turn(SCOPE, "new", "turn-1", Some(1), true, now)
                .is_err()
        );
        assert!(
            s.conn
                .execute("DELETE FROM budget_cycle_holds", [])
                .is_err()
        );
        assert!(
            s.conn
                .execute("UPDATE budget_cycle_holds SET closing_nano='0'", [])
                .is_err()
        );
        s.settle_budget_turn(SCOPE, "d", "turn-1", 72, "settled", now)?;
        let cost = s.query_budget_status(SCOPE)?;
        assert_eq!(cost.late_settled_carry_nano, "72");
        assert_eq!(cost.historical_settled_nano, "80");
        assert!(cost.blocked);
        assert!(
            s.reserve_budget_turn(SCOPE, "new", "turn-1", Some(1), true, now)
                .is_err()
        );
        s.conn
            .execute(
                "UPDATE dispatches SET state='settled',settled_at=?1,slot_held=0",
                [now],
            )
            .unwrap();
        assert!(!s.query_budget_status(SCOPE)?.blocked);
        assert!(
            s.reserve_budget_turn(SCOPE, "new", "turn-1", Some(29), true, now)
                .is_err()
        );
        s.reserve_budget_turn(SCOPE, "new", "turn-1", Some(28), true, now)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(inspect("after")["closedPeriods"][0], history);
}

#[test]
fn r92_unknown_carry_survives_reopen_and_requires_separate_exit_proof_and_amount() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("ledger.db");
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    let mut s = OrchestrationStore::open(&file, "g").unwrap();
    seed(&mut s, 200);
    s.conn
        .execute(
            "UPDATE dispatches SET state='fenced',fenced_at=200,slot_held=0",
            [],
        )
        .unwrap();
    s.settle_budget_turn(SCOPE, "d", "turn-1", 95, "unknown", 201)
        .unwrap();
    let review = plan(&s).unwrap().review;
    s.renew_cycle(&owner, SCOPE, 200, 400, 100, 202, Some(&review))
        .unwrap();
    drop(s);
    let mut s = OrchestrationStore::open(&file, "g").unwrap();
    assert_eq!(
        s.closing_holds(SCOPE, 400).unwrap(),
        ("0".into(), "95".into())
    );
    assert_eq!(s.query_budget_status(SCOPE).unwrap().unknown_nano, "95");
    assert!(plan(&s).is_none());
    s.conn
        .execute(
            "INSERT INTO fenced_dispatch_exits(dispatch_id,confirmed_at_ms)VALUES('d',203)",
            [],
        )
        .unwrap();
    assert!(s.query_budget_status(SCOPE).unwrap().blocked);
    s.settle_budget_turn(SCOPE, "d", "turn-1", 0, "cancelled", 204)
        .unwrap();
    let st = s.query_budget_status(SCOPE).unwrap();
    assert_eq!(st.total_committed_nano, "0");
    assert!(!st.blocked);
    assert!(st.warned_80);
    s.renew_budget_policy(&owner, SCOPE, 400, 600, 100, 401)
        .unwrap();
    assert_eq!(
        s.closing_holds(SCOPE, 400).unwrap(),
        ("0".into(), "95".into())
    );
    assert_eq!(
        s.closing_holds(SCOPE, 600).unwrap(),
        ("0".into(), "0".into())
    );
}

#[test]
fn r92_legacy_or_unfunded_actor_cannot_be_carried_and_failed_writes_rollback() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    seed(&mut s, 200);
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    let review = plan(&s).unwrap().review;
    s.conn.execute("UPDATE dispatches SET epoch=2", []).unwrap();
    assert!(plan(&s).is_none());
    s.conn.execute("UPDATE dispatches SET epoch=1", []).unwrap();
    s.conn.execute_batch("CREATE TRIGGER fail_hold BEFORE INSERT ON budget_cycle_holds BEGIN SELECT RAISE(ABORT,'disk full'); END;").unwrap();
    assert!(
        s.renew_cycle(&owner, SCOPE, 200, 400, 100, 201, Some(&review))
            .is_err()
    );
    assert_eq!(s.query_budget_status(SCOPE).unwrap().reset_at_ms, Some(200));
    assert!(s.budget_cycle_history(SCOPE).unwrap().is_empty());
    s.conn.execute("DROP TRIGGER fail_hold", []).unwrap();
    s.reserve_budget_turn(SCOPE, "orphan", "t", Some(1), true, 199)
        .unwrap();
    assert!(plan(&s).is_none());
    s.conn
        .execute_batch("DROP TABLE budget_cycle_holds; PRAGMA user_version=21;")
        .unwrap();
    assert!(plan(&s).is_none());
    assert_eq!(s.query_budget_status(SCOPE).unwrap().reserved_nano, "86");
}

#[test]
fn r92_v21_migration_preserves_legacy_reservations_without_guessing_carry() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("upgrade.db");
    let mut s = OrchestrationStore::open(&file, "g").unwrap();
    seed(&mut s, 200);
    s.conn
        .execute_batch("DROP TABLE budget_cycle_holds; PRAGMA user_version=21;")
        .unwrap();
    crate::orchestration::store::schema::initialize_connection(&s.conn).unwrap();
    assert!(s.holds_available().unwrap());
    let migrated = s.query_budget_status(SCOPE).unwrap();
    assert_eq!(migrated.reserved_nano, "85");
    assert_eq!(migrated.unknown_nano, "0");
    drop(s);

    // Opening the service additionally fences orphaned workers. Their
    // reservation changes category but must remain fully charged.
    let s = OrchestrationStore::open(&file, "g").unwrap();
    let restarted = s.query_budget_status(SCOPE).unwrap();
    assert_eq!(restarted.reserved_nano, "0");
    assert_eq!(restarted.unknown_nano, "85");
    assert_eq!(
        restarted.total_committed_nano,
        migrated.total_committed_nano
    );
    assert!(s.budget_scope_has_unresolved_actor(SCOPE).unwrap());
    assert_eq!(
        s.closing_holds(SCOPE, 400).unwrap(),
        ("0".into(), "0".into())
    );
}

#[test]
fn r92_reopen_fences_a_previous_period_turn_without_changing_its_closing_split() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("interrupted.db");
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    let mut s = OrchestrationStore::open(&file, "g").unwrap();
    seed(&mut s, 200);
    let review = plan(&s).unwrap().review;
    s.renew_cycle(&owner, SCOPE, 200, 400, 100, 201, Some(&review))
        .unwrap();
    drop(s);
    let mut s = OrchestrationStore::open(&file, "g").unwrap();
    let status = s.query_budget_status(SCOPE).unwrap();
    assert_eq!(status.unknown_nano, "85");
    assert_eq!(status.total_committed_nano, "85");
    assert!(status.previous_period_unresolved && status.warned_80);
    assert_eq!(
        s.closing_holds(SCOPE, 400).unwrap(),
        ("85".into(), "0".into())
    );
    assert!(
        s.reserve_budget_turn(SCOPE, "new", "turn-1", Some(1), true, 203)
            .is_err()
    );
    assert!(
        s.renew_budget_policy(&owner, SCOPE, 400, 600, 100, 401)
            .is_err()
    );
}

#[test]
fn r2576_out_of_order_exit_cannot_release_the_slot_or_enable_reconciliation() {
    use crate::orchestration::{actor_io::ProcessExitProof, adapters::LivenessState};
    let mut s = OrchestrationStore::open_in_memory("receipt-time").unwrap();
    seed(&mut s, 200);
    s.conn
        .execute("UPDATE dispatches SET state='fenced',fenced_at=200", [])
        .unwrap();
    let proof = ProcessExitProof {
        pid: Some(42),
        exit_code: Some(0),
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
    };
    let count = |s: &OrchestrationStore| {
        s.conn.query_row(
        "SELECT count(*) FROM events WHERE entity_id='d' AND event_type='dispatch.fenced_exit_confirmed'",
        [],|row|row.get::<_,i64>(0)).unwrap()
    };
    s.record_fenced_exit("d", &proof, 199).unwrap();
    assert_eq!(count(&s), 0);
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert!(!s.has_fenced_exit_proof("d").unwrap());
    s.record_fenced_exit("d", &proof, 200).unwrap();
    s.record_fenced_exit("d", &proof, 201).unwrap();
    assert_eq!(count(&s), 1);
    assert_eq!(s.active_slot_count().unwrap(), 0);
    assert!(s.has_fenced_exit_proof("d").unwrap());
}

#[test]
fn r2577_inconsistent_legacy_receipt_cannot_release_a_reconciled_rollover() {
    for (fence, exit, slot, valid) in [
        (Some(200), 199, 0, false),
        (Some(200), 200, 0, true),
        (Some(200), 201, 0, true),
        (Some(200), 201, 1, false),
        (None, 201, 0, false),
        (Some(0), 201, 0, false),
    ] {
        let mut s = OrchestrationStore::open_in_memory("receipt-carry").unwrap();
        let owner = AuthenticatedPrincipal::desktop_human("main", 100);
        seed(&mut s, 200);
        s.conn
            .execute(
                "UPDATE dispatches SET state='fenced',fenced_at=?1,slot_held=?2",
                params![fence, slot],
            )
            .unwrap();
        s.settle_budget_turn(SCOPE, "d", "turn-1", 85, "unknown", 201)
            .unwrap();
        let prior = plan(&s).unwrap().review;
        s.conn
            .execute(
                "INSERT INTO fenced_dispatch_exits(dispatch_id,confirmed_at_ms) VALUES ('d',?1)",
                [exit],
            )
            .unwrap();
        assert_eq!(s.has_fenced_exit_proof("d").unwrap(), valid);
        let fresh = plan(&s).unwrap().review;
        assert_eq!(fresh != prior, valid);
        s.renew_cycle(&owner, SCOPE, 200, 400, 100, 202, Some(&fresh))
            .unwrap();
        assert!(s.query_budget_status(SCOPE).unwrap().blocked);
        s.settle_budget_turn(SCOPE, "d", "turn-1", 12, "settled", 203)
            .unwrap();
        let result = s.query_budget_status(SCOPE).unwrap();
        assert_eq!(result.late_settled_carry_nano, "12");
        assert_eq!(result.previous_period_unresolved, !valid);
        assert_eq!(result.blocked, !valid);
        assert_eq!(
            s.reserve_budget_turn(SCOPE, "next", "turn-1", Some(2), false, 204)
                .is_ok(),
            valid
        );
    }
}
