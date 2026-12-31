//! R36 explicit closed period state machine and real wire boundary.
use super::{
    contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use serde_json::json;

#[test]
fn manual_budget_cycle_renewal_preserves_history_and_late_unknown_holds() {
    let mut s = OrchestrationStore::open_in_memory("cycle-test").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    let scope = "source:codex";
    s.set_budget_policy(scope, 100, Some(200), 100).unwrap();
    s.set_budget_policy("trigger:cycle-test", 100, None, 100)
        .unwrap();
    s.reserve_budget_turn(scope, "d", "t", Some(85), true, 110)
        .unwrap();
    assert!(s.query_budget_status(scope).unwrap().warned_80);
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 150)
            .is_err()
    );
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 200)
            .is_err()
    );
    assert!(
        !s.automation_budget_available(scope, "trigger:cycle-test", "Codex", 1, 200)
            .unwrap()
    );
    assert!(s.set_budget_policy(scope, 100, Some(400), 200).is_err());
    s.settle_budget_turn(scope, "d", "t", 0, "unknown", 200)
        .unwrap();
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 200)
            .is_err()
    );
    s.settle_budget_turn(scope, "d", "t", 85, "settled", 201)
        .unwrap();
    let detached = AuthenticatedPrincipal::desktop_human("detached", 201);
    assert!(
        s.renew_budget_policy(&detached, scope, 200, 400, 100, 201)
            .is_err()
    );
    assert!(
        s.renew_budget_policy(&owner, scope, 199, 400, 100, 201)
            .is_err()
    );
    let new = s
        .renew_budget_policy(&owner, scope, 200, 400, 100, 201)
        .unwrap();
    assert_eq!(new.settled_nano, "0");
    assert_eq!(new.historical_settled_nano, "85");
    assert!(!new.warned_80);
    assert!(
        s.automation_budget_available(scope, "trigger:cycle-test", "Codex", 80, 201)
            .unwrap()
    );
    assert_eq!(s.budget_cycle_history(scope).unwrap().len(), 1);
    assert!(
        s.conn
            .execute(
                "UPDATE budget_cycle_rollovers SET previous_limit_nano='0'",
                []
            )
            .is_err()
    );
    assert!(
        s.conn
            .execute("DELETE FROM budget_cycle_rollovers", [])
            .is_err()
    );
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 500, 100, 202)
            .is_err()
    );
    assert!(
        s.reserve_budget_turn(scope, "d", "t", Some(1), true, 202)
            .is_err()
    );
    s.reserve_budget_turn(scope, "new", "t", Some(80), true, 202)
        .unwrap();
    assert!(s.query_budget_status(scope).unwrap().warned_80);
    // A late reclassification must block the current period, even where the
    // old reservation had been completely settled when the cycle closed.
    s.conn.execute("UPDATE budget_reservations SET state='unknown',settled_nano=NULL WHERE dispatch_id='d'",[]).unwrap();
    let current = s.query_budget_status(scope).unwrap();
    assert!(current.previous_period_unresolved);
    assert_eq!(current.unknown_nano, "85");
    assert!(
        !s.automation_budget_available(scope, "trigger:cycle-test", "Codex", 1, 203)
            .unwrap()
    );
    assert!(
        s.reserve_budget_turn(scope, "third", "t", Some(1), true, 203)
            .is_err()
    );
    s.settle_budget_turn(scope, "d", "t", 90, "settled", 204)
        .unwrap();
    let current = s.query_budget_status(scope).unwrap();
    assert!(!current.previous_period_unresolved);
    assert_eq!(current.historical_settled_nano, "90");
    assert_eq!(current.late_settled_carry_nano, "5");
    assert_eq!(current.total_committed_nano, "85");
    assert!(
        s.automation_budget_available(scope, "trigger:cycle-test", "Codex", 15, 204)
            .unwrap()
    );
    assert!(
        !s.automation_budget_available(scope, "trigger:cycle-test", "Codex", 16, 204)
            .unwrap()
    );
    s.settle_budget_turn(scope, "new", "t", 70, "settled", 205)
        .unwrap();
    let newest = s
        .renew_budget_policy(&owner, scope, 400, 600, 50, 400)
        .unwrap();
    assert_eq!(newest.historical_settled_nano, "160");
    assert_eq!(newest.settled_nano, "0");
    assert_eq!(newest.late_settled_carry_nano, "0");
    assert_eq!(s.budget_cycle_history(scope).unwrap().len(), 2);
}

