//! Round 5 P0 regression tests (R5-01 & R5-02):
//! - R5-01: External MCP approval write binding, re-auth, atomic write, duplicate reject, failure recovery.
//! - R5-02: Unified transactional authority across `task.create` and `domain.execute -> delegate.task`.

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole,
};
use super::service::{OrchestrationClient, OrchestrationService};
use super::store::now_ms;
use serde_json::{Value, json};
use std::sync::Arc;

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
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

fn exec_client(
    client: &OrchestrationClient,
    principal: &AuthenticatedPrincipal,
    req_id: &str,
    command: &str,
    params: Value,
) -> super::contract::OrchestrationResponse {
    client.execute(
        principal,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: req_id.into(),
            command: command.into(),
            params,
        },
    )
}

/// R5-01: Real HTTP `/mcp` `supervised.propose_write` -> human `approval.decide` ->
/// cross-grant reject -> disk obstacle failure leaves approval recoverable -> obstacle cleared ->
/// retry succeeds atomically -> duplicate consumption rejected without overwriting file.
#[tokio::test]
async fn r5_01_external_mcp_approval_write_succeeds_rejects_replay_and_recovers_from_failure() {
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("proj-mcp");
    std::fs::create_dir_all(&proj).unwrap();

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r5-01").unwrap());
    let client = OrchestrationClient::new(svc.clone());
    let h = human();

    let run_id = exec_client(
        &client,
        &h,
        "r501-run",
        "run.create",
        json!({ "projectId": proj.to_string_lossy(), "baseRef": "main", "objective": "MCP write", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_id = exec_client(
        &client,
        &h,
        "r501-task",
        "task.create",
        json!({ "runId": run_id, "title": "MCP task", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    assert!(
        exec_client(
            &client,
            &h,
            "r501-mcp-on",
            "remote.settings_update",
            json!({ "externalMcpEnabled": true }),
        )
        .ok
    );
    let st = exec_client(&client, &h, "r501-st", "mcp.server_status", json!({}))
        .result
        .unwrap();
    let addr = st["address"].as_str().unwrap().to_string();
    let mcp_url = format!("http://{addr}/mcp");

    let grant1 = exec_client(
        &client,
        &h,
        "r501-g1",
        "mcp.grant_create",
        json!({
            "subject": "mcp-writer-1",
            "mode": "supervised",
            "resourceScope": {
                "allowedRunIds": [run_id],
                "allowedProjectRoots": [proj.to_string_lossy()]
            },
            "ttlMs": 300_000
        }),
    )
    .result
    .unwrap();
    let token1 = grant1["token"].as_str().unwrap().to_string();

    let grant2 = exec_client(
        &client,
        &h,
        "r501-g2",
        "mcp.grant_create",
        json!({
            "subject": "mcp-writer-2",
            "mode": "supervised",
            "resourceScope": {
                "allowedRunIds": [run_id],
                "allowedProjectRoots": [proj.to_string_lossy()]
            },
            "ttlMs": 300_000
        }),
    )
    .result
    .unwrap();
    let token2 = grant2["token"].as_str().unwrap().to_string();

    let http = reqwest::Client::new();
    let prop_res = http
        .post(&mcp_url)
        .bearer_auth(&token1)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "supervised.propose_write",
                "arguments": {
                    "runId": run_id,
                    "taskId": task_id,
                    "dispatchId": claim.dispatch_id,
                    "projectRoot": proj.to_string_lossy(),
                    "path": "nested/result.txt",
                    "content": "atomic-verified-content-r501\n",
                    "summary": "Write result file"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(prop_res.status(), 200);
    let prop_body: Value = prop_res.json().await.unwrap();
    let sc = &prop_body["result"]["structuredContent"];
    let appr_id = sc["approvalId"].as_str().unwrap().to_string();
    let preview_hash = sc["previewHash"].as_str().unwrap().to_string();

    // Human approves the proposal.
    assert!(
        exec_client(
            &client,
            &h,
            "r501-approve",
            "approval.decide",
            json!({
                "approvalId": appr_id,
                "expectedRevision": 1,
                "expectedOwnerLabel": "main",
                "previewHash": preview_hash,
                "decision": "allow"
            }),
        )
        .ok
    );

    // Cross-grant apply (token2 attempting to consume token1's approval) MUST be rejected with 403!
    let cross_grant_res = http
        .post(&mcp_url)
        .bearer_auth(&token2)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "supervised.apply_approved_write",
                "arguments": { "approvalId": appr_id }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        cross_grant_res.status(),
        403,
        "R5-01: Different grant MUST NOT consume another grant's approval!"
    );

    // Inject a real filesystem obstacle: create a directory at `nested/result.txt` so atomic persist fails!
    let target_file = proj.join("nested/result.txt");
    std::fs::create_dir_all(&target_file).unwrap();
    let failed_apply = http
        .post(&mcp_url)
        .bearer_auth(&token1)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "supervised.apply_approved_write",
                "arguments": { "approvalId": appr_id }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        failed_apply.status(),
        500,
        "R5-01: Real disk write failure MUST return 500 instead of silently succeeding or crashing SQL!"
    );
    // Approval MUST remain unconsumed so operator can clear the obstacle and recover!
    let consumed_after_fail: Option<i64> = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT consumed_at FROM approvals WHERE id = ?1",
                    [&appr_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(
        consumed_after_fail.is_none(),
        "R5-01: Failed write MUST NOT permanently consume the approval!"
    );

    // Clear the obstacle and retry apply -> MUST succeed and write exact file content!
    std::fs::remove_dir(&target_file).unwrap();
    let ok_apply = http
        .post(&mcp_url)
        .bearer_auth(&token1)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "supervised.apply_approved_write",
                "arguments": { "approvalId": appr_id }
            }
        }))
        .send()
        .await
        .unwrap();
    let ok_status = ok_apply.status();
    let ok_text = ok_apply.text().await.unwrap();
    assert_eq!(
        ok_status, 200,
        "R5-01: Retry after clearing disk obstacle MUST succeed! body={ok_text}"
    );
    let ok_val: Value = serde_json::from_str(&ok_text).unwrap();
    assert_eq!(ok_val["result"]["structuredContent"]["written"], true);
    assert_eq!(
        std::fs::read_to_string(&target_file).unwrap(),
        "atomic-verified-content-r501\n"
    );

    // Duplicate consumption of the same approval MUST be rejected (409) without overwriting the file!
    std::fs::write(&target_file, "sentinel-post-apply\n").unwrap();
    let dup_apply = http
        .post(&mcp_url)
        .bearer_auth(&token1)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "supervised.apply_approved_write",
                "arguments": { "approvalId": appr_id }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(
        dup_apply.status(),
        409,
        "R5-01: Duplicate consumption of an applied approval MUST be rejected with 409!"
    );
    assert_eq!(
        std::fs::read_to_string(&target_file).unwrap(),
        "sentinel-post-apply\n"
    );

    client.shutdown();
}

/// R5-02: Unify transactional authority between `task.create` and `domain.execute -> delegate.task`.
/// Blocks cross-run, cross-subtree, privileged root creation, and scope escalation on BOTH paths.
#[test]
fn r5_02_cross_run_and_cross_subtree_delegation_unified_across_task_create_and_domain_execute() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r5-02").unwrap();
    let h = human();

    let run_a = exec(
        &svc,
        &h,
        "r502-ra",
        "run.create",
        json!({ "projectId": "repo-a", "baseRef": "main", "objective": "Run A", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let run_b = exec(
        &svc,
        &h,
        "r502-rb",
        "run.create",
        json!({ "projectId": "repo-b", "baseRef": "main", "objective": "Run B", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();

    let coord_a1 = exec(
        &svc,
        &h,
        "r502-a1",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Coord A1",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator" },
            "requestedScope": ["delegate.task", "worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let sibling_a2 = exec(
        &svc,
        &h,
        "r502-a2",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Sibling A2",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let root_b1 = exec(
        &svc,
        &h,
        "r502-b1",
        "task.create",
        json!({
            "runId": run_b,
            "title": "Root B1",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    let claim_a1 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    assert_eq!(claim_a1.task_id, coord_a1);
    svc.commit(|s| s.mark_dispatch_active(&claim_a1.dispatch_id, now_ms()))
        .unwrap();
    let coord = bound_principal(
        PrincipalRole::Coordinator,
        &run_a,
        &claim_a1.dispatch_id,
        claim_a1.epoch as u64,
    );

    // 1. Cross-Run delegation via `domain.execute -> delegate.task` MUST be denied!
    let cross_run_del = exec(
        &svc,
        &coord,
        "r502-del-cross-run",
        "domain.execute",
        json!({
            "action": "delegate.task",
            "runId": run_b,
            "parentTaskId": root_b1,
            "title": "Injected cross-run child",
            "agentId": "Codex",
            "requestedScope": ["worktree:read"],
            "spec": {},
            "strictBudget": false
        }),
    );
    assert!(
        !cross_run_del.ok,
        "R5-02: delegate.task MUST reject cross-run delegation! got {cross_run_del:?}"
    );
    assert_eq!(cross_run_del.error.unwrap().code, ErrorCode::ScopeDenied);

    // 2. Cross-Subtree delegation inside Run A (targeting sibling_a2) MUST be denied on BOTH paths!
    let cross_sub_tc = exec(
        &svc,
        &coord,
        "r502-tc-cross-sub",
        "task.create",
        json!({
            "runId": run_a,
            "parentTaskId": sibling_a2,
            "title": "Hijack sibling via task.create",
            "agentId": "Codex",
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(!cross_sub_tc.ok);
    let cross_sub_del = exec(
        &svc,
        &coord,
        "r502-del-cross-sub",
        "domain.execute",
        json!({
            "action": "delegate.task",
            "runId": run_a,
            "parentTaskId": sibling_a2,
            "title": "Hijack sibling via delegate.task",
            "agentId": "Codex",
            "requestedScope": ["worktree:read"],
            "spec": {},
            "strictBudget": false
        }),
    );
    assert!(
        !cross_sub_del.ok,
        "R5-02: delegate.task MUST reject cross-subtree parent! got {cross_sub_del:?}"
    );
    assert_eq!(cross_sub_del.error.unwrap().code, ErrorCode::ScopeDenied);

    // 3. Privileged coordinator role minting via delegate.task MUST be denied!
    let priv_del = exec(
        &svc,
        &coord,
        "r502-del-priv",
        "domain.execute",
        json!({
            "action": "delegate.task",
            "runId": run_a,
            "parentTaskId": coord_a1,
            "title": "Fake coord",
            "agentId": "Codex",
            "requestedScope": ["worktree:read"],
            "spec": { "role": "coordinator" },
            "strictBudget": false
        }),
    );
    assert!(!priv_del.ok);
    assert_eq!(priv_del.error.unwrap().code, ErrorCode::ScopeDenied);

    // 4. Scope escalation above parent (`worktree:write`) MUST be denied!
    let esc_del = exec(
        &svc,
        &coord,
        "r502-del-esc",
        "domain.execute",
        json!({
            "action": "delegate.task",
            "runId": run_a,
            "parentTaskId": coord_a1,
            "title": "Escalate scope",
            "agentId": "Codex",
            "requestedScope": ["worktree:write"],
            "spec": {},
            "strictBudget": false
        }),
    );
    assert!(!esc_del.ok);
    assert_eq!(esc_del.error.unwrap().code, ErrorCode::ScopeDenied);

    // Verify Run B and sibling A2 still have ZERO injected children!
    let (run_b_tasks, a2_children): (i64, i64) = svc
        .with_store(|s| {
            let b: i64 = s
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM tasks WHERE run_id = ?1",
                    [&run_b],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let c: i64 = s
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM tasks WHERE parent_task_id = ?1",
                    [&sibling_a2],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            Ok((b, c))
        })
        .unwrap();
    assert_eq!(run_b_tasks, 1);
    assert_eq!(a2_children, 0);

    // 5. Legitimate in-subtree attenuated delegation succeeds with Core-enforced worker role!
    let ok_del = exec(
        &svc,
        &coord,
        "r502-del-ok",
        "domain.execute",
        json!({
            "action": "delegate.task",
            "runId": run_a,
            "parentTaskId": coord_a1,
            "title": "Legitimate child",
            "agentId": "Codex",
            "requestedScope": ["worktree:read"],
            "spec": {},
            "strictBudget": false
        }),
    );
    assert!(ok_del.ok, "{ok_del:?}");
    let child_id = ok_del.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let (parent_id, role): (Option<String>, String) = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT parent_task_id, role FROM tasks WHERE id = ?1",
                    [&child_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(parent_id.as_deref(), Some(coord_a1.as_str()));
    assert_eq!(role, "worker");
}
