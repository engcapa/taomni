//! R31 shared budget admission and unstarted capacity recovery regressions.
use super::*;
use crate::orchestration::contract::{CreateRunParams, CreateTaskParams};

#[test]
fn budget_resolution_includes_core_provider_environment_run_and_period_despite_self_report() {
    let mut s = OrchestrationStore::open_in_memory("r31-dimensions").unwrap();
    let (run, _) = s
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "repo".into(),
                base_ref: "main".into(),
                objective: "dimensions".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1000,
        )
        .unwrap();
    let composite = build_budget_scope_key("trusted", "claude-code", "local", &run, Some(2000));
    let run_scope = format!("run:{run}");
    for scope in [
        "account:trusted",
        "source:claude-code",
        "env:local",
        run_scope.as_str(),
        composite.as_str(),
    ] {
        s.set_budget_policy(scope, 500, (scope == composite).then_some(2000), 1001)
            .unwrap();
    }
    s.set_budget_policy("source:codex", 1, None, 1001).unwrap();
    s.set_budget_policy("env:remote", 1, None, 1001).unwrap();
    let (task,_,_)=s.create_task(&CreateTaskParams {
        run_id: run.clone(), title:"wrong hints".into(),agent_id:"Claude Code".into(),
        parent_task_id:None,depends_on:vec![],branch:None,requested_scope:vec![],
        spec:json!({"accountScope":"wrong","source":"codex","environmentId":"remote","estimatedTurnNano":"50"}),
    },1002).unwrap();
    let claim = s.claim_next(1003).unwrap().unwrap();
    assert_eq!(claim.task_id, task);
    for scope in [
        "account:trusted",
        "source:claude-code",
        "env:local",
        run_scope.as_str(),
        composite.as_str(),
    ] {
        assert_eq!(s.query_budget_status(scope).unwrap().reserved_nano, "50");
    }
    assert_eq!(
        s.query_budget_status("source:codex").unwrap().reserved_nano,
        "0"
    );
    assert_eq!(
        s.query_budget_status("env:remote").unwrap().reserved_nano,
        "0"
    );
    assert!(
        !s.reserve_dispatch_budget_if_configured(&run, &task, &claim.dispatch_id, "resume-2", 2000)
            .unwrap()
    );
    assert_eq!(
        s.query_budget_status(&run_scope).unwrap().reserved_nano,
        "50"
    );
}

#[test]
fn cancelling_unstarted_hold_wakes_other_tasks_waiting_on_same_scope() {
    let mut s = OrchestrationStore::open_in_memory("r31-budget-release").unwrap();
    let (run, _) = s
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "repo".into(),
                base_ref: "main".into(),
                objective: "capacity".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1000,
        )
        .unwrap();
    let scope = format!("run:{run}");
    s.set_budget_policy(&scope, 100, None, 1001).unwrap();
    let params = CreateTaskParams {
        run_id: run.clone(),
        title: "hold".into(),
        agent_id: "Claude Code".into(),
        parent_task_id: None,
        depends_on: vec![],
        branch: None,
        requested_scope: vec![],
        spec: json!({"estimatedTurnNano":"90"}),
    };
    let (hold, _, _) = s.create_task(&params, 1002).unwrap();
    assert!(
        s.reserve_dispatch_budget_if_configured(&run, &hold, &hold, "delegate-init", 1003)
            .unwrap()
    );
    // This task is intentionally not ready, so the scheduler cannot consume the hold.
    s.conn
        .execute("UPDATE tasks SET state='pending' WHERE id=?1", [&hold])
        .unwrap();
    let (waiting, _, _) = s
        .create_task(
            &CreateTaskParams {
                title: "waiter".into(),
                ..params
            },
            1004,
        )
        .unwrap();
    assert!(s.claim_next(1005).unwrap().is_none());
    let blocks = |s: &OrchestrationStore| {
        s.conn
            .query_row(
                "SELECT count(*) FROM budget_blocks WHERE task_id=?1",
                [&waiting],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    assert_eq!(blocks(&s), 1);
    s.cancel_task(&hold, 1006).unwrap();
    assert_eq!(blocks(&s), 0);
    assert_eq!(s.claim_next(1007).unwrap().unwrap().task_id, waiting);
    assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "90");
}

