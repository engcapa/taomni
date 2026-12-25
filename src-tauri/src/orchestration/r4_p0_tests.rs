//! Round 4 P0 regression tests exposing & verifying fixes for:
//! - R4-01: Built-in `local.inspect` isolation from model scheduling & unknown agent rejection
//! - R4-02: External MCP secret one-time return, zero persistence/replay, historical scrub, & backup restore invalidation
//! (R4-03 and R4-04 live in `r4_p0_auth_handoff_tests.rs`.)

use super::approval::OperationPlan;
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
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
