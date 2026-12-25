//! Independent External MCP runtime handle + standard MCP Streamable HTTP JSON-RPC 2.0 router
//! (`/mcp`) alongside `/mcp/v1/call`, hardened `supervised.propose_write`, and post-approval
//! re-authenticated `supervised.apply_approved_write` (R4-11 / TASK-24c).

use super::approval::OperationPlan;
use super::contract::{ErrorCode, OrchestrationError};
use super::controlled_exec::resolve_contained_path;
use super::p3_external_mcp::VerifiedExternalMcpGrant;
use super::service::OrchestrationService;
use super::store::now_ms;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// Dedicated background thread running the loopback-only `ExternalMcpServer` HTTP listener.
/// Stopping or dropping this handle cancels axum and joins the thread so the port is released!
pub struct ExternalMcpRuntimeHandle {
    addr: SocketAddr,
    cancel: CancellationToken,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl ExternalMcpRuntimeHandle {
    pub fn start(service: Arc<OrchestrationService>, port: u16) -> Result<Self, String> {
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Result<SocketAddr, String>>();
        let handle = std::thread::Builder::new()
            .name("taomni-external-mcp".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(r) => r,
                    Err(e) => {
                        let _ = tx.send(Err(format!("external mcp runtime build failed: {e}")));
                        return;
                    }
                };
                rt.block_on(async move {
                    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
                        Ok(l) => l,
                        Err(e) => {
                            let _ = tx.send(Err(format!("external mcp bind failed: {e}")));
                            return;
                        }
                    };
                    let addr = match listener.local_addr() {
                        Ok(a) => a,
                        Err(e) => {
                            let _ = tx.send(Err(format!("external mcp addr failed: {e}")));
                            return;
                        }
                    };
                    let _ = tx.send(Ok(addr));
                    let app = build_external_mcp_router(service);
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async move { cancel_bg.cancelled().await })
                        .await;
                });
            })
            .map_err(|e| format!("spawn external mcp thread failed: {e}"))?;

        let addr = rx
            .recv()
            .map_err(|_| "external mcp startup channel closed".to_string())??;
        Ok(Self {
            addr,
            cancel,
            thread: Mutex::new(Some(handle)),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stop(&self) {
        self.cancel.cancel();
        if let Ok(mut guard) = self.thread.lock() {
            if let Some(h) = guard.take() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for ExternalMcpRuntimeHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn build_external_mcp_router(service: Arc<OrchestrationService>) -> Router {
    Router::new()
        .route("/mcp", post(handle_mcp_jsonrpc))
        .route("/mcp/v1/call", post(handle_legacy_mcp_call))
        .with_state(service)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyMcpCallBody {
    tool: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
struct McpJsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: String,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

fn is_forbidden_internal_tool(tool: &str) -> bool {
    let lower = tool.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "worker.stop"
            | "worker.abandon"
            | "worker.done"
            | "run.archive"
            | "run.approve"
            | "run.plan"
            | "run.create"
            | "task.create"
            | "gate.resolve"
            | "approval.decide"
            | "approval.transfer"
            | "delegate_task"
            | "delegate.task"
            | "plugin.invoke"
            | "shell.exec"
            | "cli.exec"
            | "settings.update"
            | "remote.settings_update"
            | "mcp.grant_create"
            | "mcp.grant_revoke"
    ) || lower.starts_with("plugin.")
        || lower.starts_with("ssh.")
        || lower.starts_with("im.")
}

fn authenticate_request(
    service: &OrchestrationService,
    headers: &HeaderMap,
    now: i64,
) -> Result<VerifiedExternalMcpGrant, (StatusCode, String)> {
    if service.is_vault_locked() {
        return Err((StatusCode::LOCKED, "vault_locked".into()));
    }
    let Some(token) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Err((StatusCode::UNAUTHORIZED, "missing_bearer_token".into()));
    };
    service
        .with_store(|s| {
            s.verify_external_mcp_token(token, now)
                .map_err(|(code, msg)| format!("{}:{msg}", code.as_u16()))
        })
        .map_err(|raw| {
            let (code_s, msg) = raw.split_once(':').unwrap_or(("401", "unauthorized"));
            let status = code_s
                .parse::<u16>()
                .ok()
                .and_then(|c| StatusCode::from_u16(c).ok())
                .unwrap_or(StatusCode::UNAUTHORIZED);
            (status, msg.to_string())
        })
}

fn resolve_authorized_project_root(
    grant: &VerifiedExternalMcpGrant,
    requested_root: Option<&str>,
) -> Result<PathBuf, (StatusCode, String)> {
    let candidate = match requested_root.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => r.to_string(),
        None if grant.resource_scope.allowed_project_roots.len() == 1 => {
            grant.resource_scope.allowed_project_roots[0].clone()
        }
        None => {
            return Err((StatusCode::FORBIDDEN, "resource_scope_denied".into()));
        }
    };
    let canon_root = std::fs::canonicalize(&candidate)
        .map_err(|_| (StatusCode::FORBIDDEN, "resource_scope_denied".into()))?;
    let allowed = grant.resource_scope.allowed_project_roots.iter().any(|p| {
        std::fs::canonicalize(p)
            .map(|c| c == canon_root)
            .unwrap_or(false)
    });
    if !allowed {
        return Err((StatusCode::FORBIDDEN, "resource_scope_denied".into()));
    }
    Ok(canon_root)
}

fn execute_external_mcp_tool(
    service: &OrchestrationService,
    grant: &VerifiedExternalMcpGrant,
    tool: &str,
    args: &Value,
    now: i64,
) -> Result<(StatusCode, Value), (StatusCode, String)> {
    let tool = tool.trim();
    if is_forbidden_internal_tool(tool) {
        let _ = service.commit(|s| {
            let _ = s.append_event(
                None,
                &grant.grant_id,
                1,
                "p3.mcp.denied",
                &json!({ "grantId": grant.grant_id, "subject": grant.subject, "tool": tool, "reason": "internal_control_denied" }),
                now,
            );
            Ok(())
        });
        return Err((StatusCode::FORBIDDEN, "internal_control_denied".into()));
    }

    match tool {
        "runs.read" => {
            let run_id = args.get("runId").and_then(Value::as_str).unwrap_or("");
            if !grant
                .resource_scope
                .allowed_run_ids
                .iter()
                .any(|r| r == run_id)
            {
                return Err((StatusCode::FORBIDDEN, "resource_scope_denied".into()));
            }
            let data = service
                .with_store(|s| {
                    let runs = s.list_runs_json().map_err(|e| e.message_key)?;
                    let matched = runs
                        .as_array()
                        .and_then(|arr| arr.iter().find(|r| r["id"] == run_id).cloned());
                    let tasks = s.list_tasks_json(Some(run_id)).map_err(|e| e.message_key)?;
                    Ok(json!({ "run": matched, "tasks": tasks }))
                })
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
            Ok((StatusCode::OK, data))
        }
        "workspace.read" => {
            let canon_root = resolve_authorized_project_root(
                grant,
                args.get("projectRoot").and_then(Value::as_str),
            )?;
            let rel_path = args.get("path").and_then(Value::as_str).unwrap_or("");
            let target = resolve_contained_path(&canon_root, Path::new(rel_path), true)
                .map_err(|_| (StatusCode::FORBIDDEN, "path_escape_denied".into()))?;
            let content = std::fs::read_to_string(&target)
                .map_err(|_| (StatusCode::NOT_FOUND, "file_not_found".into()))?;
            Ok((
                StatusCode::OK,
                json!({ "path": rel_path, "content": content }),
            ))
        }
        "supervised.propose_write" => {
            if grant.mode != "supervised" {
                return Err((StatusCode::FORBIDDEN, "read_only_grant_denied".into()));
            }
            let run_id = args.get("runId").and_then(Value::as_str).unwrap_or("");
            let task_id = args.get("taskId").and_then(Value::as_str).unwrap_or("");
            let dispatch_id = args.get("dispatchId").and_then(Value::as_str).unwrap_or("");
            let target_path = args.get("path").and_then(Value::as_str).unwrap_or("");
            let summary = args
                .get("summary")
                .and_then(Value::as_str)
                .unwrap_or("External MCP supervised write proposal");
            if !grant
                .resource_scope
                .allowed_run_ids
                .iter()
                .any(|r| r == run_id)
                || task_id.is_empty()
                || dispatch_id.is_empty()
                || target_path.is_empty()
            {
                return Err((StatusCode::FORBIDDEN, "resource_scope_denied".into()));
            }
            // R4-11: Verify target project root & path containment (rejects `..` & outside-root writes!).
            let canon_root = resolve_authorized_project_root(
                grant,
                args.get("projectRoot").and_then(Value::as_str),
            )?;
            let _ = resolve_contained_path(&canon_root, Path::new(target_path), false)
                .map_err(|_| (StatusCode::FORBIDDEN, "path_escape_denied".into()))?;

            // R4-11: Verify task belongs to `run_id` AND dispatch belongs to `(task_id, run_id)` & is active!
            let owns_target: bool = service
                .with_store(|s| {
                    s.conn
                        .query_row(
                            "SELECT EXISTS(
                                SELECT 1 FROM dispatches d
                                JOIN tasks t ON t.id = d.task_id
                                WHERE d.id = ?1 AND d.task_id = ?2 AND t.run_id = ?3
                                  AND d.state IN ('starting', 'active') AND d.fenced_at IS NULL
                             )",
                            params![dispatch_id, task_id, run_id],
                            |r| r.get(0),
                        )
                        .map_err(|e| e.to_string())
                })
                .unwrap_or(false);
            if !owns_target {
                return Err((
                    StatusCode::FORBIDDEN,
                    "task_dispatch_ownership_denied".into(),
                ));
            }

            let mut bound_args = args.clone();
            if let Some(obj) = bound_args.as_object_mut() {
                obj.insert(
                    "projectRoot".into(),
                    json!(canon_root.to_string_lossy().as_ref()),
                );
                obj.insert("grantId".into(), json!(grant.grant_id));
            }
            let created = service
                .commit(|s| {
                    s.create_approval(
                        &OperationPlan {
                            run_id: run_id.into(),
                            task_id: task_id.into(),
                            dispatch_id: dispatch_id.into(),
                            target_id: target_path.into(),
                            command: "external_mcp.supervised_write".into(),
                            canonical_args: bound_args,
                            person_only: true,
                            owner_label: "main".into(),
                            preview: json!({
                                "summary": summary,
                                "requestedBy": format!("external-mcp:{}:{}", grant.grant_id, grant.subject),
                                "grantId": grant.grant_id,
                                "projectRoot": canon_root.to_string_lossy(),
                                "target": target_path
                            }),
                            expires_at_ms: Some(now + 300_000),
                        },
                        now,
                    )
                })
                .map_err(|e| (StatusCode::CONFLICT, e.message_key))?;
            Ok((
                StatusCode::ACCEPTED,
                json!({
                    "status": "awaiting_human_approval",
                    "approvalId": created.0,
                    "previewHash": created.1,
                    "personOnly": true
                }),
            ))
        }
        "supervised.apply_approved_write" => {
            if grant.mode != "supervised" {
                return Err((StatusCode::FORBIDDEN, "read_only_grant_denied".into()));
            }
            let approval_id = args.get("approvalId").and_then(Value::as_str).unwrap_or("");
            if approval_id.trim().is_empty() {
                return Err((StatusCode::BAD_REQUEST, "missing_approval_id".into()));
            }
            // Re-verify approval ownership, run scope, project root containment, and consume atomically!
            let (canon_root, rel_path, content) = service
                .commit(|s| {
                    let row: Option<(String, String, String, String, Option<i64>, Option<i64>)> = s
                        .conn
                        .query_row(
                            "SELECT run_id, command, state, canonical_args_json, consumed_at, expires_at
                             FROM approvals WHERE id = ?1",
                            [approval_id],
                            |r| {
                                Ok((
                                    r.get(0)?,
                                    r.get(1)?,
                                    r.get(2)?,
                                    r.get(3)?,
                                    r.get(4)?,
                                    r.get(5)?,
                                ))
                            },
                        )
                        .optional()
                        .map_err(|e| super::scheduler::store_err("lookup mcp approval", e))?;
                    let Some((run_id, cmd, st, args_raw, consumed_at, expires_at)) = row else {
                        return Err(OrchestrationError::new(
                            ErrorCode::NotFound,
                            false,
                            "orch.error.approvalNotFound",
                        ));
                    };
                    if cmd != "external_mcp.supervised_write"
                        || st != "allowed"
                        || consumed_at.is_some()
                        || expires_at.is_some_and(|e| e <= now)
                    {
                        return Err(OrchestrationError::new(
                            ErrorCode::Conflict,
                            false,
                            "orch.error.approvalNotAllowed",
                        ));
                    }
                    let saved: Value =
                        serde_json::from_str(&args_raw).unwrap_or_else(|_| json!({}));
                    if saved.get("grantId").and_then(Value::as_str) != Some(grant.grant_id.as_str())
                        || !grant
                            .resource_scope
                            .allowed_run_ids
                            .iter()
                            .any(|r| r == &run_id)
                    {
                        return Err(OrchestrationError::new(
                            ErrorCode::ScopeDenied,
                            false,
                            "orch.error.resourceScopeDenied",
                        ));
                    }
                    let proj = saved
                        .get("projectRoot")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let rel = saved.get("path").and_then(Value::as_str).unwrap_or("");
                    let body = saved
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let canon = resolve_authorized_project_root(grant, Some(proj)).map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::ScopeDenied,
                            false,
                            "orch.error.resourceScopeDenied",
                        )
                    })?;
                    let _ = resolve_contained_path(&canon, Path::new(rel), false)?;
                    s.consume_approval(approval_id, now)?;
                    Ok((canon, rel.to_string(), body))
                })
                .map_err(|e| {
                    let status = match e.code {
                        ErrorCode::ScopeDenied => StatusCode::FORBIDDEN,
                        ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
                        _ => StatusCode::CONFLICT,
                    };
                    (status, e.message_key)
                })?;

            let target = resolve_contained_path(&canon_root, Path::new(&rel_path), false)
                .map_err(|_| (StatusCode::FORBIDDEN, "path_escape_denied".into()))?;
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&target, content.as_bytes())
                .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "write_failed".into()))?;
            Ok((
                StatusCode::OK,
                json!({ "written": true, "path": rel_path, "bytes": content.len() }),
            ))
        }
        _ => Err((
            StatusCode::FORBIDDEN,
            "tool_not_allowed_for_external_mcp".into(),
        )),
    }
}

