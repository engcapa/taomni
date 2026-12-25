//! Real backend execution bridge for `domain.execute` wire requests (R3-06, R3-09, R3-10 / CR-10).
//!
//! - Resolves caller grants, bound worktree root, and epoch strictly from Core SQLite state (never
//!   trusting caller-supplied roots/grants or auto-approving mutating calls).
//! - Consumes single-use approvals bound to `(action, target, canonical_args, dispatch_id)`.
//! - Wires `plugin_bridge::authorize_from_live_registry` into production `plugin.invoke`.
//! - Derives SQLite `DbTargetIdentity` directly from the opened read-only handle and runs hardcoded
//!   parameterized backend SQL for fixed metadata operations (`db.list_tables`, `db.describe_table`).
//! - Executes real backend services (file, git, sqlite, draft+undo, zip extract, online backup,
//!   search, rate-limited notifications, loopback listener) and returns honest `ToolUnavailable`
//!   for unconfigured/unconnected external services instead of fake status JSON.

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::controlled_exec::ControlledFileExecutor;
use super::db_qualification::{authorize_db_operation, qualify_sqlite_read_only};
use super::delegate_mcp::{DelegateTaskInput, handle_internal_delegate_task};
use super::dispatch_cmd::{DispatchHostContext, parse_params, req_str};
use super::domain_auth::{
    open_sqlite_ro_with_identity, require_approval_for_action, resolve_caller_grant_and_root,
    run_sqlite_ro_stmt,
};
use super::domain_exec::{
    DomainExecutionContext, execute_ssh_domain_action, execute_utility_domain_action,
    execute_workspace_git_db_action,
};
use super::domain_p2::{
    check_hard_forbidden_action, execute_media_and_mfa_action, execute_p2_infra_action,
    execute_personal_comms_action, validate_sandbox_browser_navigation,
};
use super::executor::{CaptureCursorRegistry, EphemeralSecretFilter};
use super::plugin_bridge::authorize_from_live_registry;
use super::policy::GrantScope;
use super::store::OrchestrationStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub(super) fn execute_domain_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    host: &DispatchHostContext,
) -> Result<Value, OrchestrationError> {
    let action = req_str(&req.params, "action")?;
    check_hard_forbidden_action(&action, &req.params)?;

    if host.vault_locked
        && !matches!(
            action.as_str(),
            "workspace.read" | "git.status" | "git.log" | "search.local"
        )
    {
        return Err(OrchestrationError::new(
            ErrorCode::VaultLocked,
            false,
            "orch.error.vaultLocked",
        ));
    }

    let requested_root = req
        .params
        .get("repoRoot")
        .or_else(|| req.params.get("worktreeRoot"))
        .and_then(Value::as_str);
    let (grant, effective_root) = resolve_caller_grant_and_root(
        store,
        principal,
        &action,
        requested_root,
        host.vault_epoch,
        host.vault_locked,
        now,
    )?;

    let approval_id = req.params.get("approvalId").and_then(Value::as_str);
    let person_only_verified = principal.role == PrincipalRole::Human
        && principal.channel.starts_with("desktop:")
        && !host.vault_locked;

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
        approval_confirmed: false,
        person_only_verified,
    };
    let mut filter = EphemeralSecretFilter::new(host.vault_epoch, vec![]);
    let cursors = CaptureCursorRegistry::default();

    match action.as_str() {
        "workspace.read" | "git.status" | "git.log" | "lsp.symbols" | "lsp.diagnostics" => {
            let root = effective_root.as_deref().ok_or_else(|| {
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
            let root = effective_root.as_deref().ok_or_else(|| {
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
            let canonical_args = json!({
                "path": rel,
                "contentSha256": hex::encode(Sha256::digest(content.as_bytes())),
                "humanConfirmed": req.params.get("humanConfirmed").and_then(Value::as_bool).unwrap_or(false)
            });
            require_approval_for_action(
                store,
                principal,
                "worktree.write",
                &rel,
                &canonical_args,
                false,
                now,
                approval_id,
            )?;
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
        "plugin.invoke" => {
            // R3-06: Production call to `authorize_from_live_registry` against live `PluginRegistry`!
            let slug = req_str(&req.params, "pluginSlug")?;
            let cmd = req_str(&req.params, "command")?;
            let caller_perms: BTreeSet<String> = grant.actions.clone();
            let live = host.live_plugins.as_ref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.pluginRegistryUnavailable",
                )
            })?;
            let mut core_map = host.core_plugins.lock().unwrap_or_else(|e| e.into_inner());
            let mapping =
                authorize_from_live_registry(&mut core_map, live, &slug, &cmd, &caller_perms)?;
            if mapping.requires_native_host {
                let canonical_args = json!({
                    "pluginSlug": slug,
                    "command": cmd,
                    "humanConfirmed": req.params.get("humanConfirmed").and_then(Value::as_bool).unwrap_or(false)
                });
                require_approval_for_action(
                    store,
                    principal,
                    "plugin.invoke",
                    &format!("{slug}.{cmd}"),
                    &canonical_args,
                    false,
                    now,
                    approval_id,
                )?;
            }
            // After live authorization passes, actual scoped plugin command execution is only available
            // when a host RPC endpoint is registered for that command; never return fake execution data.
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.pluginHostInvocationNotBound",
            )
            .with_details(json!({ "pluginSlug": slug, "command": cmd, "authorized": true })))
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
            if !engine.eq_ignore_ascii_case("sqlite") {
                return Err(OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.dbConnectionNotBound",
                ));
            }
            // R3-09: Open real RO handle FIRST and derive DbTargetIdentity strictly from that handle!
            let db_path = req_str(&req.params, "dbPath")?;
            let (conn, live_identity) = open_sqlite_ro_with_identity(Path::new(&db_path))?;
            let stored = store.lookup_db_qualification(&live_identity.target_fingerprint)?;
            authorize_db_operation("sqlite", op, Some(&live_identity), stored.as_ref())?;
            match op {
                // Fixed metadata operations ALWAYS run hardcoded backend SQL (NEVER caller SQL!).
                "db.list_tables" => run_sqlite_ro_stmt(
                    &conn,
                    "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') ORDER BY name",
                    None,
                ),
                "db.describe_table" => {
                    let table_name = req_str(&req.params, "tableName")?;
                    if table_name.is_empty()
                        || !table_name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        return Err(OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidTableName",
                        ));
                    }
                    run_sqlite_ro_stmt(
                        &conn,
                        "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1)",
                        Some(&table_name),
                    )
                }
                _ => {
                    let sql = req_str(&req.params, "sql")?;
                    run_sqlite_ro_stmt(&conn, &sql, None)
                }
            }
        }
        "backup.status" => {
            let dir = host.data_dir.as_ref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.backupDirUnavailable",
                )
            })?;
            let db_file = dir.join("orchestration.db");
            let backups_dir = dir.join("backups");
            let backup_count = std::fs::read_dir(&backups_dir)
                .map(|it| it.flatten().count())
                .unwrap_or(0);
            let db_bytes = std::fs::metadata(&db_file).map(|m| m.len()).unwrap_or(0);
            Ok(json!({
                "action": "backup.status",
                "dbExists": db_file.is_file(),
                "dbBytes": db_bytes,
                "backupCount": backup_count
            }))
        }
        "backup.trigger" => {
            let dir = host.data_dir.as_ref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.backupDirUnavailable",
                )
            })?;
            let canonical_args = json!({
                "target": "orchestration.db",
                "humanConfirmed": req.params.get("humanConfirmed").and_then(Value::as_bool).unwrap_or(false)
            });
            require_approval_for_action(
                store,
                principal,
                "backup.trigger",
                "orchestration.db",
                &canonical_args,
                false,
                now,
                approval_id,
            )?;
            let backups_dir = dir.join("backups");
            std::fs::create_dir_all(&backups_dir).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.backupFailed",
                )
            })?;
            let dest = backups_dir.join(format!("orchestration-{now}.db"));
            store.backup_to_path(&dest).map_err(|e| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.backupFailed",
                )
                .with_details(json!({ "reason": e }))
            })?;
            let bytes = std::fs::read(&dest).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.backupFailed",
                )
            })?;
            Ok(json!({
                "action": "backup.trigger",
                "backupPath": dest.to_string_lossy(),
                "bytes": bytes.len(),
                "sha256": hex::encode(Sha256::digest(&bytes))
            }))
        }
        "ssh.exec" | "ssh.terminal.send" | "sftp.read" | "sftp.write" => {
            let target_sid = req_str(&req.params, "targetSessionId")?;
            let payload = req
                .params
                .get("payload")
                .and_then(Value::as_str)
                .unwrap_or("");
            let is_write = matches!(
                action.as_str(),
                "ssh.exec" | "ssh.terminal.send" | "sftp.write"
            );
            let mut ssh_ctx = ctx.clone();
            if is_write {
                let canonical_args = json!({
                    "targetSessionId": target_sid,
                    "payloadSha256": hex::encode(Sha256::digest(payload.as_bytes())),
                    "humanConfirmed": req.params.get("humanConfirmed").and_then(Value::as_bool).unwrap_or(false)
                });
                ssh_ctx.approval_confirmed = require_approval_for_action(
                    store,
                    principal,
                    &action,
                    &target_sid,
                    &canonical_args,
                    false,
                    now,
                    approval_id,
                )?;
            }
            let cancel = AtomicBool::new(false);
            let (val, cursor) = execute_ssh_domain_action(
                &ssh_ctx,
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
        "search.local" => {
            // R4-13: Search REAL files inside the authorized `effective_root` (ignoring caller-supplied `corpus`)!
            let root_str = effective_root.as_deref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.worktreeNotBound",
                )
            })?;
            let canon_root = std::fs::canonicalize(root_str).map_err(|_| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidPath")
            })?;
            let mut real_docs: Vec<(String, String)> = Vec::new();
            let walker = ignore::WalkBuilder::new(&canon_root)
                .follow_links(false)
                .hidden(false)
                .max_filesize(Some(256 * 1024))
                .build();
            for entry in walker.flatten() {
                if real_docs.len() >= 500 {
                    break;
                }
                let path = entry.path();
                if path.is_dir() || path.components().any(|c| c.as_os_str() == ".git") {
                    continue;
                }
                if let Ok(meta) = std::fs::symlink_metadata(path) {
                    if meta.file_type().is_symlink() || !meta.is_file() {
                        continue;
                    }
                }
                if let (Ok(rel), Ok(text)) = (
                    path.strip_prefix(&canon_root),
                    std::fs::read_to_string(path),
                ) {
                    real_docs.push((rel.to_string_lossy().replace('\\', "/"), text));
                }
            }
            let refs: Vec<(&str, &str)> = real_docs
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            execute_utility_domain_action(
                &ctx,
                "search.local",
                &req.params,
                &refs,
                &host.notification_limiter,
                &filter,
                &cursors,
                now,
            )
        }
        "notification.send" => {
            let mut val = execute_utility_domain_action(
                &ctx,
                "notification.send",
                &req.params,
                &[],
                &host.notification_limiter,
                &filter,
                &cursors,
                now,
            )?;
            // R4-13: Persist & emit a real observable `domain.notification` event on the orchestration bus!
            let notif_id = format!("notif-{}", uuid::Uuid::new_v4().simple());
            let seq = store
                .append_event(
                    principal.run_id.as_deref(),
                    &ctx.dispatch_id,
                    1,
                    "domain.notification",
                    &json!({
                        "notificationId": notif_id,
                        "title": val["title"],
                        "body": val["body"],
                        "actor": principal.subject
                    }),
                    now,
                )
                .map_err(|e| super::scheduler::store_msg_err(&e))?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert("notificationId".into(), json!(notif_id));
                obj.insert("eventSeq".into(), json!(seq.to_string()));
            }
            Ok(val)
        }
        "clipboard.write_text" => {
            let mut util_ctx = ctx.clone();
            let text = req.params.get("text").and_then(Value::as_str).unwrap_or("");
            let canonical_args = json!({
                "textSha256": hex::encode(Sha256::digest(text.as_bytes())),
                "humanConfirmed": req.params.get("humanConfirmed").and_then(Value::as_bool).unwrap_or(false)
            });
            util_ctx.approval_confirmed = require_approval_for_action(
                store,
                principal,
                "clipboard.write_text",
                "clipboard",
                &canonical_args,
                true,
                now,
                approval_id,
            )?;
            execute_utility_domain_action(
                &util_ctx,
                "clipboard.write_text",
                &req.params,
                &[],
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
        | "server.start" => {
            let needs_approval = matches!(
                action.as_str(),
                "document.edit" | "notes.write" | "dap.evaluate" | "tunnel.start" | "server.start"
            );
            let approved = if needs_approval {
                let target = req
                    .params
                    .get("path")
                    .or_else(|| req.params.get("bindAddr"))
                    .and_then(Value::as_str)
                    .unwrap_or(&action);
                require_approval_for_action(
                    store,
                    principal,
                    &action,
                    target,
                    &req.params,
                    false,
                    now,
                    approval_id,
                )?
            } else {
                false
            };
            let prefix = req
                .params
                .get("allowedBucketPrefix")
                .and_then(Value::as_str);
            execute_p2_infra_action(&action, &req.params, approved, person_only_verified, prefix)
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
            )?;
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.browserDomDriverUnavailable",
            ))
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
