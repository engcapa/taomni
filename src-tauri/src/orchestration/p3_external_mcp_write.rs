//! Recoverable approval-bound supervised file writes for External MCP (R5-01 / TASK-24c).
//!
//! Lifecycle:
//! 1. `propose_supervised_write`: validates grant mode/run/task/dispatch/root/containment and
//!    atomically persists BOTH the `person_only` approval ticket (with command and argument digest)
//!    AND the `external_mcp_write_ops` operation record (`state = 'proposed'`).
//! 2. `apply_approved_write`:
//!    - Re-authenticates Vault lock, grant scope, approval binding, human decision, and active dispatch.
//!    - Atomically claims `external_mcp_write_ops` (`proposed | failed -> in_flight`) + records `effects`
//!      WITHOUT prematurely setting `approvals.consumed_at` so disk failures remain cleanly recoverable!
//!    - Writes atomically via temp file + `sync_all()` + `persist()` inside the verified parent dir.
//!    - On success: atomically consumes the approval (`consumed_at`), marks `applied` & `confirmed`.
//!    - On disk failure: transitions op to `failed` (leaving `consumed_at IS NULL` for recovery) and
//!      records the failure in `effects` + event log.

use super::approval::OperationPlan;
use super::contract::{ErrorCode, OrchestrationError};
use super::controlled_exec::resolve_contained_path;
use super::effects::{EffectIntent, EffectState};
use super::p3_external_mcp::VerifiedExternalMcpGrant;
use super::p3_external_mcp_rpc::resolve_authorized_project_root;
use super::scheduler::{store_err, store_msg_err};
use super::service::OrchestrationService;
use axum::http::StatusCode;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MCP_WRITE_COMMAND: &str = "external_mcp.supervised_write";

fn live_grant(
    s: &super::store::OrchestrationStore,
    grant: &VerifiedExternalMcpGrant,
    now: i64,
) -> Result<bool, OrchestrationError> {
    let active:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM p3_external_mcp_grants WHERE grant_id=?1 AND revoked_at_ms IS NULL
          AND created_generation=?2 AND expires_at_ms>?3 AND mode='supervised')",
        params![grant.grant_id,s.generation(),now],|r|r.get(0)).map_err(|e|store_err("recheck MCP grant",e))?;
    Ok(active && s.load_p3_switches().external_mcp_enabled)
}

pub(super) fn propose_supervised_write(
    service: &OrchestrationService,
    grant: &VerifiedExternalMcpGrant,
    args: &Value,
    now: i64,
) -> Result<(StatusCode, Value), (StatusCode, String)> {
    if grant.mode != "supervised" {
        return Err((StatusCode::FORBIDDEN, "read_only_grant_denied".into()));
    }
    let run_id = args.get("runId").and_then(Value::as_str).unwrap_or("");
    let task_id = args.get("taskId").and_then(Value::as_str).unwrap_or("");
    let dispatch_id = args.get("dispatchId").and_then(Value::as_str).unwrap_or("");
    let target_path = args.get("path").and_then(Value::as_str).unwrap_or("");
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "missing_write_content".into()))?;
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
    let canon_root =
        resolve_authorized_project_root(grant, args.get("projectRoot").and_then(Value::as_str))?;
    let _ = resolve_contained_path(&canon_root, Path::new(target_path), false)
        .map_err(|_| (StatusCode::FORBIDDEN, "path_escape_denied".into()))?;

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

    let content_sha256 = hex::encode(Sha256::digest(content.as_bytes()));
    let canon_root_str = canon_root
        .to_str()
        .ok_or_else(|| (StatusCode::FORBIDDEN, "unrepresentable_root".to_string()))?;
    let canonical_args = json!({
        "grantId": grant.grant_id,
        "runId": run_id,
        "taskId": task_id,
        "dispatchId": dispatch_id,
        "projectRoot": canon_root_str,
        "path": target_path,
        "contentSha256": content_sha256
    });
    let operation_id = format!("mcpw-{}", Uuid::new_v4().simple());

    let created = service
        .commit(|s| {
            if !live_grant(s, grant, now)? {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.resourceScopeDenied",
                ));
            }
            let (approval_id, preview_hash, seq) = s.create_approval(
                &OperationPlan {
                    run_id: run_id.into(),
                    task_id: task_id.into(),
                    dispatch_id: dispatch_id.into(),
                    target_id: target_path.into(),
                    command: MCP_WRITE_COMMAND.into(),
                    canonical_args: canonical_args.clone(),
                    person_only: true,
                    owner_label: "main".into(),
                    preview: json!({
                        "summary": summary,
                        "requestedBy": format!("external-mcp:{}:{}", grant.grant_id, grant.subject),
                        "grantId": grant.grant_id,
                        "operationId": operation_id,
                        "projectRoot": canon_root_str,
                        "target": target_path,
                        "contentSha256": content_sha256,
                        "bytes": content.len()
                    }),
                    expires_at_ms: Some(now + 300_000),
                },
                now,
            )?;
            s.conn
                .execute(
                    "INSERT INTO external_mcp_write_ops
                     (approval_id, operation_id, grant_id, run_id, task_id, dispatch_id,
                      project_root, rel_path, content_sha256, content_text, state, updated_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'proposed', ?11)",
                    params![
                        approval_id,
                        operation_id,
                        grant.grant_id,
                        run_id,
                        task_id,
                        dispatch_id,
                        canon_root_str,
                        target_path,
                        content_sha256,
                        content,
                        now
                    ],
                )
                .map_err(|e| store_err("insert external mcp write op", e))?;
            Ok((approval_id, preview_hash, seq))
        })
        .map_err(|e| (StatusCode::CONFLICT, e.message_key))?;

    Ok((
        StatusCode::ACCEPTED,
        json!({
            "status": "awaiting_human_approval",
            "approvalId": created.0,
            "operationId": operation_id,
            "previewHash": created.1,
            "personOnly": true
        }),
    ))
}

