//! Budget reservation, R3-08 storm-prevention, and R3-11 multi-scope/per-turn settlement tests.

use super::*;
use crate::orchestration::contract::{
    CreateRunParams, CreateTaskParams, WorkerDoneParams, WorkerOutcome,
};
use crate::orchestration::usage_ledger::CanonicalUsageInput;

#[test]
fn persistent_budget_enforces_80_once_strict_unbounded_unknown_retention_and_reopen_idempotency() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("budget.db");
    let scope = build_budget_scope_key("acct-1", "claude", "local", "run-1", Some(1_900_000_000));
    {
        let mut store = OrchestrationStore::open(&db, "gen-b").unwrap();
        store
            .set_budget_policy(&scope, 1_000, Some(1_900_000_000), 1_000)
            .unwrap();

        assert_eq!(
            store
                .reserve_budget_turn(&scope, "d1", "t0", None, true, 1_010)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );

        let r1 = store
            .reserve_budget_turn(&scope, "d1", "t1", Some(850), true, 1_020)
            .unwrap();
        assert!(r1.newly_warned_80);
        assert!(!r1.idempotent_replay);

        let r1_dup = store
            .reserve_budget_turn(&scope, "d1", "t1", Some(850), true, 1_025)
            .unwrap();
        assert!(r1_dup.idempotent_replay);
        assert!(!r1_dup.newly_warned_80);

        assert_eq!(
            store
                .reserve_budget_turn(&scope, "d2", "t1", Some(200), true, 1_030)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );

        assert!(
            store
                .settle_budget_turn(&scope, "d1", "t1", 0, "unknown", 1_040)
                .unwrap()
        );
    }

    let mut reopened = OrchestrationStore::open(&db, "gen-b").unwrap();
    let st = reopened.query_budget_status(&scope).unwrap();
    assert_eq!(st.unknown_nano, "850");
    assert!(st.warned_80);

    assert!(
        reopened
            .settle_budget_turn(&scope, "d1", "t1", 500, "settled", 2_000)
            .unwrap()
    );
    assert!(
        !reopened
            .settle_budget_turn(&scope, "d1", "t1", 500, "settled", 2_010)
            .unwrap()
    );

    let r2 = reopened
        .reserve_budget_turn(&scope, "d2", "t1", Some(400), true, 2_020)
        .unwrap();
    assert!(!r2.newly_warned_80);

    assert!(
        reopened
            .settle_budget_turn(&scope, "d2", "t1", 0, "cancelled", 2_030)
            .unwrap()
    );
    let final_st = reopened.query_budget_status(&scope).unwrap();
    assert_eq!(final_st.settled_nano, "500");
    assert_eq!(final_st.reserved_nano, "0");
}

#[test]
fn r3_08_budget_blocked_emits_once_no_feedback_storm_and_unblocks_only_on_budget_change() {
    let mut store = OrchestrationStore::open_in_memory("gen-r308").unwrap();
    let (run_tight, _) = store
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "p1".into(),
                base_ref: "main".into(),
                objective: "Tight".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1_000,
        )
        .unwrap();
    let (run_ok, _) = store
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "p2".into(),
                base_ref: "main".into(),
                objective: "Funded".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1_001,
        )
        .unwrap();
    store
        .set_budget_policy(&format!("run:{run_tight}"), 100, None, 1_002)
        .unwrap();
    store
        .set_budget_policy(&format!("run:{run_ok}"), 1_000, None, 1_002)
        .unwrap();

    let (t_over, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_tight.clone(),
                title: "Over budget".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({ "estimatedTurnNano": "500", "strictBudget": true }),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_010,
        )
        .unwrap();
    let (t_ok, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_ok.clone(),
                title: "Within budget".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({ "estimatedTurnNano": "300", "strictBudget": true }),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_011,
        )
        .unwrap();

    // First claim skips t_over (recording ONE budget.blocked transition) and claims funded t_ok!
    let claimed = store.claim_next(1_020).unwrap().expect("funded run claims");
    assert_eq!(claimed.task_id, t_ok);

    // 50 repeated claim ticks while run_tight remains over budget MUST NOT emit more events!
    for i in 0..50 {
        assert!(store.claim_next(1_030 + i).unwrap().is_none());
    }
    let blocked_event_count: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE event_type = 'budget.blocked'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        blocked_event_count, 1,
        "budget.blocked must emit ONLY once on transition, never looping!"
    );

    // Increasing budget unblocks t_over so it claims cleanly!
    store
        .set_budget_policy(&format!("run:{run_tight}"), 1_000, None, 2_000)
        .unwrap();
    let now_claimed = store
        .claim_next(2_010)
        .unwrap()
        .expect("unblocked task must claim after budget increase");
    assert_eq!(now_claimed.task_id, t_over);
}