#[test]
fn usage_correlation_label_cannot_move_a_billable_request_between_dispatches() {
    use crate::orchestration::usage_ledger::CanonicalUsageInput;
    let mut s = OrchestrationStore::open_in_memory("r31-usage-binding").unwrap();
    s.set_budget_policy("account:unverified-label", 1000, None, 100)
        .unwrap();
    for dispatch in ["first", "second"] {
        s.reserve_budget_turn(
            "account:unverified-label",
            dispatch,
            "turn-1",
            Some(300),
            true,
            101,
        )
        .unwrap();
    }
    let original = CanonicalUsageInput {
        record_key: "rt:codex:unverified-label:session:request".into(),
        source_kind: "realtime_provisional".into(),
        provider_instance: "codex".into(),
        account_scope: "unverified-label".into(),
        model: "gpt-5-codex".into(),
        session_id: "session".into(),
        turn_id: Some("turn-1".into()),
        request_id: Some("request".into()),
        dispatch_id: Some("first".into()),
        category: "primary".into(),
        non_cached_input: 10,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 1,
        reasoning: 0,
        usage_quality: "provisional".into(),
        reported_cost_nano: Some(100),
        observed_at_ms: 102,
        correction_reason: None,
    };
    s.upsert_canonical_usage(&original, 102).unwrap();
    let mut collision = CanonicalUsageInput {
        dispatch_id: Some("second".into()),
        reported_cost_nano: Some(1),
        ..original.clone()
    };
    assert_eq!(
        s.upsert_canonical_usage(&collision, 103).unwrap_err().code,
        ErrorCode::Conflict
    );
    // A differently named confirmed record cannot indirectly move the
    // previous dispatch through the cross-source matching fallback either.
    collision.record_key = "manual-conflicting".into();
    collision.source_kind = "codex_jsonl".into();
    collision.usage_quality = "confirmed".into();
    assert_eq!(
        s.upsert_canonical_usage(&collision, 104).unwrap_err().code,
        ErrorCode::Conflict
    );
    // Manual scan observations without a claimed dispatch still retain the
    // exact original dispatch and can reconcile its own request.
    collision.dispatch_id = None;
    collision.reported_cost_nano = Some(110);
    s.upsert_canonical_usage(&collision, 105).unwrap();
    let bound:(String,String,i64)=s.conn.query_row(
        "SELECT dispatch_id,reported_cost_nano,(SELECT count(*) FROM usage_records) FROM usage_records",
        [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).unwrap();
    assert_eq!(bound, ("first".into(), "110".into(), 1));
    s.settle_dispatch_budgets("first", "settled", 106).unwrap();
    s.settle_dispatch_budgets("second", "settled", 106).unwrap();
    let budget = s.query_budget_status("account:unverified-label").unwrap();
    assert_eq!(budget.settled_nano, "110");
    assert_eq!(budget.unknown_nano, "300");
}

#[test]
fn legacy_composite_period_cannot_silently_lose_its_encoded_deadline() {
    let mut s = OrchestrationStore::open_in_memory("r31-legacy-period").unwrap();
    let scope = build_budget_scope_key("account", "codex", "local", "*", Some(200));
    s.set_budget_policy(&scope, 100, None, 100).unwrap();
    // Older writers accepted a period in the key but omitted the column;
    // the current status and real admission must still honor its deadline.
    s.conn
        .execute(
            "UPDATE budget_reservations SET reset_at_ms=NULL WHERE scope_key=?1 AND state='policy'",
            [&scope],
        )
        .unwrap();
    assert_eq!(
        s.query_budget_status(&scope).unwrap().reset_at_ms,
        Some(200)
    );
    let e = s
        .reserve_budget_turn(&scope, "dispatch", "turn-1", Some(10), true, 200)
        .unwrap_err();
    assert_eq!(e.message_key, "orch.error.budgetResetRequired");
}