struct ClaimedWriteOp {
    operation_id: String,
    run_id: String,
    dispatch_id: String,
    canon_root: PathBuf,
    rel_path: String,
    content_sha256: String,
    content_text: String,
    canonical_args: Value,
}

pub(super) fn apply_approved_write(
    service: &OrchestrationService,
    grant: &VerifiedExternalMcpGrant,
    args: &Value,
    now: i64,
) -> Result<(StatusCode, Value), (StatusCode, String)> {
    if grant.mode != "supervised" {
        return Err((StatusCode::FORBIDDEN, "read_only_grant_denied".into()));
    }
    if service.is_vault_locked() {
        return Err((StatusCode::LOCKED, "vault_locked".into()));
    }
    let approval_id = args.get("approvalId").and_then(Value::as_str).unwrap_or("");
    if approval_id.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "missing_approval_id".into()));
    }

    // Phase 1: Re-verify grant scope, approval binding, human decision, and atomically claim
    // execution (`proposed | failed -> in_flight`) WITHOUT consuming `approvals.consumed_at` yet.
    let claimed = service
        .commit(|s| claim_mcp_write_op(s, grant, approval_id, now))
        .map_err(map_orch_err)?;

    // Phase 2: Re-check Vault lock and perform atomic temp-file write + fsync + persist outside DB lock.
    if service.is_vault_locked() {
        record_write_failure(service, approval_id, &claimed, "vault_locked", now);
        return Err((StatusCode::LOCKED, "vault_locked".into()));
    }
    let write_res = atomic_write_contained(
        &claimed.canon_root,
        Path::new(&claimed.rel_path),
        claimed.content_text.as_bytes(),
    );

    // Phase 3: Commit consumption on success, OR mark recoverable `failed` on disk error.
    match write_res {
        Ok(bytes_written) => {
            let settled = service
                .commit(|s| {
                    s.consume_approval_bound(
                        approval_id,
                        MCP_WRITE_COMMAND,
                        &claimed.rel_path,
                        &claimed.canonical_args,
                        Some(&claimed.dispatch_id),
                        true,
                        now,
                    )?;
                    let applied=s.conn
                        .execute(
                            "UPDATE external_mcp_write_ops
                             SET state = 'applied', bytes_written = ?2, error_message = NULL, updated_at_ms = ?3
                             WHERE approval_id = ?1 AND state = 'in_flight'",
                            params![approval_id, bytes_written as i64, now],
                        )
                        .map_err(|e| store_err("mark mcp write applied", e))?;
                    if applied!=1 {return Err(OrchestrationError::new(ErrorCode::EffectUnknown,false,"orch.error.effectUnknown"));}
                    s.settle_effect(
                        &claimed.operation_id,
                        EffectState::Confirmed,
                        Some(&claimed.rel_path),
                        Some(&claimed.content_sha256),
                        Some(&grant.subject),
                        now,
                    )?;
                    s.append_event(
                        Some(&claimed.run_id),
                        &claimed.operation_id,
                        2,
                        "p3.mcp.write_applied",
                        &json!({
                            "approvalId": approval_id,
                            "operationId": claimed.operation_id,
                            "grantId": grant.grant_id,
                            "path": claimed.rel_path,
                            "bytes": bytes_written,
                            "sha256": claimed.content_sha256
                        }),
                        now,
                    )
                    .map_err(|e| store_msg_err(&e))?;
                    Ok(())
                });
            if settled.is_err() {
                // The rename has happened. Never repeat the write on a DB failure.
                let _ = service.commit(|s| s.mark_mcp_unknown(&claimed.operation_id, now));
                return Err((StatusCode::CONFLICT, "orch.error.effectUnknown".into()));
            }
            Ok((
                StatusCode::OK,
                json!({
                    "written": true,
                    "operationId": claimed.operation_id,
                    "path": claimed.rel_path,
                    "bytes": bytes_written,
                    "sha256": claimed.content_sha256
                }),
            ))
        }
        Err(reason) => {
            record_write_failure(service, approval_id, &claimed, &reason, now);
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("write_failed:{reason}"),
            ))
        }
    }
}

