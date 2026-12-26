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

    svc.with_store(|s| {
        let scrubbed: bool = s
            .conn
            .query_row(
                "SELECT a.canonical_args_json IS NULL AND w.content_text=''
            FROM approvals a JOIN external_mcp_write_ops w ON w.approval_id=a.id WHERE a.id=?1",
                [&appr_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(scrubbed);
        Ok(())
    })
    .unwrap();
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

    // Simulate loss of the database receipt after a successful atomic replacement.
    use super::p3_external_mcp_write::{apply_approved_write, propose_supervised_write};
    let grant = svc
        .with_store(|s| Ok(s.verify_external_mcp_token(&token1, now_ms()).unwrap()))
        .unwrap();
    let marker = "pending-MCP-private-write-8e743";
    let (_, ticket) = propose_supervised_write(
        &svc,
        &grant,
        &json!({
            "runId":run_id,"taskId":task_id,"dispatchId":claim.dispatch_id,"projectRoot":proj,
            "path":"interrupted.txt","content":marker,"summary":"Receipt recovery"
        }),
        now_ms(),
    )
    .unwrap();
    let operation = ticket["operationId"].as_str().unwrap();
    let args = json!({"approvalId":ticket["approvalId"]});
    assert!(
        exec_client(
            &client,
            &h,
            "r501-approve-interrupted",
            "approval.decide",
            json!({
                "approvalId":ticket["approvalId"],"expectedRevision":1,"expectedOwnerLabel":"main",
                "previewHash":ticket["previewHash"],"decision":"allow"
            })
        )
        .ok
    );
    let backup = dir.path().join("pending.sqlite");
    svc.with_store(|s| s.backup_to_path(&backup)).unwrap();
    assert!(
        !std::fs::read(backup)
            .unwrap()
            .windows(marker.len())
            .any(|w| w == marker.as_bytes())
    );
    svc.with_store(|s| {
        s.conn
            .execute_batch(
                "CREATE TEMP TRIGGER lose_receipt BEFORE UPDATE OF state
        ON external_mcp_write_ops WHEN NEW.state='applied'
        BEGIN SELECT RAISE(ABORT,'receipt lost'); END;",
            )
            .map_err(|e| e.to_string())
    })
    .unwrap();
    assert_eq!(
        apply_approved_write(&svc, &grant, &args, now_ms())
            .unwrap_err()
            .1,
        "orch.error.effectUnknown"
    );
    let target = proj.join("interrupted.txt");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), marker);
    svc.with_store(|s| {
        s.conn
            .execute_batch("DROP TRIGGER lose_receipt")
            .map_err(|e| e.to_string())
    })
    .unwrap();
    std::fs::write(&target, "changed").unwrap();
    assert!(apply_approved_write(&svc, &grant, &args, now_ms()).is_err());
    let confirm =
        || svc.commit(|s| s.reconcile(&task_id, operation, true, "desktop:main", now_ms()));
    assert_eq!(confirm().unwrap_err().code, ErrorCode::EffectUnknown);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "changed");
    std::fs::write(&target, marker).unwrap();
    confirm().unwrap();
    assert!(confirm().is_err());
    let closed:bool=svc.with_store(|s|s.conn.query_row(
        "SELECT a.consumed_at IS NOT NULL AND w.content_text='' AND w.state='applied' AND e.state='confirmed'
         FROM external_mcp_write_ops w JOIN approvals a ON a.id=w.approval_id
         JOIN effects e ON e.operation_id=w.operation_id WHERE w.operation_id=?1",
        [operation],|r|r.get(0)).map_err(|e|e.to_string())).unwrap();
    assert!(closed);
    assert!(apply_approved_write(&svc, &grant, &args, now_ms()).is_err());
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

    let bogus = exec(
        &svc,
        &coord,
        "r502-fake-origin",
        "task.create",
        json!({
            "runId":run_a,"title":"Forged revision","agentId":"Codex","spec":{"originTaskId":root_b1}
        }),
    );
    assert_eq!(bogus.error.unwrap().code, ErrorCode::ScopeDenied);
    let revoke = |revoked: Option<i64>| {
        svc.commit(|s| {
            s.conn
                .execute(
                    "UPDATE grants SET revoked_at=?1,labels_json='[\"internal\"]',
            destinations_json='[\"local:workspace\"]',expires_at=?2 WHERE dispatch_id=?3",
                    rusqlite::params![revoked, now_ms() + 300000, claim_a1.dispatch_id],
                )
                .unwrap();
            Ok(())
        })
        .unwrap()
    };
    revoke(Some(now_ms()));
    let denied = exec(
        &svc,
        &coord,
        "r502-revoked",
        "task.create",
        json!({
            "runId":run_a,"title":"Revoked","agentId":"Codex","requestedScope":["worktree:read"]
        }),
    );
    assert_eq!(denied.error.unwrap().code, ErrorCode::Unauthorized);
    revoke(None);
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
    // Both unrelated roots remain runnable while the coordinator holds its slot.
    svc.commit(|s| Ok(s.set_max_concurrent_slots(4))).unwrap();
    let child = loop {
        let next = svc
            .commit(|s| s.claim_next(now_ms()))
            .unwrap()
            .expect("child queued");
        if next.task_id == child_id {
            break next;
        }
    };
    svc.commit(|s| s.mark_dispatch_active(&child.dispatch_id, now_ms()))
        .unwrap();
    let inherited: bool = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT g.labels_json=p.labels_json AND g.destinations_json=p.destinations_json
         AND g.expires_at<=p.expires_at AND g.actions_json='[\"worktree:read\"]'
         FROM grants g JOIN grants p ON p.id=g.parent_grant_id
         WHERE g.dispatch_id=?1 AND p.dispatch_id=?2",
                    rusqlite::params![child.dispatch_id, claim_a1.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(inherited);
    revoke(Some(now_ms()));
    let worker = bound_principal(
        PrincipalRole::Worker,
        &run_a,
        &child.dispatch_id,
        child.epoch as u64,
    );
    let stale = exec(
        &svc,
        &worker,
        "r502-child-revoked",
        "domain.execute",
        json!({"action":"workspace.read","path":"a"}),
    );
    assert_eq!(stale.error.unwrap().code, ErrorCode::Unauthorized);
}