#[test]
fn explicit_budget_cycle_wire_rejects_stale_or_other_window_and_keeps_original_deadline() {
    let service = OrchestrationService::open_in_memory("cycle-wire").unwrap();
    // Use real current deadline relative to the service authorization clock.
    let now = now_ms();
    let old = now - 100;
    let next = now + 60_000;
    service
        .commit(|s| s.set_budget_policy("source:codex", 100, Some(old), old - 100))
        .unwrap();
    let request = |id: &str, actor: &AuthenticatedPrincipal, p: serde_json::Value| {
        service.execute(
            actor,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: "budget.set".into(),
                params: p,
            },
        )
    };
    let main = AuthenticatedPrincipal::desktop_human("main", now);
    let detached = AuthenticatedPrincipal::desktop_human("detached", now);
    let p = json!({"scopeKey":"source:codex","limitNano":"100","resetAtMs":next,"renewExpectedResetAtMs":old});
    assert!(!request("detached", &detached, p.clone()).ok);
    assert!(
        !request(
            "ordinary",
            &main,
            json!({"scopeKey":"source:codex","limitNano":"100","resetAtMs":next})
        )
        .ok
    );
    assert!(!request("stale",&main,json!({"scopeKey":"source:codex","limitNano":"100","resetAtMs":next,"renewExpectedResetAtMs":old-1})).ok);
    assert!(
        !request(
            "omitted",
            &main,
            json!({"scopeKey":"source:codex","limitNano":"100"})
        )
        .ok
    );
    assert!(
        !request(
            "null-reset",
            &main,
            json!({"scopeKey":"source:codex","limitNano":"100","resetAtMs":null})
        )
        .ok
    );
    assert!(
        !request(
            "malformed",
            &main,
            json!({"scopeKey":"source:codex","limitNano":"100","resetAtMs":next.to_string()})
        )
        .ok
    );
    assert!(!request("combined",&main,json!({"scopeKey":"source:codex","limitNano":"100","resetAtMs":next,"renewExpectedResetAtMs":old,"turnNano":"10","turnMode":"strict"})).ok);
    let ok = request("renew", &main, p.clone());
    assert!(ok.ok, "{:?}", ok.error);
    assert_eq!(ok.result.as_ref().unwrap()["resetAtMs"], next);
    assert_eq!(
        ok.result.as_ref().unwrap()["closedPeriods"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(request("renew", &main, p.clone()).ok); // same idempotency receipt
    assert!(!request("second", &main, p).ok);
    let snapshot = service
        .with_store(|s| {
            s.query_budget_status("source:codex")
                .map_err(|e| e.message_key)
        })
        .unwrap();
    assert_eq!(snapshot.reset_at_ms, Some(next));

    // The normal per-turn Run configuration runs in the same writer
    // transaction as the policy update. An expired-period denial must roll
    // back task changes and any wakeup attempts, not just the policy row.
    service.commit(|s| {
        s.conn.execute_batch("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)VALUES('r','p','main','objective','human','codex','v1','active',1);
          INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)VALUES('t','r','task','codex','main','{}','[]','queued',1,1);").unwrap();
        s.set_budget_policy("run:r",100,Some(old),old-1)
    }).unwrap();
    let denied = request(
        "turn-edit-expired",
        &main,
        json!({"scopeKey":"run:r","limitNano":"100","turnNano":"10","turnMode":"reserve"}),
    );
    assert!(!denied.ok);
    assert_eq!(
        denied.error.unwrap().message_key,
        "orch.error.budgetResetRequired"
    );
    assert_eq!(
        service
            .with_store(|s| s
                .conn
                .query_row("SELECT spec_json FROM tasks WHERE id='t'", [], |r| r
                    .get::<_, String>(0))
                .map_err(|e| e.to_string()))
            .unwrap(),
        "{}"
    );
}

#[test]
fn legacy_mixed_period_and_encoded_composite_renewal_never_rewrite_history() {
    let mut s = OrchestrationStore::open_in_memory("cycle-legacy").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    s.set_budget_policy("scope", 100, Some(200), 100).unwrap();
    s.reserve_budget_turn("scope", "d", "t", Some(20), true, 110)
        .unwrap();
    s.settle_budget_turn("scope", "d", "t", 20, "settled", 120)
        .unwrap();
    // Simulate an old writer changing a deadline after reserving.
    s.conn
        .execute(
            "UPDATE budget_reservations SET reset_at_ms=180 WHERE dispatch_id='d'",
            [],
        )
        .unwrap();
    assert!(
        s.renew_budget_policy(&owner, "scope", 200, 400, 100, 201)
            .is_err()
    );
    assert_eq!(s.query_budget_status("scope").unwrap().settled_nano, "20");
    let scope =
        super::budget_store::build_budget_scope_key("account", "codex", "local", "*", Some(200));
    s.set_budget_policy(&scope, 100, None, 100).unwrap();
    assert!(
        s.renew_budget_policy(&owner, &scope, 200, 400, 100, 201)
            .is_err()
    );
    assert!(
        s.reserve_budget_turn(&scope, "new", "t", Some(1), true, 201)
            .is_err()
    );
}

#[test]
fn budget_cycle_backup_and_reopen_preserve_closed_history() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("live.db");
    let backup = dir.path().join("backup.db");
    let now = now_ms();
    let old = now - 10_000;
    let next = now + 86_400_000;
    let scope = "source:codex";
    let mut s = OrchestrationStore::open(&source, "cycle-backup").unwrap();
    // Model the documented compatible v13 source fixture. All existing tables
    // and usage rows stay as-is; only the new empty cycle tables are absent.
    s.conn
        .execute_batch("DROP TABLE budget_cycle_baselines; DROP TABLE budget_cycle_rollovers; PRAGMA user_version=13;")
        .unwrap();
    s.conn.execute("INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,settled_nano,state,reset_at_ms,warned_80,updated_at_ms)VALUES(?1,'__policy__','__policy__','100','0','0','policy',?2,0,?3)",rusqlite::params![scope,old,old-1]).unwrap();
    s.conn.execute("INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,settled_nano,state,reset_at_ms,warned_80,updated_at_ms)VALUES(?1,'d','t','100','40','30','settled',?2,0,?3)",rusqlite::params![scope,old,old-1]).unwrap();
    drop(s);
    {
        let read_only = OrchestrationStore::open_read_only(&source, "v13-reader").unwrap();
        assert_eq!(
            read_only.query_budget_status(scope).unwrap().settled_nano,
            "30"
        );
        assert!(read_only.budget_cycle_history(scope).unwrap().is_empty());
        assert_eq!(
            read_only
                .conn
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
                .unwrap(),
            13
        );
    }
    let mut s = OrchestrationStore::open(&source, "cycle-migrated").unwrap();
    assert_eq!(s.query_budget_status(scope).unwrap().settled_nano, "30");
    let owner = AuthenticatedPrincipal::desktop_human("main", now);
    s.renew_budget_policy(&owner, scope, old, next, 100, now)
        .unwrap();
    s.backup_to_path(&backup).unwrap();
    drop(s);
    for path in [&source, &backup] {
        let mut reopened = OrchestrationStore::open(path, "cycle-reopened").unwrap();
        let status = reopened.query_budget_status(scope).unwrap();
        assert_eq!(status.reset_at_ms, Some(next));
        assert_eq!(status.historical_settled_nano, "30");
        assert_eq!(status.settled_nano, "0");
        assert_eq!(status.late_settled_carry_nano, "0");
        assert_eq!(reopened.budget_cycle_history(scope).unwrap().len(), 1);
        assert!(
            reopened
                .renew_budget_policy(&owner, scope, old, next + 1, 100, now)
                .is_err()
        );
    }
}

