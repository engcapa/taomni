//! Round 4 P1 regression tests exposing & verifying:
//! - R4-11: External MCP runtime lifecycle (start/stop/socket release), standard MCP JSON-RPC `/mcp`
//!   (`initialize`, `tools/list`, `tools/call`), cross-task/dispatch/path-escape denial on
//!   `supervised.propose_write`, and post-approval re-auth on `supervised.apply_approved_write`.
//! - R4-12: IM policy checked BEFORE dedupe cache (revoked replay never leaks old business data),
//!   mandatory template-to-repo binding (no fake "im-workspace"), and IM adapter `fleet approve`.
//! - R4-13: Fail-closed `domain_auth` when grant or bound worktree is missing, worker `domain.execute`,
//!   real workspace file search (ignoring caller `corpus`), and real `domain.notification` event.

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

fn bound_worker(run_id: &str, dispatch_id: &str, epoch: u64) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("worker:{dispatch_id}"),
        role: PrincipalRole::Worker,
        channel: "cli".into(),
        device_id: None,
        run_id: Some(run_id.into()),
        dispatch_id: Some(dispatch_id.into()),
        epoch: Some(epoch),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    }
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

/// R4-11: External MCP runtime auto-starts/stops with `externalMcpEnabled`, speaks standard
/// JSON-RPC `/mcp`, validates task/dispatch/root ownership on `supervised.propose_write`,
/// re-authenticates before applying human-approved writes, and releases listening socket on stop.
#[tokio::test]
async fn r4_11_external_mcp_runtime_lifecycle_standard_jsonrpc_validation_and_reauth() {
    let dir = tempfile::tempdir().unwrap();
    let proj_a = dir.path().join("proj-a");
    let proj_b = dir.path().join("proj-b");
    std::fs::create_dir_all(&proj_a).unwrap();
    std::fs::create_dir_all(&proj_b).unwrap();
    std::fs::write(proj_a.join("README.md"), "hello-proj-a\n").unwrap();
    std::fs::write(proj_b.join("SECRET.txt"), "top-secret\n").unwrap();

    let svc = Arc::new(OrchestrationService::open_persistent(dir.path(), "gen-r4-11").unwrap());
    let client = OrchestrationClient::new(svc.clone());
    let h = human();

    let run_a = exec_client(
        &client,
        &h,
        "m11-ra",
        "run.create",
        json!({ "projectId": proj_a.to_string_lossy(), "baseRef": "main", "objective": "A", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let run_b = exec_client(
        &client,
        &h,
        "m11-rb",
        "run.create",
        json!({ "projectId": proj_b.to_string_lossy(), "baseRef": "main", "objective": "B", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_a = exec_client(
        &client,
        &h,
        "m11-ta",
        "task.create",
        json!({ "runId": run_a, "title": "Task A", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_b = exec_client(
        &client,
        &h,
        "m11-tb",
        "task.create",
        json!({ "runId": run_b, "title": "Task B", "agentId": "Claude Code" }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim_a = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim_a.dispatch_id, now_ms()))
        .unwrap();

    // 1. Default OFF: server MUST NOT be running!
    let st0 = exec_client(&client, &h, "m11-st0", "mcp.server_status", json!({}))
        .result
        .unwrap();
    assert_eq!(st0["enabled"], false);
    assert_eq!(st0["running"], false);

    // 2. Enabling `externalMcpEnabled` via runtime MUST start real loopback MCP server!
    assert!(
        exec_client(
            &client,
            &h,
            "m11-on",
            "remote.settings_update",
            json!({ "externalMcpEnabled": true }),
        )
        .ok
    );
    let st1 = exec_client(&client, &h, "m11-st1", "mcp.server_status", json!({}))
        .result
        .unwrap();
    assert_eq!(st1["enabled"], true);
    assert_eq!(
        st1["running"], true,
        "R4-11: Enabling externalMcpEnabled MUST start live ExternalMcpServer!"
    );
    let addr = st1["address"]
        .as_str()
        .expect("R4-11: Running MCP server must expose loopback address")
        .to_string();
    assert!(addr.starts_with("127.0.0.1:"));

    // Issue supervised grant scoped ONLY to run_a + proj_a!
    let grant_val = exec_client(
        &client,
        &h,
        "m11-grant",
        "mcp.grant_create",
        json!({
            "subject": "mcp-client",
            "mode": "supervised",
            "resourceScope": {
                "allowedRunIds": [run_a],
                "allowedProjectRoots": [proj_a.to_string_lossy()]
            },
            "ttlMs": 60_000
        }),
    )
    .result
    .unwrap();
    let token = grant_val["token"].as_str().unwrap().to_string();
    let grant_id = grant_val["grantId"].as_str().unwrap().to_string();

    // 3. Standard MCP JSON-RPC 2.0 `/mcp`: initialize -> tools/list -> tools/call!
    let mcp_url = format!("http://{addr}/mcp");
    let http = reqwest::Client::new();
    let init_res = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(init_res.status(), 200);
    let init_body: Value = init_res.json().await.unwrap();
    assert_eq!(
        init_body["result"]["serverInfo"]["name"],
        "taomni-external-mcp"
    );

    let list_res = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }))
        .send()
        .await
        .unwrap();
    assert_eq!(list_res.status(), 200);
    let list_body: Value = list_res.json().await.unwrap();
    let tool_names: Vec<&str> = list_body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(tool_names.contains(&"runs.read"));
    assert!(tool_names.contains(&"workspace.read"));
    assert!(tool_names.contains(&"supervised.propose_write"));
    assert!(!tool_names.contains(&"worker.stop"));

    // 4. Cross-task, invalid dispatch, and path escape on `supervised.propose_write` MUST BE 403!
    let cross_task = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {
                "name": "supervised.propose_write",
                "arguments": {
                    "runId": run_a,
                    "taskId": task_b,
                    "dispatchId": claim_a.dispatch_id,
                    "projectRoot": proj_a.to_string_lossy(),
                    "path": "notes.txt",
                    "content": "bad"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(cross_task.status(), 403, "Cross-run taskId MUST be denied!");

    let bad_disp = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {
                "name": "supervised.propose_write",
                "arguments": {
                    "runId": run_a,
                    "taskId": task_a,
                    "dispatchId": "disp-nonexistent",
                    "projectRoot": proj_a.to_string_lossy(),
                    "path": "notes.txt",
                    "content": "bad"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_disp.status(), 403, "Unowned dispatchId MUST be denied!");

    let escape = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {
                "name": "supervised.propose_write",
                "arguments": {
                    "runId": run_a,
                    "taskId": task_a,
                    "dispatchId": claim_a.dispatch_id,
                    "projectRoot": proj_a.to_string_lossy(),
                    "path": "../proj-b/SECRET.txt",
                    "content": "pwned"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(escape.status(), 403, "Path escape MUST be denied!");

    // 5. Valid proposal -> desktop human approves -> grant revoked BEFORE apply -> re-auth rejects!
    let prop = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {
                "name": "supervised.propose_write",
                "arguments": {
                    "runId": run_a,
                    "taskId": task_a,
                    "dispatchId": claim_a.dispatch_id,
                    "projectRoot": proj_a.to_string_lossy(),
                    "path": "approved.txt",
                    "content": "verified-write\n"
                }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(prop.status(), 200);
    let prop_val: Value = prop.json().await.unwrap();
    let sc = &prop_val["result"]["structuredContent"];
    let appr_id = sc["approvalId"].as_str().unwrap().to_string();
    let preview_hash = sc["previewHash"].as_str().unwrap().to_string();
    assert!(
        exec_client(
            &client,
            &h,
            "m11-appr-ok",
            "approval.decide",
            json!({
                "approvalId": appr_id,
                "expectedRevision": 1,
                "expectedOwnerLabel": "main",
                "previewHash": preview_hash,
                "decision": "allow"
            })
        )
        .ok
    );
    // Revoke grant AFTER human approved -> apply MUST re-auth & reject with 401!
    assert!(
        exec_client(
            &client,
            &h,
            "m11-rev",
            "mcp.grant_revoke",
            json!({ "grantId": grant_id }),
        )
        .ok
    );
    let apply_after_rev = http
        .post(&mcp_url)
        .bearer_auth(&token)
        .json(&json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {
                "name": "supervised.apply_approved_write",
                "arguments": { "approvalId": appr_id }
            }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(apply_after_rev.status(), 401);
    assert!(!proj_a.join("approved.txt").exists());

    // 6. Disabling `externalMcpEnabled` MUST stop server and release listening socket!
    assert!(
        exec_client(
            &client,
            &h,
            "m11-off",
            "remote.settings_update",
            json!({ "externalMcpEnabled": false }),
        )
        .ok
    );
    let st2 = exec_client(&client, &h, "m11-st2", "mcp.server_status", json!({}))
        .result
        .unwrap();
    assert_eq!(st2["running"], false);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        tokio::net::TcpStream::connect(&addr).await.is_err(),
        "R4-11: Disabling External MCP MUST release the loopback listening socket!"
    );
}

/// R4-12: IM policy MUST be verified BEFORE dedupe cache (revoked replay cannot leak old Run ID),
/// template MUST bind to an explicit authorized repository (never fake "im-workspace"), and
/// IM adapter parses `fleet approve` while keeping legacy `approve`/`reject` intact.
#[test]
fn r4_12_im_policy_before_dedupe_template_repo_binding_and_adapter_command() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("bound-repo");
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
    std::fs::write(repo.join("README.md"), "bound\n").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-qm", "init"]] {
        assert!(
            std::process::Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-12").unwrap();
    let h = human();
    assert!(
        exec(
            &svc,
            &h,
            "im12-on",
            "remote.settings_update",
            json!({ "imBotEnabled": true }),
        )
        .ok
    );
    assert!(
        exec(
            &svc,
            &h,
            "im12-pol1",
            "im.policy_set",
            json!({
                "id": "pol-f",
                "platform": "feishu",
                "allowedChannels": ["oc_1"],
                "allowedSenders": ["ou_1"],
                "approvalSenders": ["ou_2"],
                "allowedTemplates": ["triage", "unbound_tpl"],
                "templateRepos": { "triage": repo.to_string_lossy() }
            }),
        )
        .ok
    );

    // 1. Template without repo binding MUST be rejected (never fake "im-workspace"!)
    let unbound = exec(
        &svc,
        &h,
        "im12-unbound",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_1",
            "messageId": "om_unbound",
            "senderId": "ou_1",
            "actionKind": "dispatch",
            "templateId": "unbound_tpl"
        }),
    );
    assert!(
        !unbound.ok,
        "R4-12: Unbound IM template MUST NOT fall back to fake 'im-workspace'!"
    );

    // 2. Bound template succeeds and creates Run bound to `repo`!
    let ok_disp = exec(
        &svc,
        &h,
        "im12-ok",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_1",
            "messageId": "om_1",
            "senderId": "ou_1",
            "actionKind": "dispatch",
            "templateId": "triage",
            "summary": "Investigate alert"
        }),
    );
    assert!(ok_disp.ok, "{ok_disp:?}");
    let run_id = ok_disp.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let stored_proj: String = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT project_id FROM runs WHERE id = ?1",
                    [&run_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(stored_proj, repo.to_string_lossy());

    // 3. Revoke sender `ou_1` from policy -> replaying SAME messageId `om_1` MUST REJECT
    //    and NEVER return old cached `runId`!
    assert!(
        exec(
            &svc,
            &h,
            "im12-pol-rev",
            "im.policy_set",
            json!({
                "id": "pol-f",
                "platform": "feishu",
                "allowedChannels": ["oc_1"],
                "allowedSenders": [],
                "approvalSenders": ["ou_2"],
                "allowedTemplates": ["triage"],
                "templateRepos": { "triage": repo.to_string_lossy() }
            }),
        )
        .ok
    );
    let same_request = exec(
        &svc,
        &h,
        "im12-ok",
        "im.ingest",
        json!({
            "platform":"feishu","channelId":"oc_1","messageId":"om_1","senderId":"ou_1",
            "actionKind":"dispatch","templateId":"triage","summary":"Investigate alert"
        }),
    );
    assert_eq!(same_request.error.unwrap().code, ErrorCode::Unauthorized);
    let replay_after_revoke = exec(
        &svc,
        &h,
        "im12-replay-revoked",
        "im.ingest",
        json!({
            "platform": "feishu",
            "channelId": "oc_1",
            "messageId": "om_1",
            "senderId": "ou_1",
            "actionKind": "dispatch",
            "templateId": "triage"
        }),
    );
    assert!(
        !replay_after_revoke.ok,
        "R4-12: Revoked sender replay MUST be denied instead of leaking cached dedupe receipt! got {replay_after_revoke:?}"
    );
    assert_eq!(
        replay_after_revoke.error.unwrap().code,
        ErrorCode::Unauthorized
    );

    // 4. IM adapter command parser supports `fleet-approve` while preserving legacy `approve`/`reject`!
    let parsed_new = crate::mobile::im_adapter::commands::parse(
        "/taomni fleet-approve appr-1 1 main hash1 allow",
        false,
    );
    assert_eq!(
        parsed_new.map(|v| v.command),
        Some("fleet-approve appr-1 1 main hash1 allow".into())
    );
    let parsed_legacy =
        crate::mobile::im_adapter::commands::parse("/taomni approve sess1234 conf1", false);
    assert_eq!(
        parsed_legacy.map(|v| v.command),
        Some("approve sess1234 conf1".into())
    );
}

/// R4-13: Fail-closed `domain_auth` when grant or bound worktree is missing; worker `domain.execute`
/// runs real workspace file search (ignoring caller `corpus`) and emits real `domain.notification` event.
#[test]
fn r4_13_domain_fail_closed_auth_real_workspace_search_and_real_notification_event() {
    let dir = tempfile::tempdir().unwrap();
    let wt_dir = dir.path().join("bound-wt");
    let attacker_dir = dir.path().join("attacker-dir");
    std::fs::create_dir_all(&wt_dir).unwrap();
    std::fs::create_dir_all(&attacker_dir).unwrap();
    std::fs::write(
        wt_dir.join("notes.md"),
        "payment callback idempotency token secret_val_999\n",
    )
    .unwrap();
    std::fs::write(attacker_dir.join("stolen.txt"), "should-never-read\n").unwrap();

    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-13").unwrap();
    let h = human();
    let run_id = exec(
        &svc,
        &h,
        "d13-r1",
        "run.create",
        json!({ "projectId": wt_dir.to_string_lossy(), "baseRef": "main", "objective": "Domain auth", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_id = exec(
        &svc,
        &h,
        "d13-t1",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Domain worker",
            "agentId": "Claude Code",
            "requestedScope": ["workspace.read", "search.local", "notification.send", "worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();
    let worker = bound_worker(&run_id, &claim.dispatch_id, claim.epoch as u64);

    // 1. No bound worktree yet -> Worker passing attacker `repoRoot` MUST be DENIED (fail-closed)!
    let no_wt = exec(
        &svc,
        &worker,
        "d13-no-wt",
        "domain.execute",
        json!({
            "action": "workspace.read",
            "repoRoot": attacker_dir.to_string_lossy(),
            "path": "stolen.txt"
        }),
    );
    assert!(
        !no_wt.ok,
        "R4-13: Missing bound worktree MUST fail closed instead of trusting caller repoRoot!"
    );

    // Bind real worktree row to this dispatch, then DELETE grants row -> MUST fail closed!
    svc.commit(|s| {
        s.conn
            .execute(
                "INSERT INTO worktrees (id, run_id, task_id, repo_root, worktree_path, branch, base_commit, owner_dispatch_id, quarantined, created_at)
                 VALUES ('wt-d13', ?1, ?2, ?3, ?3, 'main', '0000', ?4, 0, ?5)",
                rusqlite::params![run_id, task_id, wt_dir.to_string_lossy().as_ref(), claim.dispatch_id, now_ms()],
            )
            .unwrap();
        s.conn
            .execute("DELETE FROM grants WHERE dispatch_id = ?1", [&claim.dispatch_id])
            .unwrap();
        Ok(())
    })
    .unwrap();

    let no_grant = exec(
        &svc,
        &worker,
        "d13-no-grant",
        "domain.execute",
        json!({ "action": "workspace.read", "path": "notes.md" }),
    );
    assert!(
        !no_grant.ok,
        "R4-13: Missing grant row MUST fail closed instead of falling back to requested_scope!"
    );
    assert_eq!(no_grant.error.unwrap().code, ErrorCode::Unauthorized);

    // Insert authoritative stored grant -> real workspace read, real file search (ignoring caller corpus),
    // and real `domain.notification` event all succeed!
    svc.commit(|s| {
        s.conn
            .execute(
                "INSERT INTO grants (id, run_id, dispatch_id, parent_grant_id, resource_version, actions_json, labels_json, destinations_json, epoch, revoked_at, expires_at, created_at)
                 VALUES ((SELECT grant_set_id FROM dispatches WHERE id=?2), ?1, ?2, NULL, 'v1', ?3, '[\"public\",\"internal\"]', '[\"local:workspace\",\"local:desktop\"]', 1, NULL, ?4, ?5)",
                rusqlite::params![
                    run_id,
                    claim.dispatch_id,
                    json!(["workspace.read", "search.local", "notification.send", "worktree:read"]).to_string(),
                    now_ms() + 60_000,
                    now_ms()
                ],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();

    let search_res = exec(
        &svc,
        &worker,
        "d13-search",
        "domain.execute",
        json!({
            "action": "search.local",
            "query": "idempotency",
            "corpus": [{ "docId": "fake-injected", "text": "idempotency injected" }]
        }),
    );
    assert!(search_res.ok, "{search_res:?}");
    let hits = search_res.result.unwrap()["hits"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        hits.iter().any(|h| h["docId"] == "notes.md"),
        "R4-13: search.local MUST search real files in bound worktree, got {hits:?}"
    );
    assert!(
        !hits.iter().any(|h| h["docId"] == "fake-injected"),
        "R4-13: search.local MUST ignore caller-supplied corpus!"
    );

    let notif = exec(
        &svc,
        &worker,
        "d13-notif",
        "domain.execute",
        json!({
            "action": "notification.send",
            "title": "Build Done",
            "body": "All checks passed"
        }),
    );
    assert!(notif.ok, "{notif:?}");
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
    assert_eq!(
        notif_events, 1,
        "R4-13: notification.send MUST persist and emit a real domain.notification event!"
    );
}
