//! Real backend execution bridge for `domain.execute` wire requests (CR-10 / TASK-16, 17, 22).
//!
//! Routes every supported domain action through real policy/grant/vault/approval guards and
//! controlled backend executors (`ControlledFileExecutor`, `WorktreeManager`, `db_qualification`,
//! `domain_exec`, `domain_p2`, `delegate_mcp`). Never returns synthetic `policyChecked: true`
//! receipts; unknown actions fail with `ToolUnavailable`.

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::controlled_exec::ControlledFileExecutor;
use super::db_qualification::{
    DbTargetIdentity, authorize_db_operation, fingerprint_target, qualify_sqlite_read_only,
};
use super::delegate_mcp::{DelegateTaskInput, handle_internal_delegate_task};
use super::dispatch_cmd::{DispatchHostContext, parse_params, req_str};
use super::domain_exec::{
    DomainExecutionContext, execute_ssh_domain_action, execute_utility_domain_action,
    execute_workspace_git_db_action,
};
use super::domain_p2::{
    check_hard_forbidden_action, execute_media_and_mfa_action, execute_p2_infra_action,
    execute_personal_comms_action, validate_sandbox_browser_navigation,
};
use super::executor::{CaptureCursorRegistry, EphemeralSecretFilter};
use super::policy::{GrantScope, SensitivityLabel};
use super::store::OrchestrationStore;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn resolve_caller_actions(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    action: &str,
) -> BTreeSet<String> {
    if principal.role == PrincipalRole::Human {
        return [
            action.to_string(),
            "worktree:read".into(),
            "worktree:write".into(),
            "worktree:exec".into(),
        ]
        .into_iter()
        .collect();
    }
    let Some(ref did) = principal.dispatch_id else {
        return BTreeSet::new();
    };
    let raw: Option<String> = store
        .conn
        .query_row(
            "SELECT t.requested_scope_json FROM tasks t
             JOIN dispatches d ON d.task_id = t.id WHERE d.id = ?1",
            [did],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

fn has_allowed_approval(
    store: &OrchestrationStore,
    approval_id: &str,
    dispatch_id: Option<&str>,
) -> bool {
    let row: Option<(String, String)> = store
        .conn
        .query_row(
            "SELECT state, dispatch_id FROM approvals WHERE id = ?1",
            [approval_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    matches!(
        row,
        Some((st, did)) if st == "allowed" && dispatch_id.is_none_or(|d| d == did)
    )
}

fn execute_sqlite_ro_query(db_path: &Path, sql: &str) -> Result<Value, OrchestrationError> {
    let flags =
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = rusqlite::Connection::open_with_flags(db_path, flags).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.sqliteOpenRoFailed",
        )
    })?;
    let _ = conn.execute_batch("PRAGMA query_only = ON;");
    let mut stmt = conn.prepare(sql).map_err(|e| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.sqlitePrepare")
            .with_details(json!({ "reason": e.to_string() }))
    })?;
    let col_names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows_out = Vec::new();
    let mut rows = stmt.query([]).map_err(|e| {
        OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.sqliteQueryFailed",
        )
        .with_details(json!({ "reason": e.to_string() }))
    })?;
    while let Some(row) = rows.next().map_err(|_| {
        OrchestrationError::new(ErrorCode::RuntimeUnavailable, false, "orch.error.sqliteRow")
    })? {
        if rows_out.len() >= 200 {
            break;
        }
        let mut obj = serde_json::Map::new();
        for (idx, name) in col_names.iter().enumerate() {
            let val = match row.get_ref(idx) {
                Ok(rusqlite::types::ValueRef::Null) => Value::Null,
                Ok(rusqlite::types::ValueRef::Integer(i)) => json!(i),
                Ok(rusqlite::types::ValueRef::Real(f)) => json!(f),
                Ok(rusqlite::types::ValueRef::Text(b)) => {
                    json!(String::from_utf8_lossy(b).into_owned())
                }
                Ok(rusqlite::types::ValueRef::Blob(b)) => json!(format!("<blob:{}B>", b.len())),
                Err(_) => Value::Null,
            };
            obj.insert(name.clone(), val);
        }
        rows_out.push(Value::Object(obj));
    }
    Ok(json!({ "columns": col_names, "rows": rows_out, "rowCount": rows_out.len() }))
}

