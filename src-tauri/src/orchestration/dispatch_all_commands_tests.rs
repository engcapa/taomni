//! Exhaustive wire-command dispatch & principal authority matrix regression tests (R3-16 / CR-20).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole, WorkerOutcome,
};
use super::schema_export::COMMANDS;
use super::service::OrchestrationService;
use super::store::now_ms;
use serde_json::{Value, json};

#[path = "mail_authority_tests.rs"]
mod mail_authority_tests;
#[path = "review_owner_tests.rs"]
mod review_owner_tests;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn mobile_human(device_id: &str) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("mobile:{device_id}"),
        role: PrincipalRole::Human,
        channel: format!("mobile:{device_id}"),
        device_id: Some(device_id.into()),
        run_id: None,
        dispatch_id: None,
        epoch: None,
        audience: "mobile".into(),
        authenticated_at_ms: now_ms(),
    }
}

fn bound_principal(
    role: PrincipalRole,
    run_id: &str,
    dispatch_id: &str,
    epoch: u64,
) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("{role:?}:{dispatch_id}"),
        role,
        channel: "cli".into(),
        device_id: None,
        run_id: Some(run_id.into()),
        dispatch_id: Some(dispatch_id.into()),
        epoch: Some(epoch),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    }
}

fn exec(
    svc: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req_id: &str,
    command: &str,
    params: Value,
) -> super::contract::OrchestrationResponse {
    svc.execute(
        principal,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: req_id.into(),
            command: command.into(),
            params,
        },
    )
}