#[test]
fn manual_budget_cycle_refuses_billable_live_dispatch_without_reservation_and_frozen_run() {
    let mut s = OrchestrationStore::open_in_memory("cycle-live").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    s.conn.execute_batch("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)VALUES('r','p','main','objective','human','codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)VALUES('t','r','task','codex','main','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,submission,created_at)VALUES('d','t',1,'codex','local','wt','g','active','sent_unobserved',1);").unwrap();
    let scope = "run:r";
    // Installed after launch: there is deliberately no budget reservation for d.
    s.set_budget_policy(scope, 100, Some(200), 100).unwrap();
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 200)
            .is_err()
    );
    s.conn
        .execute(
            "UPDATE dispatches SET state='fenced',fenced_at=200 WHERE id='d'",
            [],
        )
        .unwrap();
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 200)
            .is_err()
    );
    s.conn.execute("UPDATE dispatches SET state='settled',settled_at=201,submission='observed' WHERE id='d'",[]).unwrap();
    s.conn
        .execute("UPDATE runs SET state='frozen' WHERE id='r'", [])
        .unwrap();
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 201)
            .is_err()
    );
    s.conn
        .execute("UPDATE runs SET state='active' WHERE id='r'", [])
        .unwrap();
    assert_eq!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 201)
            .unwrap()
            .reset_at_ms,
        Some(400)
    );
}

