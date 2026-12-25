//! Round 4 P0 regression tests exposing & verifying fixes for:
//! - R4-01: Built-in `local.inspect` isolation from model scheduling & unknown agent rejection
//! - R4-02: External MCP secret one-time return, zero persistence/replay, historical scrub, & backup restore invalidation
//! - R4-03: Transactional cross-Run & cross-subtree Coordinator control rejection + Core-owned parent/role
//! - R4-04: Handoff recipient delivery proof (real recipient principal, Run, target thread, deliveryId, consumerGeneration, consumed delivery)

use super::approval::OperationPlan;
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, PrincipalRole,
};
use super::service::OrchestrationService;
use super::store::{OrchestrationStore, now_ms};
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn bound(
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

fn init_git_repo(repo: &Path) {
    std::fs::create_dir_all(repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "QA"],
        vec!["config", "user.email", "qa@example.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(repo.join("README.md"), "hello\n").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-qm", "init"]] {
        assert!(
            Command::new("git")
                .current_dir(repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
}

/// R4-01: Built-in local inspect MUST NEVER be approved into model scheduling or spawn any external actor,
/// unknown agents MUST be rejected (never silently routed to Claude), and approve/cancel/restart/race keep
/// external actor spawns == 0.
#[tokio::test]
async fn r4_01_builtin_isolated_from_model_scheduler_and_unknown_agent_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_git_repo(&repo);
    let profile = dir.path().join("profile");
    let wt_base = dir.path().join("wt");
    let spawn_marker = dir.path().join("external_actor_spawns.log");

    // Canary "claude" script that logs every invocation — MUST stay empty!
    let fake_claude = dir.path().join("canary-claude.sh");
    std::fs::write(
        &fake_claude,
        format!(
            "#!/bin/sh\necho SPAWNED >> \"{}\"\nexit 1\n",
            spawn_marker.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let h = human();
    let builtin_run_id: String;
    {
        let svc = Arc::new(OrchestrationService::open_persistent(&profile, "gen-r4-01").unwrap());
        let sup = OrchestrationSupervisor::new(
            svc.clone(),
            SupervisorConfig {
                claude_binary: fake_claude.to_string_lossy().into_owned(),
                cli_binary: None,
                worktree_base_dir: wt_base.clone(),
                default_repo_root: Some(repo.clone()),
                proxy_url: None,
            },
        );

        // 1. Create Built-in plan; ordinary `run.approve(decision="approve")` MUST be rejected!
        let plan = exec(
            &svc,
            &h,
            "r401-plan-1",
            "run.plan",
            json!({
                "projectId": repo.to_string_lossy(),
                "baseRef": "main",
                "objective": "Read-only built-in local check",
                "leadAgent": "Taomni Built-in"
            }),
        );
        assert!(plan.ok, "{plan:?}");
        builtin_run_id = plan.result.unwrap()["runId"].as_str().unwrap().to_string();

        let bad_approve = exec(
            &svc,
            &h,
            "r401-approve-builtin",
            "run.approve",
            json!({
                "runId": builtin_run_id,
                "decision": "approve",
                "expectedProjectId": repo.to_string_lossy(),
                "expectedBaseRef": "main"
            }),
        );
        assert!(
            !bad_approve.ok,
            "R4-01: Built-in plan MUST NOT be approved into model scheduling: {bad_approve:?}"
        );

        // Even if a Built-in task has planOnly=false directly, model scheduler claim_next MUST NOT select it!
        let _ = svc.commit(|s| {
            s.create_task(
                &CreateTaskParams {
                    run_id: builtin_run_id.clone(),
                    title: "Manual built-in task".into(),
                    agent_id: "Taomni Built-in".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "planOnly": false }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now_ms(),
            )
            .map(|_| ())
        });
        let claimed = sup.tick_claim_and_launch().await.unwrap();
        assert!(
            claimed.is_none(),
            "R4-01: Model scheduler MUST NEVER claim Taomni Built-in tasks, got {claimed:?}"
        );

        // 2. Unknown agent MUST be rejected without spawning Claude!
        let (unk_run, _) = svc
            .commit(|s| {
                s.create_run(
                    "human:main",
                    &CreateRunParams {
                        project_id: repo.to_string_lossy().into_owned(),
                        base_ref: "main".into(),
                        objective: "Unknown agent guard".into(),
                        lead_agent: "mystery-agent-xyz".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )
            })
            .unwrap();
        let _ = svc
            .commit(|s| {
                s.create_task(
                    &CreateTaskParams {
                        run_id: unk_run.clone(),
                        title: "Unknown agent task".into(),
                        agent_id: "mystery-agent-xyz".into(),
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
        let unk_err = sup.tick_claim_and_launch().await.unwrap_err();
        assert_eq!(
            unk_err.code,
            ErrorCode::InvalidInput,
            "R4-01: Unknown agent must fail with InvalidInput, got {unk_err:?}"
        );
        assert!(
            !spawn_marker.exists(),
            "R4-01: External Claude actor MUST NEVER be spawned for Built-in or unknown agents!"
        );

        // 3. Built-in cancel works cleanly and blocks subsequent local.inspect.
        let plan_cancel = exec(
            &svc,
            &h,
            "r401-plan-cancel",
            "run.plan",
            json!({
                "projectId": repo.to_string_lossy(),
                "baseRef": "main",
                "objective": "Cancelable built-in",
                "leadAgent": "Taomni Built-in"
            }),
        );
        let cancel_rid = plan_cancel.result.unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();
        let cancelled = exec(
            &svc,
            &h,
            "r401-cancel-exec",
            "run.approve",
            json!({ "runId": cancel_rid, "decision": "cancel" }),
        );
        assert!(cancelled.ok, "{cancelled:?}");
        let inspect_after_cancel = exec(
            &svc,
            &h,
            "r401-inspect-cancelled",
            "local.inspect",
            json!({ "runId": cancel_rid }),
        );
        assert!(!inspect_after_cancel.ok);
    }

    // 4. Restart: reopen persistent store, verify Built-in plan still never claimed by model scheduler,
    //    executes strictly via `local.inspect`, and double entry race never spawns external actor.
    {
        let svc =
            Arc::new(OrchestrationService::open_persistent(&profile, "gen-r4-01-r2").unwrap());
        let sup = OrchestrationSupervisor::new(
            svc.clone(),
            SupervisorConfig {
                claude_binary: fake_claude.to_string_lossy().into_owned(),
                cli_binary: None,
                worktree_base_dir: wt_base.clone(),
                default_repo_root: Some(repo.clone()),
                proxy_url: None,
            },
        );
        // Built-in plan2 created cleanly for local.inspect
        let plan2 = exec(
            &svc,
            &h,
            "r401-plan-2",
            "run.plan",
            json!({
                "projectId": repo.to_string_lossy(),
                "baseRef": "main",
                "objective": "Built-in after restart",
                "leadAgent": "Taomni Built-in"
            }),
        );
        let rid2 = plan2.result.unwrap()["runId"].as_str().unwrap().to_string();
        // Dual entry: local.inspect + concurrent model tick
        let inspect_ok = exec(
            &svc,
            &h,
            "r401-inspect-2",
            "local.inspect",
            json!({ "runId": rid2 }),
        );
        assert!(inspect_ok.ok, "{inspect_ok:?}");
        // Second local.inspect or cancel after completion fails cleanly
        let inspect_dup = exec(
            &svc,
            &h,
            "r401-inspect-2-dup",
            "local.inspect",
            json!({ "runId": rid2 }),
        );
        assert!(!inspect_dup.ok);
        let _ = sup.tick_claim_and_launch().await;
        assert!(
            !spawn_marker.exists(),
            "R4-01: External actor spawn count MUST remain ZERO across approve/cancel/restart/race!"
        );
    }
}

/// R4-02: MCP secret token shown ONCE only, NEVER persisted to idempotency_keys/events/backup,
/// idempotent retry returns non-sensitive metadata without re-issuing, legacy leaked receipts are
/// scrubbed & grants revoked on open, and backup -> revoke -> restore keeps old grant INVALID!
#[test]
fn r4_02_mcp_secret_never_persisted_scrubbed_and_invalidated_across_backup_restore() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    let backup_path = dir.path().join("backup-orch.db");
    let h = human();

    let raw_token: String;
    let grant_id: String;

    {
        let svc = OrchestrationService::open_persistent(&profile, "gen-r4-02-a").unwrap();
        let enable = exec(
            &svc,
            &h,
            "r402-en",
            "remote.settings_update",
            json!({ "externalMcpEnabled": true }),
        );
        assert!(enable.ok, "{enable:?}");

        let params = json!({
            "subject": "ext-client-r402",
            "mode": "read_only",
            "ttlMs": 3_600_000,
            "resourceScope": { "allowedRunIds": ["run-1"], "allowedProjectRoots": [] }
        });
        let first = exec(
            &svc,
            &h,
            "r402-grant-req",
            "mcp.grant_create",
            params.clone(),
        );
        assert!(first.ok, "{first:?}");
        let res1 = first.result.unwrap();
        raw_token = res1["token"].as_str().unwrap().to_string();
        grant_id = res1["grantId"].as_str().unwrap().to_string();
        assert!(raw_token.starts_with("taomni_mcp_"));

        // 1. Idempotent retry MUST NOT expose raw token and MUST NOT create a second grant!
        let retry = exec(&svc, &h, "r402-grant-req", "mcp.grant_create", params);
        assert!(retry.ok, "{retry:?}");
        let res2 = retry.result.unwrap();
        assert_eq!(res2["grantId"].as_str(), Some(grant_id.as_str()));
        assert!(
            res2.get("token").is_none(),
            "R4-02: Idempotent retry MUST NOT replay raw MCP token: {res2}"
        );
        assert_eq!(res2["tokenRedacted"], json!(true));

        let grants_count: i64 = svc
            .with_store(|s| {
                s.conn
                    .query_row("SELECT COUNT(*) FROM p3_external_mcp_grants", [], |r| {
                        r.get(0)
                    })
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(grants_count, 1, "Idempotent retry must not re-issue grant");

        // 2. DB tables (idempotency_keys, events, audit_log, p3_external_mcp_grants) MUST have ZERO plaintext token!
        svc.with_store(|s| {
            for (table, col) in [
                ("idempotency_keys", "receipt_json"),
                ("events", "projection_json"),
                ("audit_log", "result"),
                ("p3_external_mcp_grants", "token_hash"),
            ] {
                let leaked: i64 = s
                    .conn
                    .query_row(
                        &format!("SELECT COUNT(*) FROM {table} WHERE {col} LIKE ?1"),
                        [format!("%{raw_token}%")],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(
                    leaked, 0,
                    "R4-02: Plaintext MCP token MUST NOT appear in {table}.{col}!"
                );
            }
            // Valid in current generation before backup/revoke
            assert!(s.verify_external_mcp_token(&raw_token, now_ms()).is_ok());
            // Take online backup BEFORE revoking!
            s.backup_to_path(&backup_path).unwrap();
            Ok(())
        })
        .unwrap();

        // Raw backup file bytes MUST NOT contain plaintext token!
        let backup_bytes = std::fs::read(&backup_path).unwrap();
        assert!(
            !backup_bytes
                .windows(raw_token.len())
                .any(|w| w == raw_token.as_bytes()),
            "R4-02: Backup database MUST NOT contain plaintext MCP token!"
        );

        // Revoke the grant after backup
        let rev = exec(
            &svc,
            &h,
            "r402-revoke",
            "mcp.grant_revoke",
            json!({ "grantId": grant_id }),
        );
        assert!(rev.ok, "{rev:?}");
    }

    // 3. Restore the pre-revocation backup into a new restore generation -> old grant MUST STAY INVALID!
    let restored_profile = dir.path().join("restored-profile");
    std::fs::create_dir_all(&restored_profile).unwrap();
    std::fs::copy(&backup_path, restored_profile.join("orchestration.db")).unwrap();
    {
        let restored =
            OrchestrationService::open_persistent(&restored_profile, "gen-r4-02-restored").unwrap();
        let verify_res =
            restored.with_store(|s| Ok(s.verify_external_mcp_token(&raw_token, now_ms()).is_err()));
        assert_eq!(
            verify_res.unwrap(),
            true,
            "R4-02 / AC-17: Pre-revocation grant restored from backup MUST remain INVALID!"
        );
    }

    // 4. Historical leaked receipt scrub: simulate a pre-R4-02 DB that has plaintext token in receipt_json.
    let legacy_dir = dir.path().join("legacy-scrub");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy_db = legacy_dir.join("orchestration.db");
    let leaked_tok = "taomni_mcp_legacy_leaked_secret_value_123456";
    {
        let mut store = OrchestrationStore::open(&legacy_db, "gen-legacy").unwrap();
        let h_p = human();
        store
            .update_p3_switches(&h_p, None, None, Some(true), now_ms())
            .unwrap();
        let (val, _) = store
            .create_external_mcp_grant(
                &h_p,
                &super::p3_external_mcp::ExternalMcpGrantInput {
                    subject: "legacy-client".into(),
                    mode: "read_only".into(),
                    ttl_ms: Some(3_600_000),
                    resource_scope: super::p3_external_mcp::ExternalMcpResourceScope {
                        allowed_run_ids: vec!["r1".into()],
                        allowed_project_roots: vec![],
                    },
                },
                now_ms(),
            )
            .unwrap();
        let gid = val["grantId"].as_str().unwrap().to_string();
        // Inject a historical leaked receipt row as R4-02 described
        store
            .conn
            .execute(
                "INSERT INTO idempotency_keys
                 (generation, principal_id, command, request_id, args_hash, state, entity_ref, receipt_json, expires_at, created_at)
                 VALUES ('gen-legacy', 'desktop:main:human', 'mcp.grant_create', 'old-req', 'h', 'committed', ?1, ?2, ?3, ?4)",
                rusqlite::params![
                    gid,
                    json!({ "grantId": gid, "token": leaked_tok, "mode": "read_only" }).to_string(),
                    now_ms() + 86_400_000,
                    now_ms()
                ],
            )
            .unwrap();
    }
    // Reopen on same generation: startup scrub MUST clean receipt_json AND revoke affected grant!
    let scrubbed = OrchestrationStore::open(&legacy_db, "gen-legacy").unwrap();
    let leaked_left: i64 = scrubbed
        .conn
        .query_row(
            "SELECT COUNT(*) FROM idempotency_keys WHERE receipt_json LIKE ?1",
            [format!("%{leaked_tok}%")],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        leaked_left, 0,
        "R4-02: Historical leaked receipt MUST be scrubbed on open!"
    );
    let active_grants: i64 = scrubbed
        .conn
        .query_row(
            "SELECT COUNT(*) FROM p3_external_mcp_grants WHERE revoked_at_ms IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        active_grants, 0,
        "R4-02: Grant exposed in historical sensitive receipt MUST be revoked on open!"
    );
}

/// R4-03: Dual-Run cross-control & delegation privilege-escalation negative tests.
/// Coordinator in Run A MUST NOT stop, abandon, answer questions, resolve gates, or create root/privileged
/// tasks in Run B or outside its own subtree; after rejections, Run B's state is completely unchanged!
#[test]
fn r4_03_cross_run_coordinator_control_and_privileged_root_creation_denied() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-03").unwrap();
    let h = human();

    // Create Run A with Coordinator task A_coord (scope: ["worktree:read"])
    let run_a = exec(
        &svc,
        &h,
        "r403-run-a",
        "run.create",
        json!({ "projectId": "repo-a", "baseRef": "main", "objective": "Run A", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_a_coord = exec(
        &svc,
        &h,
        "r403-a-coord",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Coord A",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator" },
            "requestedScope": ["worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    // Create Run B with root task B_root, child B_child, open question, open gate, open approval
    let run_b = exec(
        &svc,
        &h,
        "r403-run-b",
        "run.create",
        json!({ "projectId": "repo-b", "baseRef": "main", "objective": "Run B", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_b_root = exec(
        &svc,
        &h,
        "r403-b-root",
        "task.create",
        json!({
            "runId": run_b,
            "title": "Root B",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator" },
            "requestedScope": ["worktree:read", "worktree:write"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_b_child = exec(
        &svc,
        &h,
        "r403-b-child",
        "task.create",
        json!({
            "runId": run_b,
            "parentTaskId": task_b_root,
            "title": "Child B",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    // Claim Coord A and Child B (and Root B)
    let _ = exec(
        &svc,
        &h,
        "r403-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 5 }),
    );
    let c1 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c3 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    for c in [&c1, &c2, &c3] {
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
    }
    let claim_a = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == task_a_coord)
        .unwrap();
    let claim_b_child = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == task_b_child)
        .unwrap();

    // Open question, gate, and approval on Run B
    let b_worker = bound(
        PrincipalRole::Worker,
        &run_b,
        &claim_b_child.dispatch_id,
        claim_b_child.epoch as u64,
    );
    let q_b = exec(
        &svc,
        &b_worker,
        "r403-b-ask",
        "question.ask",
        json!({
            "dispatchId": claim_b_child.dispatch_id,
            "body": "Need input in Run B",
            "allowedResponders": ["coordinator", "human"]
        }),
    )
    .result
    .unwrap()["questionId"]
        .as_str()
        .unwrap()
        .to_string();
    let (gate_b, _) = svc
        .commit(|s| s.create_gate(&run_b, &task_b_child, None, now_ms()))
        .unwrap();
    let (appr_b, _, _) = svc
        .commit(|s| {
            s.create_approval(
                &OperationPlan {
                    run_id: run_b.clone(),
                    task_id: task_b_child.clone(),
                    dispatch_id: claim_b_child.dispatch_id.clone(),
                    target_id: "file.txt".into(),
                    command: "worktree.write".into(),
                    canonical_args: json!({}),
                    person_only: false,
                    owner_label: "main".into(),
                    preview: json!({ "summary": "Write B" }),
                    expires_at_ms: Some(now_ms() + 300_000),
                },
                now_ms(),
            )
        })
        .unwrap();

    let coord_a = bound(
        PrincipalRole::Coordinator,
        &run_a,
        &claim_a.dispatch_id,
        claim_a.epoch as u64,
    );

    // 1. Cross-Run attacks from Coordinator A against Run B MUST ALL FAIL!
    let stop_b = exec(
        &svc,
        &coord_a,
        "atk-stop-b",
        "worker.stop",
        json!({ "taskId": task_b_root }),
    );
    assert!(
        !stop_b.ok,
        "R4-03: Coord A MUST NOT stop Run B task: {stop_b:?}"
    );

    let abandon_b = exec(
        &svc,
        &coord_a,
        "atk-abandon-b",
        "worker.abandon",
        json!({ "dispatchId": claim_b_child.dispatch_id }),
    );
    assert!(
        !abandon_b.ok,
        "R4-03: Coord A MUST NOT abandon Run B dispatch: {abandon_b:?}"
    );

    let answer_b = exec(
        &svc,
        &coord_a,
        "atk-answer-b",
        "question.answer",
        json!({ "questionId": q_b, "dispatchId": claim_b_child.dispatch_id, "revision": "1", "body": "Hijacked" }),
    );
    assert!(
        !answer_b.ok,
        "R4-03: Coord A MUST NOT answer Run B question: {answer_b:?}"
    );

    let gate_res_b = exec(
        &svc,
        &coord_a,
        "atk-gate-b",
        "gate.resolve",
        json!({ "gateId": gate_b, "revision": "1", "decision": "allow" }),
    );
    assert!(
        !gate_res_b.ok,
        "R4-03: Coord A MUST NOT resolve Run B gate: {gate_res_b:?}"
    );

    // 2. Privilege escalation via `task.create` with `parentTaskId: null` and elevated scope or coordinator role MUST FAIL!
    let escalate_scope = exec(
        &svc,
        &coord_a,
        "atk-escalate-scope",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Escalated root",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read", "worktree:write"]
        }),
    );
    assert!(
        !escalate_scope.ok && escalate_scope.error.as_ref().unwrap().code == ErrorCode::ScopeDenied,
        "R4-03: Coord A (only worktree:read) MUST NOT bypass parent subset check via parentTaskId=null: {escalate_scope:?}"
    );

    let priv_root = exec(
        &svc,
        &coord_a,
        "atk-priv-root",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Self-minted coordinator",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator" },
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(
        !priv_root.ok && priv_root.error.as_ref().unwrap().code == ErrorCode::ScopeDenied,
        "R4-03: Coordinator MUST NOT mint a privileged coordinator root task: {priv_root:?}"
    );

    // Legitimate delegation within Coord A's scope succeeds AND Core automatically binds parent_task_id = task_a_coord & role = 'worker'!
    let ok_child = exec(
        &svc,
        &coord_a,
        "ok-child-a",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Legit child A",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(ok_child.ok, "{ok_child:?}");
    let ok_child_id = ok_child.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let (parent_id, role): (Option<String>, String) = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT parent_task_id, role FROM tasks WHERE id = ?1",
                    [&ok_child_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(parent_id.as_deref(), Some(task_a_coord.as_str()));
    assert_eq!(role, "worker");

    // 3. Assert Run B tasks, subtree, dispatch, gate, question, and approval are ALL completely unchanged!
    svc.with_store(|s| {
        let b_root_state: String = s
            .conn
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                [&task_b_root],
                |r| r.get(0),
            )
            .unwrap();
        let b_child_state: String = s
            .conn
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                [&task_b_child],
                |r| r.get(0),
            )
            .unwrap();
        let b_disp_state: String = s
            .conn
            .query_row(
                "SELECT state FROM dispatches WHERE id = ?1",
                [&claim_b_child.dispatch_id],
                |r| r.get(0),
            )
            .unwrap();
        let q_status: String = s
            .conn
            .query_row("SELECT status FROM questions WHERE id = ?1", [&q_b], |r| {
                r.get(0)
            })
            .unwrap();
        let g_state: String = s
            .conn
            .query_row("SELECT state FROM gates WHERE id = ?1", [&gate_b], |r| {
                r.get(0)
            })
            .unwrap();
        let a_state: String = s
            .conn
            .query_row(
                "SELECT state FROM approvals WHERE id = ?1",
                [&appr_b],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(b_root_state, "running");
        assert_eq!(b_child_state, "waiting_input");
        assert_eq!(b_disp_state, "active");
        assert_eq!(q_status, "open");
        assert_eq!(g_state, "open");
        assert_eq!(a_state, "open");
        Ok(())
    })
    .unwrap();
}

/// R4-04: Handoff ack MUST prove the REAL recipient session in the target Run consumed & acked the
/// exact mailbox delivery at the current consumerGeneration. Source task, Desktop Human, other Worker,
/// stale consumerGeneration, and unconsumed delivery MUST all be rejected; reconnect delivers once.
#[test]
fn r4_04_handoff_ack_requires_real_recipient_consumption_delivery_id_and_generation() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-04").unwrap();
    let h = human();
    let _ = exec(
        &svc,
        &h,
        "r404-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 5 }),
    );

    let run_id = exec(
        &svc,
        &h,
        "r404-run",
        "run.create",
        json!({ "projectId": "repo-h", "baseRef": "main", "objective": "Handoff proof", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();

    let src_task = exec(
        &svc,
        &h,
        "r404-src",
        "task.create",
        json!({ "runId": run_id, "title": "Source task", "agentId": "Claude Code", "requestedScope": ["worktree:read"] }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let dst_task = exec(
        &svc,
        &h,
        "r404-dst",
        "task.create",
        json!({ "runId": run_id, "title": "Target task", "agentId": "Codex", "requestedScope": ["worktree:read"] }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let other_task = exec(
        &svc,
        &h,
        "r404-other",
        "task.create",
        json!({ "runId": run_id, "title": "Bystander worker", "agentId": "Codex", "requestedScope": ["worktree:read"] }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    let c1 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c3 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    for c in [&c1, &c2, &c3] {
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
    }
    let src_c = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == src_task)
        .unwrap();
    let dst_c = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == dst_task)
        .unwrap();
    let oth_c = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == other_task)
        .unwrap();

    let src_w = bound(
        PrincipalRole::Worker,
        &run_id,
        &src_c.dispatch_id,
        src_c.epoch as u64,
    );
    let dst_w = bound(
        PrincipalRole::Worker,
        &run_id,
        &dst_c.dispatch_id,
        dst_c.epoch as u64,
    );
    let oth_w = bound(
        PrincipalRole::Worker,
        &run_id,
        &oth_c.dispatch_id,
        oth_c.epoch as u64,
    );

    // Prepare & confirm handoff targeting `dst_task`
    let prep = exec(
        &svc,
        &h,
        "r404-prep",
        "handoff.prepare",
        json!({
            "sourceTaskId": src_task,
            "sourceRevision": 1,
            "targetThread": dst_task,
            "budgetBytes": 4096,
            "items": [{ "itemId": "diag-1", "kind": "summary", "label": "internal", "content": "sanitized findings", "priority": 10 }]
        }),
    );
    assert!(prep.ok, "{prep:?}");
    let pv = prep.result.unwrap();
    let hid = pv["handoffId"].as_str().unwrap().to_string();
    let phash = pv["previewHash"].as_str().unwrap().to_string();

    let conf = exec(
        &svc,
        &h,
        "r404-conf",
        "handoff.confirm",
        json!({
            "handoffId": hid,
            "targetThread": dst_task,
            "previewHash": phash,
            "runId": run_id,
            "deliveryMode": "native"
        }),
    );
    assert!(conf.ok, "{conf:?}");
    let conf_val = conf.result.unwrap();
    assert_eq!(conf_val["deliveryState"], json!("pending"));
    let delivery_id = conf_val["deliveryId"]
        .as_str()
        .expect("R4-04: handoff.confirm must return bound deliveryId")
        .to_string();

    // Disconnect/reconnect retry of confirm MUST NOT re-deliver (`EffectUnknown`)!
    let conf_again = exec(
        &svc,
        &h,
        "r404-conf-retry-after-reconnect",
        "handoff.confirm",
        json!({
            "handoffId": hid,
            "targetThread": dst_task,
            "previewHash": phash,
            "runId": run_id,
            "deliveryMode": "native"
        }),
    );
    assert!(!conf_again.ok && conf_again.error.unwrap().code == ErrorCode::EffectUnknown);

    // 1. Desktop Human (from source UI) MUST NOT ack recipient delivery!
    let human_ack = exec(
        &svc,
        &h,
        "r404-ack-human",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(
        !human_ack.ok,
        "R4-04: Desktop Human MUST NOT forge recipient handoff.ack!"
    );

    // 2. Source worker MUST NOT ack its own handoff!
    let src_ack = exec(
        &svc,
        &src_w,
        "r404-ack-src",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(!src_ack.ok, "R4-04: Source worker MUST NOT ack handoff!");

    // 3. Other bystander worker MUST NOT ack!
    let oth_ack = exec(
        &svc,
        &oth_w,
        "r404-ack-oth",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(!oth_ack.ok, "R4-04: Unrelated worker MUST NOT ack handoff!");

    // 4. Target worker BEFORE consuming & acking mailbox delivery MUST FAIL!
    let unconsumed_ack = exec(
        &svc,
        &dst_w,
        "r404-ack-unconsumed",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(
        !unconsumed_ack.ok,
        "R4-04: Unconsumed mailbox delivery MUST NOT transition handoff to injected!"
    );

    // 5. Target checks & acks mail at gen=1, then mailbox generation bumps to 2 -> stale gen=1 ack MUST FAIL!
    let checked = exec(
        &svc,
        &dst_w,
        "r404-check-1",
        "mail.check",
        json!({ "mailboxId": dst_task }),
    );
    assert!(checked.ok, "{checked:?}");
    let deliveries = checked.result.unwrap()["deliveries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(deliveries.len(), 1);
    assert_eq!(
        deliveries[0]["deliveryId"].as_str(),
        Some(delivery_id.as_str())
    );

    // Bump consumer generation (simulating reconnect/takeover)
    let new_gen = svc
        .commit(|s| s.bump_mailbox_generation(&dst_task))
        .unwrap();
    assert_eq!(new_gen, 2);

    let stale_ack = exec(
        &svc,
        &dst_w,
        "r404-ack-stale-gen",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(
        !stale_ack.ok,
        "R4-04: Stale consumerGeneration MUST NOT transition handoff to injected!"
    );

    // 6. After lease expires / reconnect, target re-checks under gen=2, acks delivery under gen=2, then handoff.ack succeeds!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE deliveries SET lease_until = 0 WHERE id = ?1",
                [&delivery_id],
            )
            .map_err(|e| super::scheduler::store_err("expire lease", e))?;
        Ok(())
    })
    .unwrap();
    let checked2 = exec(
        &svc,
        &dst_w,
        "r404-check-2",
        "mail.check",
        json!({ "mailboxId": dst_task }),
    );
    assert!(checked2.ok, "{checked2:?}");
    let del2 = checked2.result.unwrap()["deliveries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(del2.len(), 1);
    assert_eq!(del2[0]["consumerGeneration"].as_u64(), Some(2));
    assert_eq!(del2[0]["redelivered"], json!(true));

    let mail_ack = exec(
        &svc,
        &dst_w,
        "r404-mail-ack-2",
        "mail.ack",
        json!({ "mailboxId": dst_task, "deliveryId": delivery_id, "consumerGeneration": 2 }),
    );
    assert!(mail_ack.ok, "{mail_ack:?}");

    let final_ack = exec(
        &svc,
        &dst_w,
        "r404-ack-ok",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 2 }),
    );
    assert!(
        final_ack.ok,
        "R4-04: Verified target recipient ack should succeed: {final_ack:?}"
    );
    assert_eq!(
        final_ack.result.unwrap()["deliveryState"],
        json!("injected")
    );

    // Verify mailbox has ONLY 1 delivery total (delivered once across reconnect)
    let total_deliveries: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT COUNT(*) FROM deliveries WHERE mailbox_id = ?1",
                    [&dst_task],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(total_deliveries, 1);
}
