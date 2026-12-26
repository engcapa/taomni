//! P3 TASK-24c External MCP loopback server, TTL cap, resource scope, supervised approval,
//! immediate revocation, expiry, and Vault lock tests (AC-16 / V-16 / TC-ORCH-015).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use super::p3_external_mcp::{ExternalMcpServer, MAX_EXTERNAL_MCP_TTL_MS};
use super::service::OrchestrationService;
use super::store::now_ms;
use serde_json::{Value, json};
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

#[tokio::test]
async fn task24c_external_mcp_loopback_server_ttl_cap_scope_supervised_human_only_and_revoke() {
    let dir = tempfile::tempdir().unwrap();
    let proj_allowed = dir.path().join("proj-a");
    let proj_other = dir.path().join("proj-b");
    std::fs::create_dir_all(&proj_allowed).unwrap();
    std::fs::create_dir_all(&proj_other).unwrap();
    std::fs::write(proj_allowed.join("README.md"), "scoped-ok\n").unwrap();
    std::fs::write(proj_other.join("SECRET.txt"), "do-not-read\n").unwrap();

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-p3-mcp").unwrap());
    let h = human();

    let run_a = exec(
        &svc,
        &h,
        "m-r1",
        "run.create",
        json!({ "projectId": proj_allowed.to_string_lossy(), "baseRef": "main", "objective": "Run A", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let run_b = exec(
        &svc,
        &h,
        "m-r2",
        "run.create",
        json!({ "projectId": proj_other.to_string_lossy(), "baseRef": "main", "objective": "Run B", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_a = exec(
        &svc,
        &h,
        "m-t1",
        "task.create",
        json!({ "runId": run_a, "title": "Task A", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim_a = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim_a.dispatch_id, now_ms()))
        .unwrap();

    // 1. Grant creation rejected while switch is OFF!
    let off = exec(
        &svc,
        &h,
        "mcp-off",
        "mcp.grant_create",
        json!({
            "subject": "ext-client",
            "mode": "read_only",
            "resourceScope": { "allowedRunIds": [run_a] }
        }),
    );
    assert!(!off.ok);
    assert_eq!(off.error.unwrap().code, ErrorCode::ScopeDenied);

    // Enable ONLY externalMcpEnabled!
    assert!(
        exec(
            &svc,
            &h,
            "mcp-on",
            "remote.settings_update",
            json!({ "externalMcpEnabled": true })
        )
        .ok
    );

    // Reject TTL > 7 days, reject "auto" mode, reject wildcard "*" scope!
    assert!(
        !exec(
            &svc,
            &h,
            "mcp-ttl-bad",
            "mcp.grant_create",
            json!({
                "subject": "ext",
                "mode": "read_only",
                "resourceScope": { "allowedRunIds": [run_a] },
                "ttlMs": MAX_EXTERNAL_MCP_TTL_MS + 1
            })
        )
        .ok
    );
    assert!(
        !exec(
            &svc,
            &h,
            "mcp-mode-bad",
            "mcp.grant_create",
            json!({
                "subject": "ext",
                "mode": "auto",
                "resourceScope": { "allowedRunIds": [run_a] }
            })
        )
        .ok
    );
    assert!(
        !exec(
            &svc,
            &h,
            "mcp-wild-bad",
            "mcp.grant_create",
            json!({
                "subject": "ext",
                "mode": "read_only",
                "resourceScope": { "allowedRunIds": ["*"] }
            })
        )
        .ok
    );

    // Issue one `read_only` grant, one `supervised` grant, and one short-lived expiry grant.
    let ro_grant = exec(
        &svc,
        &h,
        "mcp-ro",
        "mcp.grant_create",
        json!({
            "subject": "ext-ro",
            "mode": "read_only",
            "resourceScope": {
                "allowedRunIds": [run_a],
                "allowedProjectRoots": [proj_allowed.to_string_lossy()]
            },
            "ttlMs": 60_000
        }),
    )
    .result
    .unwrap();
    let ro_token = ro_grant["token"].as_str().unwrap().to_string();
    let ro_id = ro_grant["grantId"].as_str().unwrap().to_string();

    let sup_grant = exec(
        &svc,
        &h,
        "mcp-sup",
        "mcp.grant_create",
        json!({
            "subject": "ext-sup",
            "mode": "supervised",
            "resourceScope": {
                "allowedRunIds": [run_a],
                "allowedProjectRoots": [proj_allowed.to_string_lossy()]
            },
            "ttlMs": 60_000
        }),
    )
    .result
    .unwrap();
    let sup_token = sup_grant["token"].as_str().unwrap().to_string();

    let exp_grant = exec(
        &svc,
        &h,
        "mcp-exp",
        "mcp.grant_create",
        json!({
            "subject": "ext-exp",
            "mode": "read_only",
            "resourceScope": { "allowedRunIds": [run_a] },
            "ttlMs": 1
        }),
    )
    .result
    .unwrap();
    let exp_token = exp_grant["token"].as_str().unwrap().to_string();
    tokio::time::sleep(std::time::Duration::from_millis(15)).await;

    // Start REAL independent loopback HTTP ExternalMcpServer!
    let server = ExternalMcpServer::start_loopback(svc.clone(), 0)
        .await
        .unwrap();
    let url = format!("http://{}/mcp/v1/call", server.addr());
    let http = reqwest::Client::new();

    // Expired grant rejected with 401!
    let r_exp = http
        .post(&url)
        .bearer_auth(&exp_token)
        .json(&json!({ "tool": "runs.read", "args": { "runId": run_a } }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_exp.status(), 401);

    // Scoped run & file reads SUCCEED!
    let r_ok = http
        .post(&url)
        .bearer_auth(&ro_token)
        .json(&json!({ "tool": "runs.read", "args": { "runId": run_a } }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_ok.status(), 200);
    let f_ok = http
        .post(&url)
        .bearer_auth(&ro_token)
        .json(&json!({ "tool": "workspace.read", "args": { "projectRoot": proj_allowed.to_string_lossy(), "path": "README.md" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(f_ok.status(), 200);
    assert_eq!(
        f_ok.json::<Value>().await.unwrap()["result"]["content"],
        "scoped-ok\n"
    );

    // Cross-run and cross-project reads REJECTED (403)!
    let r_cross = http
        .post(&url)
        .bearer_auth(&ro_token)
        .json(&json!({ "tool": "runs.read", "args": { "runId": run_b } }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_cross.status(), 403);
    let f_cross = http
        .post(&url)
        .bearer_auth(&ro_token)
        .json(&json!({ "tool": "workspace.read", "args": { "projectRoot": proj_other.to_string_lossy(), "path": "SECRET.txt" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(f_cross.status(), 403);

    // Internal control, plugin invoke, and arbitrary CLI HARD-BLOCKED (403)!
    for forbidden in [
        "worker.stop",
        "run.archive",
        "approval.decide",
        "delegate_task",
        "plugin.invoke",
        "shell.exec",
    ] {
        let r = http
            .post(&url)
            .bearer_auth(&sup_token)
            .json(&json!({ "tool": forbidden, "args": {} }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403, "tool '{forbidden}' MUST be hard-blocked!");
    }

    // `read_only` CANNOT propose supervised write (403); `supervised` creates Core `person_only` approval (202)!
    let ro_write = http
        .post(&url)
        .bearer_auth(&ro_token)
        .json(&json!({
            "tool": "supervised.propose_write",
            "args": { "runId": run_a, "taskId": task_a, "dispatchId": claim_a.dispatch_id, "path": "x.rs" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ro_write.status(), 403);

    let sup_write = http
        .post(&url)
        .bearer_auth(&sup_token)
        .json(&json!({
            "tool": "supervised.propose_write",
            "args": { "runId": run_a, "taskId": task_a, "dispatchId": claim_a.dispatch_id, "path": "x.rs", "content": "pub fn updated() {}\n", "summary": "Update x.rs" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(sup_write.status(), 202);
    let sw_body: Value = sup_write.json().await.unwrap();
    assert_eq!(sw_body["status"], "awaiting_human_approval");
    assert_eq!(sw_body["personOnly"], true);

    // Immediate revocation (`mcp.grant_revoke`) rejects subsequent call with 401!
    assert!(
        exec(
            &svc,
            &h,
            "mcp-rev",
            "mcp.grant_revoke",
            json!({ "grantId": ro_id })
        )
        .ok
    );
    let after_rev = http
        .post(&url)
        .bearer_auth(&ro_token)
        .json(&json!({ "tool": "runs.read", "args": { "runId": run_a } }))
        .send()
        .await
        .unwrap();
    assert_eq!(after_rev.status(), 401);

    // Vault lock rejects External MCP with 423!
    svc.on_vault_locked(now_ms()).unwrap();
    let locked = http
        .post(&url)
        .bearer_auth(&sup_token)
        .json(&json!({ "tool": "runs.read", "args": { "runId": run_a } }))
        .send()
        .await
        .unwrap();
    assert_eq!(locked.status(), 423);
    svc.on_vault_unlocked();

    // Disabling `externalMcpEnabled` immediately rejects valid token with 403!
    assert!(
        exec(
            &svc,
            &h,
            "mcp-off-again",
            "remote.settings_update",
            json!({ "externalMcpEnabled": false })
        )
        .ok
    );
    let after_off = http
        .post(&url)
        .bearer_auth(&sup_token)
        .json(&json!({ "tool": "runs.read", "args": { "runId": run_a } }))
        .send()
        .await
        .unwrap();
    assert_eq!(after_off.status(), 403);

    server.stop();
}