#[test]
fn r3_11_simultaneous_account_and_run_budgets_strict_unbounded_and_per_turn_settlement() {
    let mut store = OrchestrationStore::open_in_memory("gen-r311").unwrap();
    let (run_id, _) = store
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "p-multi".into(),
                base_ref: "main".into(),
                objective: "Multi-scope".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1_000,
        )
        .unwrap();

    // Account ceiling = 500, Run ceiling = 2000. Both must be checked simultaneously!
    store
        .set_budget_policy("account:acct-a", 500, None, 1_005)
        .unwrap();
    store
        .set_budget_policy(&format!("run:{run_id}"), 2_000, None, 1_005)
        .unwrap();

    // Task missing estimatedTurnNano with budget configured MUST be rejected (not reserved as 1 nano!).
    let (_t_no_est, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Missing estimate".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({ "accountScope": "acct-a" }),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_010,
        )
        .unwrap();
    assert!(store.claim_next(1_015).unwrap().is_none());

    // Task requesting 600 fits Run (2000) but exceeds Account (500) -> MUST reject BOTH cleanly (0 reserved on Run)!
    let (_t_exceed_acct, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Exceeds account".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({ "accountScope": "acct-a", "estimatedTurnNano": "600" }),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_020,
        )
        .unwrap();
    assert!(store.claim_next(1_025).unwrap().is_none());
    assert_eq!(
        store
            .query_budget_status(&format!("run:{run_id}"))
            .unwrap()
            .reserved_nano,
        "0"
    );

    // Task requesting 200 fits BOTH Account and Run; reserve 2 turns and settle per-turn accurately!
    let (t_fit, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Multi turn".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({ "accountScope": "acct-a", "estimatedTurnNano": "200" }),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_030,
        )
        .unwrap();
    let c = store.claim_next(1_035).unwrap().unwrap();
    assert_eq!(c.task_id, t_fit);
    // Reserve a second turn on the same dispatch across BOTH scopes.
    assert!(
        store
            .reserve_dispatch_budget_if_configured(
                &run_id,
                &t_fit,
                &c.dispatch_id,
                "resume-2",
                1_040
            )
            .unwrap()
    );
    assert_eq!(
        store
            .query_budget_status("account:acct-a")
            .unwrap()
            .reserved_nano,
        "400"
    );
    assert_eq!(
        store
            .query_budget_status(&format!("run:{run_id}"))
            .unwrap()
            .reserved_nano,
        "400"
    );

    // Record exact per-turn usage: turn-1 = 120, resume-2 = 180 (total 300, NOT 300 + 200!).
    for (tid, cost) in [("turn-1", 120u128), ("resume-2", 180u128)] {
        store
            .upsert_canonical_usage(
                &CanonicalUsageInput {
                    record_key: format!("claude:acct-a:s1:{tid}"),
                    source_kind: "claude_jsonl".into(),
                    provider_instance: "Claude Code".into(),
                    account_scope: "acct-a".into(),
                    model: "claude-sonnet-4".into(),
                    session_id: "s1".into(),
                    turn_id: Some(tid.into()),
                    request_id: Some(tid.into()),
                    dispatch_id: Some(c.dispatch_id.clone()),
                    category: "primary".into(),
                    non_cached_input: 10,
                    cache_read: 0,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                    output: 5,
                    reasoning: 0,
                    usage_quality: "confirmed".into(),
                    reported_cost_nano: Some(cost),
                    observed_at_ms: 1_045,
                    correction_reason: None,
                },
                1_045,
            )
            .unwrap();
    }

    store.mark_dispatch_active(&c.dispatch_id, 1_046).unwrap();
    store
        .worker_done(
            &WorkerDoneParams {
                task_id: t_fit,
                dispatch_id: c.dispatch_id.clone(),
                revision: "2".into(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec![],
            },
            1_050,
        )
        .unwrap();
    store.confirm_stop(&c.dispatch_id, 1_060).unwrap();

    assert_eq!(
        store
            .query_budget_status("account:acct-a")
            .unwrap()
            .settled_nano,
        "300"
    );
    assert_eq!(
        store
            .query_budget_status(&format!("run:{run_id}"))
            .unwrap()
            .settled_nano,
        "300"
    );
}