fn claim_mcp_write_op(
    s: &mut super::store::OrchestrationStore,
    grant: &VerifiedExternalMcpGrant,
    approval_id: &str,
    now: i64,
) -> Result<ClaimedWriteOp, OrchestrationError> {
    let appr_row: Option<(
        String,
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        i64,
        Option<String>,
        Option<i64>,
        Option<i64>,
    )> = s
        .conn
        .query_row(
            "SELECT run_id, task_id, dispatch_id, target_id, command, state,
                    action_binding_json, person_only, principal_ref, consumed_at, expires_at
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
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                ))
            },
        )
        .optional()
        .map_err(|e| store_err("lookup mcp approval", e))?;
    let Some((
        run_id,
        task_id,
        dispatch_id,
        target_id,
        cmd,
        appr_state,
        args_raw,
        person_only,
        principal_ref,
        consumed_at,
        expires_at,
    )) = appr_row
    else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.approvalNotFound",
        ));
    };

    let op_row: Option<(String, String, String, String, String, String, String, i64)> = s
        .conn
        .query_row(
            "SELECT operation_id, grant_id, project_root, rel_path,
                    content_sha256, content_text, state, attempts
             FROM external_mcp_write_ops WHERE approval_id = ?1",
            [approval_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()
        .map_err(|e| store_err("lookup mcp write op", e))?;
    let Some((
        operation_id,
        op_grant_id,
        project_root,
        rel_path,
        content_sha256,
        content_text,
        op_state,
        attempts,
    )) = op_row
    else {
        return Err(OrchestrationError::new(
            ErrorCode::NotFound,
            false,
            "orch.error.mcpWriteOpNotFound",
        ));
    };

    if cmd != MCP_WRITE_COMMAND || target_id != rel_path {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.approvalBindingMismatch",
        ));
    }
    let saved_args = json!({"grantId":op_grant_id,"runId":run_id,"taskId":task_id,
        "dispatchId":dispatch_id,"projectRoot":project_root,"path":rel_path,"contentSha256":content_sha256});
    let binding: Value = args_raw
        .as_deref()
        .and_then(|a| serde_json::from_str(a).ok())
        .unwrap_or_default();
    if !live_grant(s, grant, now)?
        || op_grant_id != grant.grant_id
        || binding["command"] != MCP_WRITE_COMMAND
        || binding["targetId"] != target_id
        || binding["argsHash"] != hex::encode(Sha256::digest(saved_args.to_string().as_bytes()))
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
    let canon_root = resolve_authorized_project_root(grant, Some(&project_root)).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.resourceScopeDenied",
        )
    })?;
    let _ = resolve_contained_path(&canon_root, Path::new(&rel_path), false)?;

    if consumed_at.is_some() || op_state == "applied" {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.approvalAlreadyConsumed",
        ));
    }
    if op_state == "in_flight" {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            true,
            "orch.error.writeInFlight",
        ));
    }
    if op_state == "unknown" {
        return Err(OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.effectUnknown",
        ));
    }
    if appr_state != "allowed" || expires_at.is_some_and(|e| e <= now) {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.approvalNotAllowed",
        ));
    }
    let human_decided = person_only != 0
        && principal_ref
            .as_deref()
            .is_some_and(super::approval::is_human_approval_principal_ref);
    if !human_decided {
        return Err(OrchestrationError::new(
            ErrorCode::HumanRequired,
            false,
            "orch.error.humanRequired",
        ));
    }
    let actual_sha = hex::encode(Sha256::digest(content_text.as_bytes()));
    if actual_sha != content_sha256
        || saved_args.get("contentSha256").and_then(Value::as_str) != Some(content_sha256.as_str())
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.approvalBindingMismatch",
        ));
    }
    // Verify active unfenced dispatch matches approval binding BEFORE claiming write.
    let valid_attempt: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM approvals a JOIN dispatches d ON d.id = a.dispatch_id
             JOIN tasks t ON t.id = a.task_id AND t.active_dispatch_id = d.id AND t.id = d.task_id
             JOIN runs r ON r.id = t.run_id AND r.id = a.run_id WHERE a.id = ?1
             AND d.state = 'active' AND d.fenced_at IS NULL AND r.state = 'active'
             AND a.request_binding = CAST(d.epoch AS TEXT))",
            [approval_id],
            |r| r.get(0),
        )
        .map_err(|e| store_err("verify mcp approval attempt", e))?;
    if !valid_attempt {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.staleDispatch",
        ));
    }

    let claimed = s
        .conn
        .execute(
            "UPDATE external_mcp_write_ops
             SET state = 'in_flight', attempts = attempts + 1, error_message = NULL, updated_at_ms = ?2
             WHERE approval_id = ?1 AND state IN ('proposed', 'failed')",
            params![approval_id, now],
        )
        .map_err(|e| store_err("claim mcp write op", e))?;
    if claimed != 1 {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.writeAlreadyClaimed",
        ));
    }

    if attempts == 0 {
        s.prepare_effect(
            &format!("external-mcp:{}", grant.grant_id),
            "supervised",
            &EffectIntent {
                operation_id: operation_id.clone(),
                run_id: run_id.clone(),
                task_id: task_id.clone(),
                dispatch_id: dispatch_id.clone(),
                request_id: approval_id.to_string(),
                kind: MCP_WRITE_COMMAND.into(),
                target_ref: rel_path.clone(),
            },
            now,
        )?;
        s.mark_effect_dispatched(&operation_id, now)?;
    } else {
        s.conn
            .execute(
                "UPDATE effects SET state = 'dispatched', updated_at = ?2
                 WHERE operation_id = ?1 AND state = 'failed'",
                params![operation_id, now],
            )
            .map_err(|e| store_err("re-dispatch failed mcp write effect", e))?;
    }

    Ok(ClaimedWriteOp {
        operation_id,
        run_id,
        dispatch_id,
        canon_root,
        rel_path,
        content_sha256,
        content_text,
        canonical_args: saved_args,
    })
}