#[test]
fn r3_16_every_wire_command_enforces_authority_matrix_and_dispatches_real_handlers() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-all-matrix").unwrap();
    let h = human();
    let mob = mobile_human("dev-matrix-1");
    let unbound_worker = AuthenticatedPrincipal {
        subject: "worker:unbound".into(),
        role: PrincipalRole::Worker,
        channel: "cli".into(),
        device_id: None,
        run_id: None,
        dispatch_id: None,
        epoch: Some(1),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    };
    let unbound_coord = AuthenticatedPrincipal {
        subject: "coord:unbound".into(),
        role: PrincipalRole::Coordinator,
        channel: "cli".into(),
        device_id: None,
        run_id: None,
        dispatch_id: None,
        epoch: Some(1),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    };

    // 1. Every schema command must have a real handler (never unknownCommand).
    assert_eq!(COMMANDS.len(), 74);
    for (idx, cmd) in COMMANDS.iter().enumerate() {
        let resp = exec(&svc, &h, &format!("h-{idx}"), cmd, json!({}));
        if let Some(err) = resp.error {
            assert_ne!(
                err.message_key, "orch.error.unknownCommand",
                "wire command '{cmd}' fell through to unknownCommand!"
            );
        }
        // Unbound worker MUST be denied on EVERY single command (never allowed without active lease)!
        let w_resp = exec(&svc, &unbound_worker, &format!("uw-{idx}"), cmd, json!({}));
        assert!(
            !w_resp.ok && w_resp.error.as_ref().unwrap().code == ErrorCode::Unauthorized,
            "unbound worker MUST be rejected for '{cmd}', got {w_resp:?}"
        );
        // Unbound coordinator may ONLY call run.create (never admin/domain/approval/settings commands)!
        let c_resp = exec(&svc, &unbound_coord, &format!("uc-{idx}"), cmd, json!({}));
        if *cmd != "run.create" {
            assert!(
                !c_resp.ok && c_resp.error.as_ref().unwrap().code == ErrorCode::Unauthorized,
                "unbound coordinator MUST be rejected for '{cmd}', got {c_resp:?}"
            );
        }
        // Mobile principal may ONLY call its explicit 7-command subset!
        let m_resp = exec(&svc, &mob, &format!("m-{idx}"), cmd, json!({}));
        let mobile_allowed = matches!(
            *cmd,
            "events.since"
                | "run.list"
                | "task.list"
                | "question.answer"
                | "approval.decide"
                | "worker.stop"
                | "settings.get"
        );
        if !mobile_allowed {
            assert!(
                !m_resp.ok && m_resp.error.as_ref().unwrap().code == ErrorCode::Unauthorized,
                "mobile human MUST be rejected for '{cmd}', got {m_resp:?}"
            );
        }
    }

    // 2. Verify Desktop Human is blocked from worker-only primitives (`worker.done`, `question.ask`, `mail.*`).
    for worker_only in [
        "worker.done",
        "question.ask",
        "mail.send",
        "mail.check",
        "mail.ack",
    ] {
        let resp = exec(
            &svc,
            &h,
            &format!("h-block-{worker_only}"),
            worker_only,
            json!({}),
        );
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, ErrorCode::Unauthorized);
    }

    // 3. Create real run + task, claim active dispatch, verify bound Worker vs Coordinator scope!
    let run = exec(
        &svc,
        &unbound_coord,
        "c-run-create",
        "run.create",
        json!({
            "projectId": "demo-auth",
            "baseRef": "main",
            "objective": "Authority matrix check",
            "leadAgent": "Claude Code"
        }),
    );
    assert!(run.ok, "{run:?}");
    let run_id = run.result.unwrap()["runId"].as_str().unwrap().to_string();

    let t = exec(
        &svc,
        &h,
        "h-task-1",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Bound worker task",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(t.ok, "{t:?}");
    let task_id = t.result.unwrap()["taskId"].as_str().unwrap().to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    let worker = bound_principal(
        PrincipalRole::Worker,
        &run_id,
        &claim.dispatch_id,
        claim.epoch as u64,
    );
    // Worker can update its own progress, ask a question, check/send mail in its run.
    let prog = exec(
        &svc,
        &worker,
        "w-prog",
        "task.progress",
        json!({ "taskId": task_id, "note": "step 1" }),
    );
    assert!(prog.ok, "{prog:?}");
    let q = exec(
        &svc,
        &worker,
        "w-ask",
        "question.ask",
        json!({ "dispatchId": claim.dispatch_id, "body": "Proceed?" }),
    );
    assert!(q.ok, "{q:?}");
    let qid = q.result.unwrap()["questionId"]
        .as_str()
        .unwrap()
        .to_string();

    // Worker CANNOT approve plans, update settings, decide approvals, or answer questions!
    for forbidden in [
        "run.approve",
        "settings.update",
        "approval.decide",
        "question.answer",
        "budget.set",
    ] {
        let r = exec(
            &svc,
            &worker,
            &format!("w-deny-{forbidden}"),
            forbidden,
            json!({}),
        );
        assert!(!r.ok && r.error.unwrap().code == ErrorCode::Unauthorized);
    }

    // Human answers the question; park waiting input to release slot then re-claim resumed dispatch!
    let ans = exec(
        &svc,
        &h,
        "h-ans",
        "question.answer",
        json!({ "questionId": qid, "dispatchId": claim.dispatch_id, "revision": "1", "body": "Yes" }),
    );
    assert!(ans.ok, "{ans:?}");
    svc.commit(|s| s.on_provider_idle(&claim.dispatch_id, now_ms()))
        .unwrap();
    let resumed = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let worker2 = bound_principal(
        PrincipalRole::Worker,
        &run_id,
        &resumed.dispatch_id,
        resumed.epoch as u64,
    );
    let cur_rev: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id = ?1",
                    [&task_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    let done = exec(
        &svc,
        &worker2,
        "w-done",
        "worker.done",
        json!({
            "taskId": task_id,
            "dispatchId": resumed.dispatch_id,
            "revision": cur_rev.to_string(),
            "outcome": WorkerOutcome::Succeeded,
            "evidenceRefs": ["proof:1"]
        }),
    );
    assert!(done.ok, "{done:?}");
}

fn init_temp_git_repo(repo: &std::path::Path) {
    std::fs::create_dir_all(repo).unwrap();
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "Taomni QA"],
        vec!["config", "user.email", "qa@taomni.local"],
    ] {
        let st = std::process::Command::new("git")
            .args(&args)
            .current_dir(repo)
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?} failed");
    }
    std::fs::write(repo.join("ledger.txt"), "needle_r4_14_real_disk_value\n").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-m", "init"]] {
        let st = std::process::Command::new("git")
            .args(&args)
            .current_dir(repo)
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?} failed");
    }
}

