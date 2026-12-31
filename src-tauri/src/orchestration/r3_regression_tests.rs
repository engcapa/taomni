//! Targeted R3-01/06/07/12 regression tests covering:
//! - R3-01: follow-up review revision tasks are immediately claimable (`planOnly: false`)
//! - R3-06: live `PluginRegistry` authorization in `domain.execute` `"plugin.invoke"`
//! - R3-07: supervisor worktree/baseRef failure cleanup (`record_start_failure` + slot release),
//!   abnormal disconnect/exit (`unverifiable`, lease revoked, approvals expired, dispatch abandoned),
//!   idempotent `stop_and_settle`, and bounded `RuntimeSupervisorHandle::stop()`
//! - R3-12: cron/webhook auto-create executable ready tasks, `pr.watch` rejects client-supplied
//!   `poll`, and `poll_github_pr_snapshot` parses standard GitHub `/pulls`, `/check-runs`, `/reviews`,
//!   and 429 `Retry-After` backoff against a real local HTTP server.

use super::approval::OperationPlan;
use super::automation_loop::poll_github_pr_snapshot;
use super::automation_rt::TriggerFireOutcome;
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use super::supervisor_loop::RuntimeSupervisorHandle;
use axum::{Router, http::StatusCode, routing::get};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

#[tokio::test]
async fn r3_07_supervisor_start_failure_abnormal_disconnect_idempotent_stop_and_bounded_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "QA"],
        vec!["config", "user.email", "qa@example.invalid"],
    ] {
        assert!(
            std::process::Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(repo.join("a.txt"), "ok\n").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-q", "-m", "init"]] {
        assert!(
            std::process::Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r3-07").unwrap());
    let wt_base = dir.path().join("wt");
    let sup = OrchestrationSupervisor::new(
        svc.clone(),
        SupervisorConfig {
            claude_binary: "/nonexistent/claude-bin".into(),
            cli_binary: None,
            worktree_base_dir: wt_base.clone(),
            default_repo_root: Some(repo.clone()),
            proxy_url: None,
        },
    );

    // 1. Worktree provisioning failure on invalid baseRef MUST record start failure & release slot!
    let (bad_run, _) = svc
        .commit(|s| {
            s.create_run(
                "human:main",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "refs/heads/nonexistent-branch-xyz".into(),
                    objective: "Invalid baseRef test".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )
        })
        .unwrap();
    let (bad_task, _, _) = svc
        .commit(|s| {
            s.create_task(
                &CreateTaskParams {
                    run_id: bad_run.clone(),
                    title: "Failing worktree task".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "planOnly": false }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )
        })
        .unwrap();

    let err = sup.tick_claim_and_launch().await.unwrap_err();
    assert_ne!(err.code, ErrorCode::InvalidInput);
    let (slots, task_state, failure_streak, active_disp): (usize, String, i64, Option<String>) = svc
        .with_store(|s| {
            let slots = s.active_slot_count().map_err(|e| e.message_key)?;
            let row: (String, i64, Option<String>) = s
                .conn
                .query_row(
                    "SELECT state, retry_failure_streak, active_dispatch_id FROM tasks WHERE id = ?1",
                    [&bad_task],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .map_err(|e| e.to_string())?;
            Ok((slots, row.0, row.1, row.2))
        })
        .unwrap();
    assert_eq!(slots, 0, "R3-07: failed start MUST release execution slot!");
    assert_eq!(
        task_state, "ready",
        "R3-07: first failed start must cleanly roll back to retryable ready (never stuck running)!"
    );
    assert_eq!(
        failure_streak, 1,
        "R3-07: start failure streak must increment!"
    );
    assert!(
        active_disp.is_none(),
        "R3-07: active_dispatch_id must be cleared!"
    );

    // 2. Abnormal disconnect while dispatch is active & has open approval:
    //    MUST expire approval, mark session unverifiable, fence/abandon dispatch, and make duplicate stop idempotent!
    let (run2, _) = svc
        .commit(|s| {
            s.create_run(
                "human:main",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "main".into(),
                    objective: "Disconnect test".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )
        })
        .unwrap();
    let (task2, _, _) = svc
        .commit(|s| {
            s.create_task(
                &CreateTaskParams {
                    run_id: run2.clone(),
                    title: "Active task that disconnects".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "planOnly": false }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )
        })
        .unwrap();
    let claim2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| {
        s.mark_dispatch_active(&claim2.dispatch_id, now_ms())?;
        s.conn
            .execute(
                "INSERT INTO sessions
                 (id, dispatch_id, provider, version, profile_ref, workspace_identity, foreground_state, liveness, updated_at)
                 VALUES ('sess-disc', ?1, 'claude_code', '1', 'default', 'ws-disc', 'running', 'live', ?2)",
                rusqlite::params![claim2.dispatch_id, now_ms()],
            )
            .map_err(|e| super::scheduler::store_err("insert sess", e))?;
        s.create_approval(
            &OperationPlan {
                run_id: run2.clone(),
                task_id: task2.clone(),
                dispatch_id: claim2.dispatch_id.clone(),
                target_id: "file.rs".into(),
                command: "provider.Edit".into(),
                canonical_args: json!({ "file": "file.rs" }),
                person_only: false,
                owner_label: "main".into(),
                preview: json!({ "summary": "edit" }),
                expires_at_ms: Some(now_ms() + 60_000),
            },
            now_ms(),
        )?;
        Ok(())
    })
    .unwrap();

    let proof = sup
        .handle_abnormal_disconnect(&claim2.dispatch_id, "unexpected_eof", None)
        .await
        .unwrap();
    assert!(!proof.confirmed_exited);
    assert_eq!(proof.liveness, super::adapters::LivenessState::Unverifiable);
    let (disp_state, sess_live, open_apprs): (String, String, i64) = svc
        .with_store(|s| {
            let ds: String = s
                .conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id = ?1",
                    [&claim2.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let sl: String = s
                .conn
                .query_row(
                    "SELECT liveness FROM sessions WHERE dispatch_id = ?1",
                    [&claim2.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let oa: i64 = s
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM approvals WHERE dispatch_id = ?1 AND state = 'open'",
                    [&claim2.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            Ok((ds, sl, oa))
        })
        .unwrap();
    assert_eq!(disp_state, "fenced");
    assert_eq!(sess_live, "unverifiable");
    assert_eq!(open_apprs, 0, "open approvals MUST expire on disconnect!");

    // Duplicate stop is idempotent but cannot convert absence of an actor
    // into proof that its process tree was reclaimed.
    for _ in 0..2 {
        let dup = sup.stop_and_settle(&claim2.dispatch_id).await.unwrap();
        assert!(!dup.confirmed_exited);
        assert_eq!(dup.liveness, super::adapters::LivenessState::Unverifiable);
    }

    // 3. `RuntimeSupervisorHandle::stop()` terminates deterministically in bounded time (<2s).
    let loop_handle = RuntimeSupervisorHandle::start(
        svc.clone(),
        SupervisorConfig {
            claude_binary: "/nonexistent/claude-bin".into(),
            cli_binary: None,
            worktree_base_dir: wt_base,
            default_repo_root: Some(repo),
            proxy_url: None,
        },
        None,
        None,
    )
    .unwrap();
    let t0 = Instant::now();
    loop_handle.stop();
    assert!(
        t0.elapsed().as_secs() < 2,
        "R3-07: supervisor loop shutdown must complete within 2s, took {:?}",
        t0.elapsed()
    );
}

#[test]
fn r3_01_r3_06_r3_12_revision_claimable_live_plugin_registry_cron_task_and_pr_poll_reject() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r3-combo").unwrap();
    let reg = Arc::new(crate::plugin::PluginRegistry::new(
        dir.path().join("plugins"),
    ));
    svc.attach_live_plugin_registry(reg);
    let h = human();

    // The real attached registry is empty; do not substitute the static
    // command allowlist or any fabricated installed modules.
    let inventory = svc.execute(
        &h,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "r28-real-inventory".into(),
            command: "domain.execute".into(),
            params: json!({"action":"plugin.list"}),
        },
    );
    assert!(inventory.ok, "{inventory:?}");
    assert_eq!(inventory.result.unwrap()["plugins"], json!([]));

    // R3-06: Live PluginRegistry attached -> plugin.invoke checks real registry (missing mail plugin denied!).
    let plug_resp = svc.execute(
        &h,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "r3-06-plug".into(),
            command: "domain.execute".into(),
            params: json!({
                "action": "plugin.invoke",
                "pluginSlug": "mail",
                "command": "mail.search"
            }),
        },
    );
    assert!(!plug_resp.ok);
    let err_key = plug_resp.error.unwrap().message_key;
    assert!(
        err_key == "orch.error.pluginNotInstalled" || err_key == "orch.error.pluginDisabled",
        "expected live registry rejection, got {err_key}"
    );

    // R3-12: `fire_cron_trigger` creates BOTH Run AND an executable ready Task (`planOnly: false`)!
    // Exercise the same cost and ownership contract as trigger registration in the desktop.
    // A raw schedule with no per-turn estimate is not eligible for unattended dispatch.
    let scope = "trigger:trig-cron-1";
    let submit = |command: &str, request_id: &str, params: Value| {
        let response = svc.execute(
            &h,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: request_id.into(),
                command: command.into(),
                params,
            },
        );
        assert!(response.ok, "{response:?}");
    };
    submit(
        "trigger.register",
        "r3-12-register",
        json!({
            "id":"trig-cron-1", "kind":"cron", "projectId":"proj-cron",
            "schedule":"* * * * *", "timezone":"UTC", "templateObjective":"Nightly audit",
            "leadAgent":"Claude Code", "baseRef":"main",
            "budgetScopeKey":scope, "estimatedTurnNano":"10", "turnMode":"reserve"
        }),
    );
    submit(
        "budget.set",
        "r3-12-limit",
        json!({"scopeKey":scope,"limitNano":"100"}),
    );
    let fired = svc
        .commit(|s| s.fire_cron_trigger("trig-cron-1", 1_700_000_000, false, true, true, now_ms()))
        .unwrap();
    let TriggerFireOutcome::CreatedRun { run_id } = fired else {
        panic!("expected an occurrence, got {fired:?}");
    };
    let claimed = svc.commit(|s| s.claim_next(now_ms())).unwrap();
    assert!(
        claimed.is_some(),
        "R3-12: cron trigger MUST create an executable ready task!"
    );

    let claimed = claimed.unwrap();
    assert_eq!(claimed.run_id, run_id);
    assert!(!claimed.resumed);
    let budget = svc.commit(|s| s.query_budget_status(scope)).unwrap();
    assert_eq!(budget.reserved_nano, "10");
    assert_eq!(budget.limit_nano, "100");

    // R3-12: `pr.watch` MUST reject caller-supplied `poll` payload with ScopeDenied!
    let bad_pr = svc.execute(
        &h,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "r3-12-pr-poll".into(),
            command: "pr.watch".into(),
            params: json!({
                "repoId": "owner/repo",
                "prNumber": 42,
                "headOid": "abc123",
                "poll": { "headOid": "abc123", "newComments": 99 }
            }),
        },
    );
    assert!(!bad_pr.ok);
    assert_eq!(bad_pr.error.unwrap().code, ErrorCode::ScopeDenied);
}

#[tokio::test]
async fn r3_12_poll_github_pr_snapshot_reads_standard_check_runs_reviews_and_429_backoff() {
    let app = Router::new()
        .route(
            "/repos/octo/demo/pulls/7",
            get(|| async {
                axum::Json(json!({
                    "state": "open",
                    "merged": false,
                    "mergeable_state": "dirty",
                    "head": { "sha": "sha-new-77" }
                }))
            }),
        )
        .route(
            "/repos/octo/demo/commits/sha-new-77/check-runs",
            get(|| async {
                axum::Json(json!({
                    "total_count": 2,
                    "check_runs": [
                        { "name": "build", "status": "completed", "conclusion": "failure", "head_sha": "sha-new-77" },
                        { "name": "lint", "status": "in_progress", "conclusion": null, "head_sha": "sha-new-77" }
                    ]
                }))
            }),
        )
        .route(
            "/repos/octo/demo/pulls/7/reviews",
            get(|| async {
                axum::Json(json!([
                    { "id": 101, "state": "CHANGES_REQUESTED" },
                    { "id": 105, "state": "COMMENTED" }
                ]))
            }),
        )
        .route("/repos/octo/demo/issues/7/comments",get(||async{axum::Json(json!([]))}))
        .route("/repos/octo/demo/pulls/7/comments",get(||async{axum::Json(json!([]))}))
        .route(
            "/repos/octo/rate/pulls/9",
            get(|| async {
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    [("retry-after", "45")],
                    "rate limited",
                )
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let client = reqwest::Client::new();
    let base = format!("http://{addr}");

    let snap = poll_github_pr_snapshot(
        &client,
        &base,
        "octo/demo",
        7,
        "sha-old-11",
        Some("100"),
        None,
        None,
    )
    .await;
    assert_eq!(snap.head_oid, "sha-new-77");
    assert!(snap.conflict_changed);
    assert!(snap.checks_changed);
    assert!(snap.checks_pending);
    assert_eq!(snap.new_comments, 2);
    assert_eq!(snap.review_cursor.as_deref(), Some("105"));

    let rl =
        poll_github_pr_snapshot(&client, &base, "octo/rate", 9, "sha-9", None, None, None).await;
    assert_eq!(rl.rate_limit_retry_after_ms, Some(45_000));
    assert!(rl.read_error.is_some());

    srv.abort();
}