#[test]
fn historical_cycle_cost_changes_count_positive_deltas_without_negative_credit_or_turn_replay() {
    let mut s = OrchestrationStore::open_in_memory("cycle-deltas").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    let scope = "source:codex";
    s.set_budget_policy(scope, 100, Some(200), 100).unwrap();
    // Omitted reset in an ordinary limit edit must retain the period.
    s.set_budget_policy(scope, 100, None, 105).unwrap();
    assert_eq!(s.query_budget_status(scope).unwrap().reset_at_ms, Some(200));
    assert!(s.set_budget_policy(scope, 200, Some(400), 106).is_err());
    for (dispatch, amount, outcome) in [
        ("up", 20, "settled"),
        ("down", 30, "settled"),
        ("released", 0, "cancelled"),
    ] {
        s.reserve_budget_turn(scope, dispatch, "turn", Some(amount.max(1)), true, 110)
            .unwrap();
        s.settle_budget_turn(scope, dispatch, "turn", amount, outcome, 120)
            .unwrap();
    }
    s.renew_budget_policy(&owner, scope, 200, 400, 100, 201)
        .unwrap();
    assert!(
        s.reserve_budget_turn(scope, "released", "turn", Some(1), true, 202)
            .is_err()
    );
    // Simulate actual late usage corrections written by budget reconciliation.
    s.conn.execute_batch("UPDATE budget_reservations SET settled_nano='40' WHERE dispatch_id='up';
      UPDATE budget_reservations SET settled_nano='10' WHERE dispatch_id='down';
      UPDATE budget_reservations SET state='settled',settled_nano='6' WHERE dispatch_id='released';").unwrap();
    let status = s.query_budget_status(scope).unwrap();
    assert_eq!(status.historical_settled_nano, "56");
    assert_eq!(status.late_settled_carry_nano, "26");
    assert_eq!(status.total_committed_nano, "26");
    assert!(
        s.reserve_budget_turn(scope, "too-costly", "turn", Some(75), true, 203)
            .is_err()
    );
    s.reserve_budget_turn(scope, "current", "turn", Some(74), true, 203)
        .unwrap();
    s.settle_budget_turn(scope, "current", "turn", 74, "settled", 204)
        .unwrap();
    // A later renewal explicitly acknowledges the prior positive deltas.
    s.renew_budget_policy(&owner, scope, 400, 600, 100, 400)
        .unwrap();
    let status = s.query_budget_status(scope).unwrap();
    assert_eq!(status.historical_settled_nano, "130");
    assert_eq!(status.late_settled_carry_nano, "0");
    assert_eq!(status.total_committed_nano, "0");
    // Missing accounting baseline is corruption, never free capacity.
    s.conn
        .execute(
            "DELETE FROM budget_cycle_baselines WHERE dispatch_id='up'",
            [],
        )
        .unwrap();
    assert!(s.query_budget_status(scope).is_err());
    assert!(
        s.reserve_budget_turn(scope, "new", "turn", Some(1), true, 401)
            .is_err()
    );
}

#[test]
fn budget_cycle_renewal_rolls_back_archive_and_baselines_when_publish_fails() {
    let mut s = OrchestrationStore::open_in_memory("cycle-rollback").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    let scope = "source:codex";
    s.set_budget_policy(scope, 100, Some(200), 100).unwrap();
    s.reserve_budget_turn(scope, "d", "turn", Some(85), true, 101)
        .unwrap();
    s.settle_budget_turn(scope, "d", "turn", 80, "settled", 102)
        .unwrap();
    s.conn.execute_batch("CREATE TRIGGER injected_cycle_failure BEFORE UPDATE OF reset_at_ms ON budget_reservations
       WHEN OLD.state='policy' BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 201)
            .is_err()
    );
    assert_eq!(s.query_budget_status(scope).unwrap().reset_at_ms, Some(200));
    assert!(s.query_budget_status(scope).unwrap().warned_80);
    assert_eq!(s.query_budget_status(scope).unwrap().settled_nano, "80");
    assert!(s.budget_cycle_history(scope).unwrap().is_empty());
    assert_eq!(
        s.conn
            .query_row("SELECT count(*) FROM budget_cycle_baselines", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    s.conn
        .execute_batch("DROP TRIGGER injected_cycle_failure;")
        .unwrap();
    assert_eq!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 201)
            .unwrap()
            .reset_at_ms,
        Some(400)
    );
}