#[test]
fn r4_14_legitimate_principals_succeed_with_observable_state_and_cross_run_denied() {
    let dir = tempfile::tempdir().unwrap();
    let repo_a = dir.path().join("repo-a");
    let repo_b = dir.path().join("repo-b");
    init_temp_git_repo(&repo_a);
    init_temp_git_repo(&repo_b);

    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-14-pos-neg").unwrap();
    let h = human();

    // 1. Human plan -> cancel settles with 0 attempts; second plan -> approve pins commit & clears planOnly.
    let cancel_plan = exec(
        &svc,
        &h,
        "r414-plan-cancel",
        "run.plan",
        json!({
            "projectId": repo_a.to_string_lossy(),
            "baseRef": "main",
            "objective": "Cancelable plan verification",
            "leadAgent": "Claude Code"
        }),
    );
    assert!(cancel_plan.ok, "{cancel_plan:?}");
    let cancel_run_id = cancel_plan.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let cancelled = exec(
        &svc,
        &h,
        "r414-do-cancel",
        "run.approve",
        json!({
            "runId": cancel_run_id,
            "decision": "cancel",
            "expectedProjectId": repo_a.to_string_lossy(),
            "expectedBaseRef": "main"
        }),
    );
    assert!(cancelled.ok, "{cancelled:?}");
    let cancel_state: String = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT state FROM runs WHERE id = ?1",
                    [&cancel_run_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(cancel_state, "settled");

    let live_plan = exec(
        &svc,
        &h,
        "r414-plan-live",
        "run.plan",
        json!({
            "projectId": repo_a.to_string_lossy(),
            "baseRef": "main",
            "objective": "Approved plan with pinned commit",
            "leadAgent": "Claude Code"
        }),
    );
    assert!(live_plan.ok, "{live_plan:?}");
    let lp = live_plan.result.unwrap();
    let run_a_id = lp["runId"].as_str().unwrap().to_string();
    let root_a_task = lp["taskId"].as_str().unwrap().to_string();
    let approved = exec(
        &svc,
        &h,
        "r414-do-approve",
        "run.approve",
        json!({
            "runId": run_a_id,
            "decision": "approve",
            "expectedProjectId": repo_a.to_string_lossy(),
            "expectedBaseRef": "main"
        }),
    );
    assert!(approved.ok, "{approved:?}");
    let pinned_commit: Option<String> = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT pinned_base_commit FROM runs WHERE id = ?1",
                    [&run_a_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(
        pinned_commit.as_deref().is_some_and(|c| c.len() == 40),
        "approved plan must retain 40-char pinned base commit"
    );

    // 2. Budget & Usage commands succeed and persist observable SQLite rows.
    let scope_key = format!("run:{run_a_id}");
    let bset = exec(
        &svc,
        &h,
        "r414-budget-set",
        "budget.set",
        json!({
            "scopeKey": scope_key,
            "limitNano": "5000000000"
        }),
    );
    assert!(bset.ok, "{bset:?}");
    let bstat = exec(
        &svc,
        &h,
        "r414-budget-status",
        "budget.status",
        json!({ "scopeKey": scope_key }),
    );
    assert!(bstat.ok, "{bstat:?}");
    assert_eq!(bstat.result.unwrap()["limitNano"], json!("5000000000"));
    let usum = exec(&svc, &h, "r414-usage-summary", "usage.summary", json!({}));
    assert!(usum.ok, "{usum:?}");

    // 3. P3 switches + SSH register/list + IM policy set/list + MCP status/grant/list/revoke
    //    with zero raw token persisted in idempotency_keys.
    let p3_on = exec(
        &svc,
        &h,
        "r414-p3-on",
        "remote.settings_update",
        json!({
            "sshEnvEnabled": true,
            "imBotEnabled": true,
            "externalMcpEnabled": true
        }),
    );
    assert!(p3_on.ok, "{p3_on:?}");
    assert!(
        exec(
            &svc,
            &h,
            "r414-ssh-reg",
            "ssh.env_register",
            json!({
                "envId": "env-r414",
                "host": "127.0.0.1",
                "port": 2222,
                "restrictedAccount": "taomni-worker",
                "hostFingerprint": "SHA256:r414TestFingerprint0123456789abcdef",
                "worktreeRoot": "/var/taomni/wt"
            }),
        )
        .ok
    );
    let ssh_list = exec(&svc, &h, "r414-ssh-list", "ssh.env_list", json!({}));
    assert!(ssh_list.ok, "{ssh_list:?}");
    assert_eq!(
        ssh_list.result.unwrap()["environments"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    assert!(
        exec(
            &svc,
            &h,
            "r414-im-set",
            "im.policy_set",
            json!({
                "id": "pol-r414",
                "platform": "feishu",
                "allowedChannels": ["oc_r414"],
                "allowedSenders": ["ou_lead"],
                "approvalSenders": ["ou_approver"],
                "allowedTemplates": ["triage"],
                "templateRepos": { "triage": repo_a.to_string_lossy() },
                "forwardBodyAndAttachments": false,
                "enabled": true
            }),
        )
        .ok
    );
    let im_list = exec(&svc, &h, "r414-im-list", "im.policy_list", json!({}));
    assert!(im_list.ok, "{im_list:?}");
    assert_eq!(
        im_list.result.unwrap()["policies"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let mcp_status = exec(&svc, &h, "r414-mcp-st", "mcp.server_status", json!({}));
    assert!(mcp_status.ok, "{mcp_status:?}");
    let g_create = exec(
        &svc,
        &h,
        "r414-mcp-grant",
        "mcp.grant_create",
        json!({
            "subject": "ext-client-r414",
            "mode": "read_only",
            "resourceScope": { "allowedRunIds": [run_a_id], "allowedProjectRoots": [repo_a.to_string_lossy()] },
            "ttlMs": 3_600_000
        }),
    );
    assert!(g_create.ok, "{g_create:?}");
    let g_res = g_create.result.unwrap();
    let grant_id = g_res["grantId"].as_str().unwrap().to_string();
    let raw_token = g_res["token"].as_str().unwrap().to_string();
    assert!(!raw_token.is_empty());
    // Idempotent replay MUST NOT return raw token!
    let g_replay = exec(
        &svc,
        &h,
        "r414-mcp-grant",
        "mcp.grant_create",
        json!({
            "subject": "ext-client-r414",
            "mode": "read_only",
            "resourceScope": { "allowedRunIds": [run_a_id], "allowedProjectRoots": [repo_a.to_string_lossy()] },
            "ttlMs": 3_600_000
        }),
    );
    assert!(g_replay.ok && !g_replay.result.unwrap().to_string().contains(&raw_token));
    assert!(
        exec(
            &svc,
            &h,
            "r414-mcp-revoke",
            "mcp.grant_revoke",
            json!({ "grantId": grant_id }),
        )
        .ok
    );
    let g_list = exec(&svc, &h, "r414-mcp-list", "mcp.grant_list", json!({}));
    assert_eq!(g_list.result.unwrap()["grants"][0]["active"], json!(false));

    // 4. Cross-Run negative authority checks + legitimate Coordinator child creation + real domain.execute.
    let coord_task_a = exec(
        &svc,
        &h,
        "r414-coord-a",
        "task.create",
        json!({
            "runId": run_a_id,
            "title": "Run A authorized coordinator",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator", "estimatedTurnNano": 100000000 },
            "requestedScope": ["worktree:read", "worktree:write", "workspace.read", "search.local", "notification.send","delegate.task"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let run_b_id = exec(
        &svc,
        &h,
        "r414-run-b",
        "run.create",
        json!({
            "projectId": repo_b.to_string_lossy(),
            "baseRef": "main",
            "objective": "Isolated Run B",
            "leadAgent": "Claude Code"
        }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_b_id = exec(
        &svc,
        &h,
        "r414-task-b",
        "task.create",
        json!({
            "runId": run_b_id,
            "title": "Run B private worker",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    // Claim ready tasks until we hold both `coord_task_a` and `task_b_id`.
    let mut claims = Vec::new();
    while let Some(c) = svc.commit(|s| s.claim_next(now_ms())).unwrap() {
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
        claims.push(c);
    }
    let claim_a = claims
        .iter()
        .find(|c| c.task_id == coord_task_a)
        .expect("coord_task_a must be claimed")
        .clone();
    let claim_b = claims
        .iter()
        .find(|c| c.task_id == task_b_id)
        .expect("task_b_id must be claimed")
        .clone();
    let _ = &root_a_task;
    svc.commit(|s| {
        s.conn
            .execute(
                "INSERT INTO worktrees (id, run_id, task_id, repo_root, worktree_path, branch, base_commit, owner_dispatch_id, quarantined, created_at)
                 VALUES ('wt-r414-a', ?1, ?2, ?3, ?3, 'main', '0000', ?4, 0, ?5)",
                rusqlite::params![
                    run_a_id,
                    coord_task_a,
                    repo_a.to_string_lossy().as_ref(),
                    claim_a.dispatch_id,
                    now_ms()
                ],
            )
            .map_err(|e| super::scheduler::store_err("bind wt a", e))?;
        Ok(())
    })
    .unwrap();

    let coord_a = bound_principal(
        PrincipalRole::Coordinator,
        &run_a_id,
        &claim_a.dispatch_id,
        claim_a.epoch as u64,
    );
    // Coordinator A CANNOT touch Run B!
    for (req_id, cmd, params) in [
        ("xr-stop", "worker.stop", json!({ "taskId": task_b_id })),
        (
            "xr-abandon",
            "worker.abandon",
            json!({ "dispatchId": claim_b.dispatch_id }),
        ),
        (
            "xr-create",
            "task.create",
            json!({ "runId": run_b_id, "title": "Hijack", "agentId": "Claude Code", "requestedScope": ["worktree:read"] }),
        ),
        (
            "xr-mail",
            "mail.send",
            json!({ "runId": run_b_id, "recipients": [task_b_id], "body": "cross-run" }),
        ),
    ] {
        let denied = exec(&svc, &coord_a, req_id, cmd, params);
        assert!(
            !denied.ok
                && matches!(
                    denied.error.as_ref().unwrap().code,
                    ErrorCode::Unauthorized | ErrorCode::ScopeDenied
                ),
            "cross-run {cmd} MUST be denied, got {denied:?}"
        );
    }
    // Verify Run B task state remained untouched (`running`).
    let b_state: String = svc
        .with_store(|s| {
            s.conn
                .query_row("SELECT state FROM tasks WHERE id = ?1", [&task_b_id], |r| {
                    r.get(0)
                })
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(b_state, "running");

    // Coordinator A CAN delegate a scoped child inside Run A (Core assigns parent_task_id + worker role).
    let child_resp = exec(
        &svc,
        &coord_a,
        "r414-child",
        "task.create",
        json!({
            "runId": run_a_id,
            "title": "Legitimate Run A child",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(child_resp.ok, "{child_resp:?}");
    let child_tid = child_resp.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let (parent_id, child_role): (Option<String>, String) = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT parent_task_id, role FROM tasks WHERE id = ?1",
                    [&child_tid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(parent_id.as_deref(), Some(coord_task_a.as_str()));
    assert_eq!(child_role, "worker");

    // Legitimate domain.execute (`search.local` reads real disk file, `notification.send` emits real bus event).
    let search_ok = exec(
        &svc,
        &coord_a,
        "r414-search",
        "domain.execute",
        json!({ "action": "search.local", "query": "needle_r4_14_real_disk_value" }),
    );
    assert!(search_ok.ok, "{search_ok:?}");
    assert!(
        search_ok
            .result
            .unwrap()
            .to_string()
            .contains("needle_r4_14_real_disk_value")
    );
    let notif_ok = exec(
        &svc,
        &coord_a,
        "r414-notif",
        "domain.execute",
        json!({ "action": "notification.send", "title": "Build", "body": "R4-14 real event" }),
    );
    assert!(notif_ok.ok, "{notif_ok:?}");
    let notif_events: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT COUNT(*) FROM events WHERE event_type = 'domain.notification'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(notif_events, 1);

    // Cross-Run domain.execute targeting repo_b MUST be denied!
    let search_b = exec(
        &svc,
        &coord_a,
        "r414-search-b",
        "domain.execute",
        json!({
            "action": "workspace.read",
            "repoRoot": repo_b.to_string_lossy(),
            "path": "ledger.txt"
        }),
    );
    assert!(
        !search_b.ok,
        "cross-run workspace.read targeting repo_b MUST fail, got {search_b:?}"
    );
}
