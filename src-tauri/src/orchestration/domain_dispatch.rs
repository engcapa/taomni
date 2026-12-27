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
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::controlled_exec::ControlledFileExecutor;
use super::db_qualification::{authorize_db_operation, qualify_sqlite_read_only};
use super::dispatch_cmd::{DispatchHostContext, req_str};
use super::domain_auth::{
    authorize_domain_action, is_desktop_human, recheck_before_effect, require_approval_for_action,
    require_contained_in_worktree, resolve_caller_grant_and_root,
};
use super::domain_exec::{
    DomainExecutionContext, execute_ssh_domain_action, execute_utility_domain_action,
    execute_workspace_git_db_action,
};
use super::domain_p2::check_hard_forbidden_action;
use super::executor::{CaptureCursorRegistry, EphemeralSecretFilter};
use super::plugin_bridge::authorize_from_live_registry;
use super::policy::SensitivityLabel;
use super::sqlite_readonly::{ScopedSqlite, query as run_sqlite_ro_stmt};
use super::store::OrchestrationStore;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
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
        .or_else(|| req.params.get("rootDir"))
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
    let person_only_verified = is_desktop_human(principal) && !host.vault_locked;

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
        "fs.stat" => {
            super::file_stat::read(store, principal, &req.params, host.vault_epoch, now)
        }
        "git.branch" => super::git_branch_read::read_branch(
            store,
            principal,
            &req.params,
            &grant,
            host.vault_epoch,
            now,
        ),
        "workspace.read" | "git.status" | "git.log" | "lsp.symbols" | "lsp.diagnostics" => {
            authorize_domain_action(
                store,
                &grant,
                &action,
                &[SensitivityLabel::Internal],
                "local:workspace",
                None,
                host.vault_epoch,
                now,
            )?;
            let root = effective_root.as_deref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.worktreeNotBound",
                )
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
            authorize_domain_action(
                store,
                &grant,
                "worktree.write",
                &[SensitivityLabel::Internal],
                "local:workspace",
                None,
                host.vault_epoch,
                now,
            )?;
            let root = effective_root.as_deref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.worktreeNotBound",
                )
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
            let now = recheck_before_effect(store, principal, &grant, approval_id, now)?;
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
        "plugin.list" => {
            authorize_domain_action(
                store,
                &grant,
                &action,
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
            let live = host.live_plugins.as_ref().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.pluginRegistryUnavailable",
                )
            })?;
            let requested = req.params.get("pluginSlug").and_then(Value::as_str);
            let records = if let Some(slug) = requested {
                if slug.is_empty()
                    || slug.len() > 128
                    || !slug
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidPluginSlug",
                    ));
                }
                if !is_desktop_human(principal) {
                    authorize_domain_action(
                        store,
                        &grant,
                        &action,
                        &[SensitivityLabel::Internal],
                        &format!("plugin:slug:{slug}"),
                        None,
                        host.vault_epoch,
                        now,
                    )?;
                }
                live.get(slug).into_iter().collect::<Vec<_>>()
            } else if is_desktop_human(principal) {
                live.list()
            } else {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.pluginTargetRequired",
                ));
            };
            super::plugin_bridge::project_plugin_inventory(&records)
        }
        "plugin.invoke" => {
            authorize_domain_action(
                store,
                &grant,
                "plugin.invoke",
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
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
            authorize_domain_action(
                store,
                &grant,
                "db.qualify_sqlite",
                &[SensitivityLabel::Internal],
                "local:workspace",
                None,
                host.vault_epoch,
                now,
            )?;
            // A Worker may not qualify its own target or reuse the main
            // window's qualification as an independent session grant.
            if !is_desktop_human(principal) {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.dbQualificationRequired",
                ));
            }
            let db_path = req_str(&req.params, "dbPath")?;
            let safe_db = require_contained_in_worktree(
                principal,
                effective_root.as_deref(),
                Path::new(&db_path),
                true,
            )?;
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
            let ev = qualify_sqlite_read_only(&safe_db, read_sql, write_sql)?;
            store.record_db_qualification(&ev, now)?;
            Ok(serde_json::to_value(ev).unwrap_or(Value::Null))
        }
        "db.query" | "db.freeform_query" | "db.list_tables" | "db.describe_table" => {
            authorize_domain_action(
                store,
                &grant,
                &action,
                &[SensitivityLabel::Internal],
                "local:workspace",
                None,
                host.vault_epoch,
                now,
            )?;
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
            // R3-09 & R5-03: Enforce worktree containment BEFORE opening SQLite handle!
            let db_path = req_str(&req.params, "dbPath")?;
            let safe_db = require_contained_in_worktree(
                principal,
                effective_root.as_deref(),
                Path::new(&db_path),
                true,
            )?;
            if op == "db.freeform_query" && !is_desktop_human(principal) {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.dbQualificationRequired",
                ));
            }
            let db = ScopedSqlite::open(&safe_db)?;
            let stored = store.lookup_db_qualification(&db.identity.target_fingerprint)?;
            authorize_db_operation("sqlite", op, Some(&db.identity), stored.as_ref())?;
            match op {
                // Fixed metadata operations ALWAYS run hardcoded backend SQL (NEVER caller SQL!).
                "db.list_tables" => run_sqlite_ro_stmt(
                    &db,
                    "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') ORDER BY name",
                    None,
                ),
                "db.describe_table" => {
                    // Worker metadata must use the object-bound approval path in the service.
                    if !is_desktop_human(principal) {
                        return Err(OrchestrationError::new(
                            ErrorCode::ScopeDenied,
                            false,
                            "orch.error.sqliteObjectDenied",
                        ));
                    }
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
                    let mut result = run_sqlite_ro_stmt(
                        &db,
                        &format!("PRAGMA table_info('{table_name}')"),
                        None,
                    )?;
                    if let Some(columns) = result["columns"].as_array_mut() {
                        columns.retain(|column| column != "cid");
                    }
                    if let Some(rows) = result["rows"].as_array_mut() {
                        for row in rows {
                            if let Some(object) = row.as_object_mut() {
                                object.remove("cid");
                            }
                        }
                    }
                    Ok(result)
                }
                _ => {
                    let sql = req_str(&req.params, "sql")?;
                    run_sqlite_ro_stmt(&db, &sql, None)
                }
            }
        }
        "backup.status" | "backup.trigger" => super::backup_domain::execute_backup_action(
            store,
            principal,
            req,
            &action,
            &grant,
            host,
            now,
            approval_id,
        ),
        "ssh.exec" | "ssh.terminal.send" | "sftp.read" | "sftp.write" => {
            authorize_domain_action(
                store,
                &grant,
                &action,
                &[SensitivityLabel::Internal],
                "ssh:fixed-session",
                None,
                host.vault_epoch,
                now,
            )?;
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
            let now = recheck_before_effect(
                store,
                principal,
                &grant,
                if is_write { approval_id } else { None },
                now,
            )?;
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
        "search.history" => {
            authorize_domain_action(
                store,
                &grant,
                &action,
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
            super::fleet_search::search_authorized(
                store,
                principal,
                &grant,
                &req.params,
                host.vault_epoch,
            )
        }
        "search.local" => {
            authorize_domain_action(
                store,
                &grant,
                "search.local",
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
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
            let query = req_str(&req.params, "query")?;
            if query.trim().is_empty() || query.len() > 512 {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidQuery",
                ));
            }
            let mut real_docs: Vec<(String, String)> = Vec::new();
            let source = req
                .params
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("files");
            if source == "git" {
                // Git history can expose files outside a checkout. Require a distinct human choice.
                if !is_desktop_human(principal) || req.params["humanConfirmed"] != true {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.historyNotGranted",
                    ));
                }
                let history = super::worktree_mgr::WorktreeManager::run_safe_git(
                    &canon_root,
                    &[
                        "log",
                        "--no-show-signature",
                        "-n",
                        "100",
                        "--format=%H %s",
                        "HEAD",
                        "--",
                    ],
                )?;
                for line in history.lines() {
                    if let Some((oid, subject)) = line.split_once(' ') {
                        real_docs
                            .push((format!("git:{oid}"), subject.chars().take(4096).collect()));
                    }
                }
            } else if source == "files" {
                let mut budget = 8 * 1024 * 1024usize;
                let walker = ignore::WalkBuilder::new(&canon_root)
                    .follow_links(false)
                    .hidden(true)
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
                    let Ok(meta) = std::fs::symlink_metadata(path) else {
                        continue;
                    };
                    if !meta.is_file() || meta.len() > 256 * 1024 || meta.len() > budget as u64 {
                        continue;
                    }
                    let Ok(rel) = path.strip_prefix(&canon_root) else {
                        continue;
                    };
                    if rel
                        .components()
                        .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
                    {
                        continue;
                    }
                    let Ok(safe) =
                        super::controlled_exec::resolve_contained_path(&canon_root, rel, true)
                    else {
                        continue;
                    };
                    use std::io::Read;
                    let Ok(file) = std::fs::File::open(safe) else {
                        continue;
                    };
                    let mut text = String::new();
                    let limit = budget.min(256 * 1024);
                    if file
                        .take((limit + 1) as u64)
                        .read_to_string(&mut text)
                        .is_ok()
                        && text.len() <= limit
                        && !text.contains('\0')
                    {
                        budget -= text.len();
                        real_docs.push((rel.to_string_lossy().replace('\\', "/"), text));
                    }
                }
            } else {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidSearchSource",
                ));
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
            authorize_domain_action(
                store,
                &grant,
                "notification.send",
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
            let now = recheck_before_effect(store, principal, &grant, None, now)?;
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
            authorize_domain_action(
                store,
                &grant,
                "clipboard.write_text",
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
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
            let now = recheck_before_effect(store, principal, &grant, approval_id, now)?;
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
        _ => super::domain_dispatch_p2::execute_p2_domain_command(
            store,
            principal,
            req,
            &action,
            &grant,
            effective_root.as_deref(),
            approval_id,
            person_only_verified,
            now,
            host,
        ),
    }
}