#[test]
fn r3_11_cross_source_usage_handles_same_session_accounts_out_of_order_and_multi_turn_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("orchestration.db");
    let run_id: String;
    let task_id: String;
    let dispatch_id: String;

    {
        let mut store = OrchestrationStore::open(&db_path, "gen-r311-restart").unwrap();
        let (rid, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "p-cross".into(),
                    base_ref: "main".into(),
                    objective: "Cross-source & restart".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
            .unwrap();
        run_id = rid;
        store
            .set_budget_policy("account:acct-a", 1_000, None, 1_001)
            .unwrap();
        let (tid, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Multi-turn persistent".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "accountScope": "acct-a", "estimatedTurnNano": "200" }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                1_002,
            )
            .unwrap();
        task_id = tid;
        let claimed = store.claim_next(1_005).unwrap().unwrap();
        dispatch_id = claimed.dispatch_id;
        store
            .reserve_dispatch_budget_if_configured(&run_id, &task_id, &dispatch_id, "turn-2", 1_006)
            .unwrap();

        // Retain the provider's actual session and request-to-turn bindings
        // across the crash. Same-looking usage IDs alone cannot prove these.
        store.mark_dispatch_active(&dispatch_id, 1_007).unwrap();
        store.conn.execute(
            "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
             VALUES('r311-session',?1,'claude-code','fixture','local-fixture','shared-sess','worktree',1007)",
            [&dispatch_id],
        ).unwrap();
        for (turn, request) in [("turn-1", "req-1"), ("turn-2", "req-2")] {
            store
                .record_reservation_request_link(
                    &dispatch_id,
                    turn,
                    Some(turn),
                    Some(turn),
                    Some(request),
                    1_008,
                )
                .unwrap();
        }

        // 1. Same session_id ("shared-sess") across two accounts & two providers must NOT merge.
        for (key, prov, acct, disp) in [
            (
                "rt:a:shared:req-1",
                "claude-code",
                "acct-a",
                Some(dispatch_id.clone()),
            ),
            (
                "rt:b:shared:req-1",
                "claude-code",
                "acct-b",
                Some("disp-other-acct".into()),
            ),
            (
                "rt:cx:shared:req-1",
                "codex",
                "acct-a",
                Some("disp-codex".into()),
            ),
        ] {
            store
                .upsert_canonical_usage(
                    &CanonicalUsageInput {
                        record_key: key.into(),
                        source_kind: "realtime_provisional".into(),
                        provider_instance: prov.into(),
                        account_scope: acct.into(),
                        model: "claude-sonnet-4".into(),
                        session_id: "shared-sess".into(),
                        turn_id: Some("turn-1".into()),
                        request_id: Some("req-1".into()),
                        dispatch_id: disp,
                        category: "primary".into(),
                        non_cached_input: 50,
                        cache_read: 0,
                        cache_write_5m: 0,
                        cache_write_1h: 0,
                        output: 10,
                        reasoning: 0,
                        usage_quality: "provisional".into(),
                        reported_cost_nano: Some(110),
                        observed_at_ms: 1_010,
                        correction_reason: None,
                    },
                    1_010,
                )
                .unwrap();
        }

        // Confirmed transcript arrives for (claude-code, acct-a, shared-sess, req-1) WITHOUT dispatch_id:
        // must delete ONLY acct-a's provisional row and preserve dispatch_id!
        store
            .upsert_canonical_usage(
                &CanonicalUsageInput {
                    record_key: "claude:acct-a:shared:req-1".into(),
                    source_kind: "claude_jsonl".into(),
                    provider_instance: "claude-code".into(),
                    account_scope: "acct-a".into(),
                    model: "claude-sonnet-4".into(),
                    session_id: "shared-sess".into(),
                    turn_id: Some("turn-1".into()),
                    request_id: Some("req-1".into()),
                    dispatch_id: None,
                    category: "primary".into(),
                    non_cached_input: 60,
                    cache_read: 0,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                    output: 15,
                    reasoning: 0,
                    usage_quality: "confirmed".into(),
                    reported_cost_nano: Some(125),
                    observed_at_ms: 1_015,
                    correction_reason: None,
                },
                1_015,
            )
            .unwrap();

        // 2. Out-of-order: confirmed arrives FIRST for turn-2, then realtime_provisional arrives SECOND.
        store
            .upsert_canonical_usage(
                &CanonicalUsageInput {
                    record_key: "claude:acct-a:shared:req-2".into(),
                    source_kind: "claude_jsonl".into(),
                    provider_instance: "claude-code".into(),
                    account_scope: "acct-a".into(),
                    model: "claude-sonnet-4".into(),
                    session_id: "shared-sess".into(),
                    turn_id: Some("turn-2".into()),
                    request_id: Some("req-2".into()),
                    dispatch_id: None,
                    category: "primary".into(),
                    non_cached_input: 80,
                    cache_read: 0,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                    output: 20,
                    reasoning: 0,
                    usage_quality: "confirmed".into(),
                    reported_cost_nano: Some(175),
                    observed_at_ms: 1_020,
                    correction_reason: None,
                },
                1_020,
            )
            .unwrap();
        store
            .upsert_canonical_usage(
                &CanonicalUsageInput {
                    record_key: "rt:a:shared:req-2".into(),
                    source_kind: "realtime_provisional".into(),
                    provider_instance: "claude-code".into(),
                    account_scope: "acct-a".into(),
                    model: "claude-sonnet-4".into(),
                    session_id: "shared-sess".into(),
                    turn_id: Some("turn-2".into()),
                    request_id: Some("req-2".into()),
                    dispatch_id: Some(dispatch_id.clone()),
                    category: "primary".into(),
                    non_cached_input: 70,
                    cache_read: 0,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                    output: 18,
                    reasoning: 0,
                    usage_quality: "provisional".into(),
                    reported_cost_nano: None,
                    observed_at_ms: 1_022,
                    correction_reason: None,
                },
                1_022,
            )
            .unwrap();
    }

    // 3. Reopen SQLite after simulated crash/restart: reservations & preserved dispatch_id survive!
    let mut reopened = OrchestrationStore::open(&db_path, "gen-r311-restart-2").unwrap();
    let total_rows: i64 = reopened
        .conn
        .query_row("SELECT COUNT(*) FROM usage_records", [], |r| r.get(0))
        .unwrap();
    // 1 confirmed (acct-a turn-1) + 1 provisional (acct-b) + 1 provisional (codex) + 1 confirmed (acct-a turn-2) = 4 rows (ZERO duplicates!)
    assert_eq!(total_rows, 4);

    let turn1_disp: Option<String> = reopened
        .conn
        .query_row(
            "SELECT dispatch_id FROM usage_records WHERE record_key = 'claude:acct-a:shared:req-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(turn1_disp.as_deref(), Some(dispatch_id.as_str()));

    let turn2_disp: Option<String> = reopened
        .conn
        .query_row(
            "SELECT dispatch_id FROM usage_records WHERE record_key = 'claude:acct-a:shared:req-2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(turn2_disp.as_deref(), Some(dispatch_id.as_str()));

    // Both reservations (200 + 200 = 400) survived restart locked under `unknown_nano` until manual reconciliation!
    let status_after_crash = reopened.query_budget_status("account:acct-a").unwrap();
    assert_eq!(status_after_crash.unknown_nano, "400");
    assert_eq!(status_after_crash.total_committed_nano, "400");
    assert_eq!(status_after_crash.reserved_nano, "0");
    // A request-level transcript cannot certify a crashed provider's final
    // bill. Neither a generic settlement request nor an exit releases money.
    use crate::orchestration::{
        actor_io::ProcessExitProof, adapters::LivenessState,
        budget_reconcile::VerifiedFencedTurnCost,
    };
    let fenced_at: i64 = reopened
        .conn
        .query_row(
            "SELECT fenced_at FROM dispatches WHERE id=?1 AND state='fenced'",
            [&dispatch_id],
            |r| r.get(0),
        )
        .unwrap();
    reopened
        .settle_dispatch_budgets(&dispatch_id, "settled", fenced_at)
        .unwrap();
    let pending = reopened.query_budget_status("account:acct-a").unwrap();
    assert_eq!(pending.settled_nano, "0");
    assert_eq!(pending.unknown_nano, "400");
    reopened
        .fence_stopped_actor(
            &dispatch_id,
            Some(1),
            &ProcessExitProof {
                pid: Some(42),
                confirmed_exited: true,
                exit_code: Some(0),
                liveness: LivenessState::ExitedReclaimed,
            },
            fenced_at + 1,
        )
        .unwrap();
    assert_eq!(
        reopened
            .query_budget_status("account:acct-a")
            .unwrap()
            .unknown_nano,
        "400"
    );

    // Model the independent, verified full-turn receipts arriving out of
    // order. Each must settle only its matching reservation.
    for (turn, receipt, amount) in [("turn-2", "final-2", 175), ("turn-1", "final-1", 125)] {
        reopened
            .record_verified_fenced_turn_cost(
                &VerifiedFencedTurnCost {
                    dispatch: &dispatch_id,
                    reservation_turn: turn,
                    provider: "claude-code",
                    native_session: "shared-sess",
                    native_turn: turn,
                    receipt_id: receipt,
                    revision: 1,
                    amount_nano: amount,
                },
                fenced_at + 2,
            )
            .unwrap();
        if turn == "turn-2" {
            let partial = reopened.query_budget_status("account:acct-a").unwrap();
            assert_eq!(partial.settled_nano, "175");
            assert_eq!(partial.unknown_nano, "200");
        }
    }
    let status_reconciled = reopened.query_budget_status("account:acct-a").unwrap();
    assert_eq!(status_reconciled.settled_nano, "300");
    assert_eq!(status_reconciled.unknown_nano, "0");
    assert_eq!(status_reconciled.reserved_nano, "0");
}

#[test]
fn missing_usage_and_malformed_costs_never_release_reserved_budget_as_zero() {
    let mut store = OrchestrationStore::open_in_memory("missing-usage").unwrap();
    store.set_budget_policy("scope", 1000, None, 100).unwrap();
    for t in ["turn-1", "turn-2", "turn-3"] {
        store
            .reserve_budget_turn("scope", "dispatch", t, Some(300), true, 101)
            .unwrap();
    }
    let mut item = CanonicalUsageInput {
        record_key: "observed".into(),
        source_kind: "realtime_provisional".into(),
        provider_instance: "claude-code".into(),
        account_scope: "acct".into(),
        model: "claude-sonnet-4".into(),
        session_id: "session".into(),
        turn_id: Some("turn-1".into()),
        request_id: Some("req-1".into()),
        dispatch_id: Some("dispatch".into()),
        category: "primary".into(),
        non_cached_input: 0,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 0,
        reasoning: 0,
        usage_quality: "confirmed".into(),
        reported_cost_nano: Some(100),
        observed_at_ms: 102,
        correction_reason: None,
    };
    store.upsert_canonical_usage(&item, 102).unwrap();
    item.record_key = "malformed".into();
    item.turn_id = Some("turn-2".into());
    item.request_id = Some("req-2".into());
    store.upsert_canonical_usage(&item, 103).unwrap();
    store
        .conn
        .execute(
            "UPDATE usage_records SET reported_cost_nano='invalid' WHERE record_key='malformed'",
            [],
        )
        .unwrap();
    store
        .settle_dispatch_budgets("dispatch", "settled", 104)
        .unwrap();
    let st = store.query_budget_status("scope").unwrap();
    assert_eq!(st.settled_nano, "100");
    assert_eq!(st.unknown_nano, "600");
    assert_eq!(st.total_committed_nano, "700");
    assert!(
        store
            .reserve_budget_turn("scope", "dispatch", "turn-2", Some(300), true, 105)
            .is_err()
    );
    assert!(
        store
            .reserve_budget_turn("scope", "new", "turn-1", Some(301), false, 105)
            .is_err()
    );
    // A corrupt ledger is not a free balance.
    store.conn.execute("UPDATE budget_reservations SET reserved_nano='garbage' WHERE scope_key='scope' AND dispatch_id='dispatch' AND turn_id='turn-2'",[]).unwrap();
    assert!(store.query_budget_status("scope").is_err());
    assert!(
        store
            .reserve_budget_turn("scope", "new", "turn-2", Some(1), false, 106)
            .is_err()
    );
}

#[test]
fn expired_policy_and_integer_overflow_fail_closed_in_reserve_mode() {
    let mut store = OrchestrationStore::open_in_memory("budget-boundaries").unwrap();
    store
        .set_budget_policy("expired", 100, Some(1000), 999)
        .unwrap();
    assert!(
        store
            .reserve_budget_turn("expired", "d", "t", Some(1), false, 1000)
            .is_err()
    );
    store
        .set_budget_policy("wide", u128::MAX, None, 1000)
        .unwrap();
    store
        .reserve_budget_turn("wide", "d", "t", Some(u128::MAX), false, 1001)
        .unwrap();
    assert!(
        store
            .reserve_budget_turn("wide", "d2", "t", Some(1), false, 1002)
            .is_err()
    );
    assert!(
        store
            .reserve_budget_turn("wide", "d2", "t", None, false, 1002)
            .is_err()
    );
    assert!(
        store
            .reserve_budget_turn("wide", "d2", "t", Some(0), false, 1002)
            .is_err()
    );
}