fn atomic_write_contained(
    canon_root: &Path,
    rel_path: &Path,
    bytes: &[u8],
) -> Result<usize, String> {
    let target = resolve_contained_path(canon_root, rel_path, false).map_err(|e| e.message_key)?;
    if target.is_dir() {
        return Err("target_is_directory".into());
    }
    let parent = target
        .parent()
        .ok_or_else(|| "missing_parent_dir".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let canon_parent = std::fs::canonicalize(parent).map_err(|e| e.to_string())?;
    if !canon_parent.starts_with(canon_root) {
        return Err("symlink_escape_denied".into());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(&canon_parent).map_err(|e| e.to_string())?;
    tmp.write_all(bytes).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    tmp.persist(&target).map_err(|e| e.error.to_string())?;
    Ok(bytes.len())
}

fn record_write_failure(
    service: &OrchestrationService,
    approval_id: &str,
    claimed: &ClaimedWriteOp,
    reason: &str,
    now: i64,
) {
    let _ = service.commit(|s| {
        s.conn
            .execute(
                "UPDATE external_mcp_write_ops
                 SET state = 'failed', error_message = ?2, updated_at_ms = ?3
                 WHERE approval_id = ?1 AND state = 'in_flight'",
                params![approval_id, reason, now],
            )
            .map_err(|e| store_err("mark mcp write failed", e))?;
        s.settle_effect(
            &claimed.operation_id,
            EffectState::Failed,
            Some(&claimed.rel_path),
            Some(reason),
            None,
            now,
        )?;
        let _ = s.append_event(
            Some(&claimed.run_id),
            &claimed.operation_id,
            2,
            "p3.mcp.write_failed",
            &json!({
                "approvalId": approval_id,
                "operationId": claimed.operation_id,
                "path": claimed.rel_path,
                "reason": reason,
                "recoverable": true
            }),
            now,
        );
        Ok(())
    });
}

fn map_orch_err(e: OrchestrationError) -> (StatusCode, String) {
    let status = match e.code {
        ErrorCode::ScopeDenied | ErrorCode::HumanRequired => StatusCode::FORBIDDEN,
        ErrorCode::Unauthorized => StatusCode::UNAUTHORIZED,
        ErrorCode::VaultLocked => StatusCode::LOCKED,
        ErrorCode::NotFound => StatusCode::NOT_FOUND,
        _ => StatusCode::CONFLICT,
    };
    (status, e.message_key)
}