#[test]
fn r42_unrelated_historical_fence_does_not_block_budget_renewal() {
    let mut s = OrchestrationStore::open_in_memory("r42-fenced-scope").unwrap();
    let principal = AuthenticatedPrincipal::desktop_human("main", 100);
    s.conn.execute_batch("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at) VALUES('r','p','main','objective','human','codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at) VALUES('t','r','task','codex','main','{}','[]','failed',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,submission,fenced_at,created_at) VALUES('d','t',1,'codex','local','wt','g','fenced','sent_unobserved',200,1);").unwrap();
    s.set_budget_policy("source:claude-code", 100, Some(200), 100)
        .unwrap();
    s.set_budget_policy("source:codex", 100, Some(200), 100)
        .unwrap();
    assert!(
        s.renew_budget_policy(&principal, "source:codex", 200, 400, 100, 201)
            .is_err()
    );
    assert_eq!(
        s.renew_budget_policy(&principal, "source:claude-code", 200, 400, 100, 201)
            .unwrap()
            .reset_at_ms,
        Some(400)
    );
}

#[test]
fn r42_verified_fenced_exit_and_cost_reconciliation_are_independent() {
    use super::{
        actor_io::ProcessExitProof,
        adapters::LivenessState,
        contract::{CreateRunParams, CreateTaskParams},
        usage_ledger::CanonicalUsageInput,
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("r42-recovery.db");
    let mut s = OrchestrationStore::open(&file, "r42-exit").unwrap();
    let scope = "source:claude-code";
    let owner = AuthenticatedPrincipal::desktop_human("main", 100);
    let (run, _) = s
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "project".into(),
                base_ref: "main".into(),
                objective: "fixture".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            100,
        )
        .unwrap();
    s.set_budget_policy(scope, 100, Some(200), 101).unwrap();
    s.create_task(
        &CreateTaskParams {
            run_id: run,
            title: "fixture".into(),
            agent_id: "Claude Code".into(),
            parent_task_id: None,
            depends_on: vec![],
            spec: json!({"estimatedTurnNano":"20","turnMode":"strict"}),
            requested_scope: vec!["worktree:read".into()],
            branch: None,
        },
        102,
    )
    .unwrap();
    let claim = s.claim_next(103).unwrap().unwrap();
    let epoch = claim.epoch;
    let dispatch = claim.dispatch_id;
    s.mark_dispatch_active(&dispatch, 104).unwrap();
    s.conn.execute(
        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
         VALUES('fenced-cost-session',?1,'claude-code','fixture','local-fixture','fixture-session','worktree',104)",
        [&dispatch],
    ).unwrap();
    s.record_reservation_request_link(
        &dispatch,
        "turn-1",
        Some("turn-1"),
        Some("native-turn-1"),
        Some("req-1"),
        104,
    )
    .unwrap();
    let unverified = ProcessExitProof {
        pid: Some(123),
        exit_code: None,
        confirmed_exited: false,
        liveness: LivenessState::Unverifiable,
    };
    s.fence_stopped_actor(&dispatch, Some(epoch), &unverified, 105)
        .unwrap();
    assert_eq!(
        s.stopped_actor_state(&dispatch, Some(epoch)).unwrap(),
        "fenced"
    );
    assert_eq!(s.query_budget_status(scope).unwrap().unknown_nano, "20");
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 201)
            .is_err()
    );
    s.fence_stopped_actor(&dispatch, Some(epoch), &unverified, 202)
        .unwrap();
    assert!(!s.has_fenced_exit_proof(&dispatch).unwrap());
    let exit = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        ..unverified
    };
    assert!(
        s.fence_stopped_actor(&dispatch, Some(epoch + 1), &exit, 203)
            .is_err()
    );
    s.fence_stopped_actor(&dispatch, None, &exit, 203).unwrap();
    assert!(!s.has_fenced_exit_proof(&dispatch).unwrap());
    s.fence_stopped_actor(&dispatch, Some(epoch), &exit, 203)
        .unwrap();
    s.fence_stopped_actor(&dispatch, Some(epoch), &exit, 204)
        .unwrap();
    assert!(s.has_fenced_exit_proof(&dispatch).unwrap());
    let receipt_time: i64 = s
        .conn
        .query_row(
            "SELECT confirmed_at_ms FROM fenced_dispatch_exits WHERE dispatch_id=?1",
            [&dispatch],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(receipt_time, 203);
    assert_eq!(
        s.stopped_actor_state(&dispatch, Some(epoch)).unwrap(),
        "fenced"
    );
    assert_eq!(s.active_slot_count().unwrap(), 0);
    assert_eq!(s.query_budget_status(scope).unwrap().unknown_nano, "20");
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 204)
            .is_err()
    );
    drop(s);
    let mut s = OrchestrationStore::open(&file, "r42-exit").unwrap();
    assert!(s.has_fenced_exit_proof(&dispatch).unwrap());
    // Realtime/partial rows may establish an observed floor, not the final
    // charge for the complete fenced turn. Even an exact priced request does
    // not prove that no further billable requests existed.
    let mut item = CanonicalUsageInput {
        record_key: "r42-usage".into(),
        source_kind: "realtime_provisional".into(),
        provider_instance: "claude-code".into(),
        account_scope: "local-fixture".into(),
        model: "claude-sonnet-4".into(),
        session_id: "fixture-session".into(),
        turn_id: Some("turn-1".into()),
        request_id: Some("req-1".into()),
        dispatch_id: Some(dispatch.clone()),
        category: "primary".into(),
        non_cached_input: 10,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 5,
        reasoning: 0,
        usage_quality: "provisional".into(),
        reported_cost_nano: None,
        observed_at_ms: 104,
        correction_reason: None,
    };
    s.upsert_canonical_usage(&item, 205).unwrap();
    assert_eq!(s.query_budget_status(scope).unwrap().unknown_nano, "20");
    assert_eq!(s.query_budget_status(scope).unwrap().settled_nano, "0");
    item.source_kind = "claude_jsonl".into();
    item.usage_quality = "confirmed".into();
    s.upsert_canonical_usage(&item, 206).unwrap();
    assert_eq!(s.query_budget_status(scope).unwrap().unknown_nano, "20");
    item.reported_cost_nano = Some(17);
    s.upsert_canonical_usage(&item, 207).unwrap();
    assert_eq!(s.query_budget_status(scope).unwrap().unknown_nano, "20");
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 207)
            .is_err()
    );

    // Simulate v16's previously released partial charge. Its old price
    // window and ledger row are retained; reopening v17 restores the hold
    // rather than manufacturing a final receipt from historical evidence.
    s.conn.execute("UPDATE budget_reservations SET state='settled', settled_nano='17' WHERE dispatch_id=?1", [&dispatch]).unwrap();
    s.conn
        .execute_batch(
            "DROP TABLE fenced_turn_final_costs;
             ALTER TABLE usage_records DROP COLUMN cache_write_basis;
             ALTER TABLE usage_records DROP COLUMN messages_tier;
             ALTER TABLE usage_records DROP COLUMN messages_speed;
             ALTER TABLE usage_records DROP COLUMN messages_thinking_at;
             PRAGMA user_version=16;",
        )
        .unwrap();
    drop(s);
    let mut s = OrchestrationStore::open(&file, "r42-exit").unwrap();
    assert_eq!(s.query_budget_status(scope).unwrap().unknown_nano, "20");
    assert!(
        s.renew_budget_policy(&owner, scope, 200, 400, 100, 208)
            .is_err()
    );

    // A trusted complete turn receipt (not a process or request-level
    // observation) is the only new evidence that releases this hold.
    let mut receipt = super::budget_reconcile::VerifiedFencedTurnCost {
        dispatch: &dispatch,
        reservation_turn: "turn-1",
        provider: "claude-code",
        native_session: "fixture-session",
        native_turn: "wrong-native-turn",
        receipt_id: "fixture-final-invoice-item",
        revision: 1,
        amount_nano: 17,
    };
    assert!(s.record_verified_fenced_turn_cost(&receipt, 209).is_err());
    assert_eq!(s.query_budget_status(scope).unwrap().unknown_nano, "20");
    receipt.native_turn = "native-turn-1";
    s.record_verified_fenced_turn_cost(&receipt, 210).unwrap();
    s.record_verified_fenced_turn_cost(&receipt, 211).unwrap();
    assert_eq!(s.query_budget_status(scope).unwrap().settled_nano, "17");
    let latest = s
        .renew_budget_policy(&owner, scope, 200, 400, 100, 212)
        .unwrap();
    assert_eq!(latest.historical_settled_nano, "17");
    assert_eq!(
        s.conn
            .query_row(
                "SELECT state FROM dispatches WHERE id=?1",
                [&dispatch],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "fenced"
    );

    // The next period has not yet crossed 80%. Only the late correction
    // to the prior period takes committed spending to the boundary.
    s.reserve_budget_turn(scope, "new-period", "next", Some(75), true, 212)
        .unwrap();
    assert!(!s.query_budget_status(scope).unwrap().warned_80);
    receipt.revision = 2;
    receipt.amount_nano = 22;
    s.record_verified_fenced_turn_cost(&receipt, 213).unwrap();
    let corrected = s.query_budget_status(scope).unwrap();
    assert!(corrected.warned_80);
    assert_eq!(corrected.total_committed_nano, "80");
    s.settle_budget_turn(scope, "new-period", "next", 0, "cancelled", 213)
        .unwrap();
    assert_eq!(corrected.historical_settled_nano, "22");
    assert_eq!(corrected.late_settled_carry_nano, "5");
    drop(s);
    let mut s = OrchestrationStore::open(&file, "r42-exit").unwrap();
    assert_eq!(
        s.query_budget_status(scope)
            .unwrap()
            .late_settled_carry_nano,
        "5"
    );
    receipt.revision = 1;
    receipt.amount_nano = 17;
    assert!(s.record_verified_fenced_turn_cost(&receipt, 214).is_err());
    // A later, larger attributed partial charge contradicts the saved total.
    // Restore the prior-cycle hold until a new final receipt resolves it.
    item.reported_cost_nano = Some(25);
    item.correction_reason = Some("provider-reconciliation".into());
    s.upsert_canonical_usage(&item, 215).unwrap();
    let unresolved = s.query_budget_status(scope).unwrap();
    assert_eq!(unresolved.unknown_nano, "25");
    assert!(unresolved.previous_period_unresolved);
    assert!(
        s.renew_budget_policy(&owner, scope, 400, 600, 100, 401)
            .is_err()
    );
    receipt.revision = 3;
    receipt.amount_nano = 30;
    s.record_verified_fenced_turn_cost(&receipt, 402).unwrap();
    let resolved = s.query_budget_status(scope).unwrap();
    assert_eq!(resolved.unknown_nano, "0");
    assert_eq!(resolved.historical_settled_nano, "30");
    assert_eq!(resolved.late_settled_carry_nano, "13");
    assert!(!resolved.previous_period_unresolved);
    // A later association with another native turn invalidates the single-turn
    // receipt even if that second turn has no usage record yet.
    s.record_reservation_request_link(
        &dispatch,
        "turn-1",
        Some("turn-1"),
        Some("native-turn-2"),
        Some("req-2"),
        403,
    )
    .unwrap();
    assert!(
        s.query_budget_status(scope)
            .unwrap()
            .previous_period_unresolved
    );
    assert_ne!(s.query_budget_status(scope).unwrap().unknown_nano, "0");
    receipt.revision = 4;
    receipt.amount_nano = 100;
    assert!(s.record_verified_fenced_turn_cost(&receipt, 404).is_err());
    assert!(
        s.renew_budget_policy(&owner, scope, 400, 600, 100, 405)
            .is_err()
    );
    drop(s);
    let s = OrchestrationStore::open(&file, "r42-exit").unwrap();
    assert!(
        s.query_budget_status(scope)
            .unwrap()
            .previous_period_unresolved
    );
}