fn list_permitted_tools_for_grant(grant: &VerifiedExternalMcpGrant) -> Value {
    let mut tools = vec![
        json!({
            "name": "runs.read",
            "description": "Read authorized orchestration Run and its tasks.",
            "inputSchema": { "type": "object", "properties": { "runId": { "type": "string" } }, "required": ["runId"] }
        }),
        json!({
            "name": "workspace.read",
            "description": "Read a contained file inside an authorized project root.",
            "inputSchema": { "type": "object", "properties": { "projectRoot": { "type": "string" }, "path": { "type": "string" } }, "required": ["path"] }
        }),
    ];
    if grant.mode == "supervised" {
        tools.push(json!({
            "name": "supervised.propose_write",
            "description": "Submit a scoped write proposal requiring desktop human person_only approval.",
            "inputSchema": { "type": "object", "properties": { "runId": { "type": "string" }, "taskId": { "type": "string" }, "dispatchId": { "type": "string" }, "projectRoot": { "type": "string" }, "path": { "type": "string" }, "content": { "type": "string" } }, "required": ["runId", "taskId", "dispatchId", "path"] }
        }));
        tools.push(json!({
            "name": "supervised.apply_approved_write",
            "description": "Re-authenticate grant and apply an explicitly human-approved write ticket once.",
            "inputSchema": { "type": "object", "properties": { "approvalId": { "type": "string" } }, "required": ["approvalId"] }
        }));
    }
    json!({ "tools": tools })
}