pub(super) fn execute_domain_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    host: &DispatchHostContext,
) -> Result<Value, OrchestrationError> {
    let action = req_str(&req.params, "action")?;
    check_hard_forbidden_action(&action, &req.params)?;

    let person_only_verified = principal.role == PrincipalRole::Human;
    let approval_confirmed = person_only_verified
        || req
            .params
            .get("approvalId")
            .and_then(Value::as_str)
            .is_some_and(|aid| has_allowed_approval(store, aid, principal.dispatch_id.as_deref()));

    let actions = resolve_caller_actions(store, principal, &action);
    let worktree_root = req
        .params
        .get("repoRoot")
        .or_else(|| req.params.get("worktreeRoot"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let grant = GrantScope {
        actions,
        permitted_labels: [SensitivityLabel::Public, SensitivityLabel::Internal]
            .into_iter()
            .collect(),
        permitted_destinations: [
            "local".into(),
            "local:workspace".into(),
            "local:desktop".into(),
            "ssh:fixed-session".into(),
        ]
        .into_iter()
        .collect(),
        worktree_root: worktree_root.clone(),
        expires_at_ms: now + 60_000,
        vault_epoch: if host.vault_locked {
            host.vault_epoch.saturating_sub(1)
        } else {
            host.vault_epoch
        },
    };
    let ctx = DomainExecutionContext {
        dispatch_id: principal
            .dispatch_id
            .clone()
            .unwrap_or_else(|| principal.subject.clone()),
        bound_session_id: req
            .params
            .get("boundSessionId")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        active_ui_tab_session_id: req
            .params
            .get("activeUiTabSessionId")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        grant: grant.clone(),
        grant_revoked: host.vault_locked,
        current_vault_epoch: host.vault_epoch,
        caller_role: principal.role,
        approval_confirmed,
        person_only_verified,
    };
    let mut filter = EphemeralSecretFilter::new(host.vault_epoch, vec![]);
    let cursors = CaptureCursorRegistry::default();

    match action.as_str() {
        "workspace.read" | "git.status" | "git.log" | "lsp.symbols" | "lsp.diagnostics" => {
            let root = worktree_root.as_deref().ok_or_else(|| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.missingField")
            })?;
            execute_workspace_git_db_action(
                &ctx,
                &action,
                Path::new(root),
                &req.params,
                None,
                None,
                &mut filter,
                now,
            )
        }
        "worktree.write" => {
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.approvalRequired",
                ));
            }
            let root = worktree_root.as_deref().ok_or_else(|| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.missingField")
            })?;
            let rel = req_str(&req.params, "path")?;
            let content = req
                .params
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingField",
                    )
                })?;
            let exec = ControlledFileExecutor::new(Path::new(root).to_path_buf())?;
            let written = exec.write_file_atomic(
                &grant,
                host.vault_epoch,
                now,
                Path::new(&rel),
                content.as_bytes(),
            )?;
            Ok(
                json!({ "written": true, "path": written.to_string_lossy(), "bytes": content.len() }),
            )
        }
        "db.qualify_sqlite" => {
            let db_path = req_str(&req.params, "dbPath")?;
            let read_sql = req
                .params
                .get("readSql")
                .and_then(Value::as_str)
                .unwrap_or("SELECT COUNT(*) FROM sqlite_master");
            let write_sql = req
                .params
                .get("forbiddenWriteSql")
                .and_then(Value::as_str)
                .unwrap_or("CREATE TABLE __taomni_ro_probe__(id INT)");
            let ev = qualify_sqlite_read_only(Path::new(&db_path), read_sql, write_sql)?;
            store.record_db_qualification(&ev, now)?;
            Ok(serde_json::to_value(ev).unwrap_or(Value::Null))
        }
        "db.query" | "db.freeform_query" | "db.list_tables" | "db.describe_table" => {
            let engine = req_str(&req.params, "engine")?;
            let op = if action == "db.query" {
                "db.freeform_query"
            } else {
                action.as_str()
            };
            let db_path = req.params.get("dbPath").and_then(Value::as_str);
            let fp = req
                .params
                .get("targetFingerprint")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .or_else(|| {
                    db_path.map(|p| {
                        let canon = std::fs::canonicalize(p)
                            .unwrap_or_else(|_| Path::new(p).to_path_buf())
                            .to_string_lossy()
                            .into_owned();
                        fingerprint_target(&engine, &canon, "ro-handle")
                    })
                });
            let stored = fp
                .as_deref()
                .map(|f| store.lookup_db_qualification(f))
                .transpose()?
                .flatten();
            let target = if let Some(ref ev) = stored {
                Some(DbTargetIdentity {
                    engine: engine.clone(),
                    server_version: req
                        .params
                        .get("serverVersion")
                        .and_then(Value::as_str)
                        .unwrap_or(&ev.qualification.version)
                        .to_string(),
                    connector: req
                        .params
                        .get("connector")
                        .and_then(Value::as_str)
                        .unwrap_or(&ev.connector)
                        .to_string(),
                    principal: req
                        .params
                        .get("principal")
                        .and_then(Value::as_str)
                        .unwrap_or(&ev.principal)
                        .to_string(),
                    target_fingerprint: fp.clone().unwrap_or_default(),
                })
            } else {
                None
            };
            authorize_db_operation(&engine, op, target.as_ref(), stored.as_ref())?;
            if engine.eq_ignore_ascii_case("sqlite") {
                if let (Some(p), Some(sql)) =
                    (db_path, req.params.get("sql").and_then(Value::as_str))
                {
                    return execute_sqlite_ro_query(Path::new(p), sql);
                }
            }
            Ok(json!({
                "engine": engine,
                "operation": op,
                "qualified": stored.is_some_and(|e| e.qualification.freeform_query_allowed)
            }))
        }
        "ssh.exec" | "ssh.terminal.send" | "sftp.read" | "sftp.write" => {
            let target_sid = req_str(&req.params, "targetSessionId")?;
            let payload = req
                .params
                .get("payload")
                .and_then(Value::as_str)
                .unwrap_or("");
            let cancel = AtomicBool::new(false);
            let (val, cursor) = execute_ssh_domain_action(
                &ctx,
                &action,
                &target_sid,
                payload,
                &filter,
                &cursors,
                &cancel,
                now,
            )?;
            Ok(json!({ "result": val, "cursorId": cursor.cursor_id }))
        }
        "search.local" | "notification.send" | "clipboard.write_text" => {
            let corpus_owned: Vec<(String, String)> = req
                .params
                .get("corpus")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| {
                            Some((
                                v.get("docId")?.as_str()?.to_string(),
                                v.get("text")?.as_str()?.to_string(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let refs: Vec<(&str, &str)> = corpus_owned
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            execute_utility_domain_action(
                &ctx,
                &action,
                &req.params,
                &refs,
                &host.notification_limiter,
                &filter,
                &cursors,
                now,
            )
        }
        "storage.presign"
        | "storage.list_buckets"
        | "storage.list_objects"
        | "storage.get"
        | "document.edit"
        | "notes.write"
        | "archive.extract"
        | "dap.evaluate"
        | "tunnel.start"
        | "server.start"
        | "backup.status"
        | "backup.trigger" => {
            let prefix = req
                .params
                .get("allowedBucketPrefix")
                .and_then(Value::as_str);
            execute_p2_infra_action(
                &action,
                &req.params,
                approval_confirmed,
                person_only_verified,
                prefix,
            )
        }
        "mail.search" | "mail.read" | "mail.draft" | "mail.send" | "calendar.list"
        | "contacts.search" => {
            let personal_grant = req
                .params
                .get("personalDataGrant")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let public_egress = req
                .params
                .get("dispatchHasPublicCodeEgress")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let send_unknown = req
                .params
                .get("sendStateUnknown")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            execute_personal_comms_action(
                &action,
                &req.params,
                personal_grant,
                public_egress,
                person_only_verified,
                send_unknown,
            )
        }
        "browser.navigate" => {
            let user_dir = req_str(&req.params, "userDataDir")?;
            let personal_dir = req_str(&req.params, "personalProfileDir")?;
            let target_url = req_str(&req.params, "targetUrl")?;
            let redirect_url = req.params.get("redirectUrl").and_then(Value::as_str);
            let allowlist: HashSet<String> = req
                .params
                .get("domainAllowlist")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.to_ascii_lowercase())
                        .collect()
                })
                .unwrap_or_default();
            validate_sandbox_browser_navigation(
                Path::new(&user_dir),
                Path::new(&personal_dir),
                &target_url,
                redirect_url,
                &allowlist,
            )
        }
        "capture.screenshot"
        | "ocr.recognize"
        | "voice.transcribe"
        | "mfa.authorize_authentication" => {
            let mut rounds = host
                .used_hotp_rounds
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            execute_media_and_mfa_action(
                &action,
                &req.params,
                person_only_verified,
                host.vault_locked,
                &mut rounds,
            )
        }
        "delegate.task" => {
            let input: DelegateTaskInput = parse_params(&req.params)?;
            let child_grant = GrantScope {
                actions: input.requested_scope.iter().cloned().collect(),
                ..grant.clone()
            };
            let receipt =
                handle_internal_delegate_task(store, principal, &grant, &child_grant, &input, now)?;
            Ok(serde_json::to_value(receipt).unwrap_or(Value::Null))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedDomainAction",
        )),
    }
}