async fn handle_mcp_jsonrpc(
    State(service): State<Arc<OrchestrationService>>,
    headers: HeaderMap,
    Json(req): Json<McpJsonRpcRequest>,
) -> (StatusCode, Json<Value>) {
    let now = now_ms();
    let rpc_id = req.id.clone().unwrap_or(Value::Null);
    let grant = match authenticate_request(&service, &headers, now) {
        Ok(g) => g,
        Err((status, msg)) => {
            return (
                status,
                Json(json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "error": { "code": -32001, "message": msg }
                })),
            );
        }
    };
    match req.method.as_str() {
        "initialize" => (
            StatusCode::OK,
            Json(json!({
                "jsonrpc": "2.0",
                "id": rpc_id,
                "result": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "taomni-external-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            })),
        ),
        "notifications/initialized" => (
            StatusCode::ACCEPTED,
            Json(json!({ "jsonrpc": "2.0", "result": {} })),
        ),
        "tools/list" => (
            StatusCode::OK,
            Json(json!({
                "jsonrpc": "2.0",
                "id": rpc_id,
                "result": list_permitted_tools_for_grant(&grant)
            })),
        ),
        "tools/call" => {
            let name = req.params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match execute_external_mcp_tool(&service, &grant, name, &args, now) {
                Ok((_, val)) => (
                    StatusCode::OK,
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "result": {
                            "content": [{ "type": "text", "text": val.to_string() }],
                            "structuredContent": val,
                            "isError": false
                        }
                    })),
                ),
                Err((status, msg)) => (
                    status,
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "error": { "code": -32003, "message": msg }
                    })),
                ),
            }
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "jsonrpc": "2.0",
                "id": rpc_id,
                "error": { "code": -32601, "message": "method_not_found" }
            })),
        ),
    }
}

async fn handle_legacy_mcp_call(
    State(service): State<Arc<OrchestrationService>>,
    headers: HeaderMap,
    Json(body): Json<LegacyMcpCallBody>,
) -> (StatusCode, Json<Value>) {
    let now = now_ms();
    let grant = match authenticate_request(&service, &headers, now) {
        Ok(g) => g,
        Err((status, msg)) => return (status, Json(json!({ "ok": false, "error": msg }))),
    };
    match execute_external_mcp_tool(&service, &grant, &body.tool, &body.args, now) {
        Ok((StatusCode::ACCEPTED, val)) => {
            let mut obj = val.as_object().cloned().unwrap_or_default();
            obj.insert("ok".into(), json!(true));
            (StatusCode::ACCEPTED, Json(Value::Object(obj)))
        }
        Ok((status, val)) => (status, Json(json!({ "ok": true, "result": val }))),
        Err((status, msg)) => (status, Json(json!({ "ok": false, "error": msg }))),
    }
}
