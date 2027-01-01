//! P2/Infra/Personal-comms/Browser/Media/Delegation handlers split from `domain_dispatch.rs`
//! (R5-03 unified Core authorization; keeps both files well under the 800-line limit).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::delegate_mcp::{DelegateTaskInput, handle_internal_delegate_task};
use super::dispatch_cmd::{DispatchHostContext, parse_params, req_str};
use super::domain_auth::{
    authorize_domain_action, dispatch_has_public_code_egress, dispatch_has_unknown_mail_send,
    recheck_before_effect, require_approval_for_action, require_contained_in_worktree,
};
use super::domain_p2::{
    execute_media_and_mfa_action, execute_p2_infra_action, execute_p2_infra_action_scoped,
    execute_personal_comms_action, validate_sandbox_browser_navigation,
};
use super::policy::{GrantScope, SensitivityLabel};
use super::store::OrchestrationStore;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// P2 filesystem operations must use the same strict component check as the
/// final document write, including in-root links and existing parent paths.
fn scoped_file_path(root: Option<&str>, candidate: &Path) -> Result<PathBuf, OrchestrationError> {
    let denied = || {
        OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.pathOutsideWorktree",
        )
    };
    let root = root.ok_or_else(denied)?;
    let canonical = Path::new(root).canonicalize().map_err(|_| denied())?;
    let relative = if candidate.is_absolute() {
        candidate.strip_prefix(&canonical).map_err(|_| denied())?
    } else {
        candidate
    };
    super::local_document::edit_path(&canonical, relative)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn execute_p2_domain_command(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    action: &str,
    grant: &GrantScope,
    effective_root: Option<&str>,
    approval_id: Option<&str>,
    person_only_verified: bool,
    now: i64,
    host: &DispatchHostContext,
) -> Result<Value, OrchestrationError> {
    match action {
        "storage.presign" | "storage.list_buckets" | "storage.list_objects" | "storage.get" => {
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                "storage:object",
                None,
                host.vault_epoch,
                now,
            )?;
            // R5-03: Derive allowed bucket prefix strictly from DB grant destinations (`storage:prefix:<p>`),
            // NEVER from caller `req.params["allowedBucketPrefix"]`!
            let granted_prefixes: Vec<&str> = grant
                .permitted_destinations
                .iter()
                .filter_map(|d| d.strip_prefix("storage:prefix:"))
                .collect();
            let prefix = if action == "storage.presign" {
                let key = req
                    .params
                    .get("objectKey")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let matched = granted_prefixes
                    .iter()
                    .copied()
                    .find(|p| key.starts_with(p));
                if matched.is_none() {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.bucketPrefixDenied",
                    ));
                }
                matched
            } else {
                None
            };
            execute_p2_infra_action(action, &req.params, false, person_only_verified, prefix)
        }
        "server.start" | "server.status" | "server.stop" => {
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
            if action == "server.start" {
                recheck_before_effect(store, principal, grant, None, now)?;
                host.previews
                    .start(principal, &req.params, host.vault_epoch)
            } else {
                host.previews.status(
                    principal,
                    &req_str(&req.params, "serverId")?,
                    action == "server.stop",
                )
            }
        }
        "viewer.read" => {
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                "local:workspace",
                None,
                host.vault_epoch,
                now,
            )?;
            let relative = req_str(&req.params, "path")?;
            let root = effective_root.ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.worktreeNotBound",
                )
            })?;
            let target = super::local_document::edit_path(Path::new(root), Path::new(&relative))?;
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                "local:workspace",
                Some(&target),
                host.vault_epoch,
                now,
            )?;
            authorize_domain_action(
                store,
                grant,
                "worktree:read",
                &[SensitivityLabel::Public],
                "local",
                Some(&target),
                host.vault_epoch,
                now,
            )?;
            let max_bytes = match req.params.get("maxBytes") {
                None => 128 * 1024,
                Some(value) => value.as_u64().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.outputTooLarge",
                    )
                })?,
            };
            super::local_document::viewer_text(
                Path::new(root),
                &relative,
                max_bytes,
                host.vault_epoch,
            )
        }
        "viewer.read_docx" => {
            super::docx_read::read(store, principal, &req.params, host.vault_epoch, now)
        }
        "archive.list" => {
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                "local:workspace",
                None,
                host.vault_epoch,
                now,
            )?;
            let archive_path = req_str(&req.params, "archivePath")?;
            let safe = scoped_file_path(effective_root, Path::new(&archive_path))?;
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                "local:workspace",
                Some(&safe),
                host.vault_epoch,
                now,
            )?;
            authorize_domain_action(
                store,
                grant,
                "worktree:read",
                &[SensitivityLabel::Public],
                "local",
                Some(&safe),
                host.vault_epoch,
                now,
            )?;
            let root = effective_root.ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.worktreeNotBound",
                )
            })?;
            super::local_archive::list_scoped(Path::new(root), &safe, host.vault_epoch)
        }
        "document.edit" | "notes.write" | "archive.extract" | "dap.evaluate" | "tunnel.start" => {
            let dest = if matches!(action, "document.edit" | "notes.write" | "archive.extract") {
                "local:workspace"
            } else {
                "local:desktop"
            };
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                dest,
                None,
                host.vault_epoch,
                now,
            )?;
            let selected = if action == "archive.extract" {
                super::local_archive::requested_member(&req.params)?
            } else {
                None
            };
            let mut sanitized_params = req.params.clone();
            if let Some(obj) = sanitized_params.as_object_mut() {
                obj.remove("approvalId");
            }
            if matches!(action, "document.edit" | "notes.write") {
                let root = effective_root.ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.worktreeNotBound",
                    )
                })?;
                let relative = req_str(&req.params, "path")?;
                let safe = super::local_document::edit_path(Path::new(root), Path::new(&relative))?;
                authorize_domain_action(
                    store,
                    grant,
                    action,
                    &[SensitivityLabel::Internal],
                    dest,
                    Some(&safe),
                    host.vault_epoch,
                    now,
                )?;
                if let Some(obj) = sanitized_params.as_object_mut() {
                    obj.insert("worktreeRoot".into(), json!(root));
                    obj.remove("rootDir");
                }
            } else if action == "archive.extract" {
                let archive_path = req_str(&req.params, "archivePath")?;
                let dest_dir = req_str(&req.params, "destDir")?;
                let safe_archive = scoped_file_path(effective_root, Path::new(&archive_path))?;
                let safe_dest = scoped_file_path(effective_root, Path::new(&dest_dir))?;
                for target in [&safe_archive, &safe_dest] {
                    authorize_domain_action(
                        store,
                        grant,
                        action,
                        &[SensitivityLabel::Internal],
                        dest,
                        Some(target),
                        host.vault_epoch,
                        now,
                    )?;
                }
                if let Some(obj) = sanitized_params.as_object_mut() {
                    obj.insert("archivePath".into(), json!(safe_archive.to_string_lossy()));
                    obj.insert("destDir".into(), json!(safe_dest.to_string_lossy()));
                }
            }
            let target = sanitized_params
                .get("path")
                .or_else(|| sanitized_params.get("destDir"))
                .or_else(|| sanitized_params.get("bindAddr"))
                .and_then(Value::as_str)
                .unwrap_or(action)
                .to_string();
            let undo = matches!(action, "document.edit" | "notes.write")
                && sanitized_params.get("undoId").is_some();
            let review = sanitized_params.get("reviewDocument").is_some();
            if review {
                if !matches!(action, "document.edit" | "notes.write")
                    || undo
                    || super::domain_auth::is_desktop_human(principal)
                {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.previewStale",
                    ));
                }
                #[cfg(not(unix))]
                return Err(OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.undoBackupFailed",
                ));
                #[cfg(unix)]
                {
                    let now = recheck_before_effect(store, principal, grant, None, now)?;
                    let binding =
                        super::domain_replay::current_binding(store, principal, req, host, now)?;
                    let summary =
                        super::document_undo::review::bind_edit(&mut sanitized_params, &binding)?;
                    if approval_id.is_none() {
                        return super::document_undo::review::request(
                            store,
                            principal,
                            &sanitized_params,
                            "document.edit.once",
                            summary,
                            now,
                            grant.expires_at_ms,
                        );
                    }
                }
            }
            if sanitized_params.get("undoStatus").is_some() {
                #[cfg(unix)]
                if undo
                    && req.params.get("approvalId").is_none()
                    && let Some(profile) = host.data_dir.as_deref()
                {
                    let now = recheck_before_effect(store, principal, grant, None, now)?;
                    let binding =
                        super::domain_replay::current_binding(store, principal, req, host, now)?;
                    return super::document_undo::status(
                        store,
                        profile,
                        &sanitized_params,
                        &binding,
                    );
                }
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.previewStale",
                ));
            }
            #[cfg(unix)]
            if undo && approval_id.is_none() && !super::domain_auth::is_desktop_human(principal) {
                let now = recheck_before_effect(store, principal, grant, None, now)?;
                let binding =
                    super::domain_replay::current_binding(store, principal, req, host, now)?;
                let profile = host.data_dir.as_deref().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ToolUnavailable,
                        false,
                        "orch.error.undoBackupFailed",
                    )
                })?;
                return super::document_undo::request_approval(
                    store,
                    principal,
                    profile,
                    &sanitized_params,
                    &binding,
                    now,
                    grant.expires_at_ms,
                );
            }
            let approved = require_approval_for_action(
                store,
                principal,
                action,
                &target,
                &sanitized_params,
                undo || review,
                now,
                approval_id,
            )?;
            let document = matches!(action, "document.edit" | "notes.write");
            if document || action == "archive.extract" {
                let field = if document {
                    "expectedSha256"
                } else {
                    "expectedArchiveSha256"
                };
                let valid = sanitized_params[field].as_str().is_some_and(|v| {
                    (document && v == "ABSENT")
                        || (v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                });
                if !valid {
                    return Err(OrchestrationError::new(
                        ErrorCode::PreviewStale,
                        false,
                        "orch.error.previewStale",
                    ));
                }
            }
            if action == "archive.extract" {
                let root = effective_root.ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.worktreeNotBound",
                    )
                })?;
                let profile = host.data_dir.as_deref().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ToolUnavailable,
                        false,
                        "orch.error.archivePrivateStageUnavailable",
                    )
                })?;
                let archive_path = req_str(&sanitized_params, "archivePath")?;
                let dest = req_str(&sanitized_params, "destDir")?;
                let digest = req_str(&sanitized_params, "expectedArchiveSha256")?;
                recheck_before_effect(store, principal, grant, approval_id, now)?;
                return super::local_archive::extract_scoped(
                    Path::new(root),
                    profile,
                    Path::new(&archive_path),
                    Path::new(&dest),
                    selected,
                    &digest,
                    host.vault_epoch,
                );
            }
            let profile = if document {
                Some(host.data_dir.as_deref().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ToolUnavailable,
                        false,
                        "orch.error.undoBackupFailed",
                    )
                })?)
            } else {
                None
            };
            recheck_before_effect(store, principal, grant, approval_id, now)?;
            #[cfg(unix)]
            let binding = if document {
                Some(super::domain_replay::current_binding(
                    store, principal, req, host, now,
                )?)
            } else {
                None
            };
            if document && sanitized_params.get("undoId").is_some() {
                #[cfg(unix)]
                if let (Some(profile), Some(binding)) = (profile, binding.as_deref()) {
                    return super::document_undo::restore(
                        store,
                        profile,
                        &sanitized_params,
                        binding,
                    );
                }
                return Err(OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.undoBackupFailed",
                ));
            }
            let mut receipt = execute_p2_infra_action_scoped(
                action,
                &sanitized_params,
                approved,
                person_only_verified,
                None,
                profile,
                host.vault_epoch,
            )?;
            #[cfg(unix)]
            if let (Some(profile), Some(binding)) = (profile, binding.as_deref()) {
                super::document_undo::register(
                    store,
                    profile,
                    &sanitized_params,
                    binding,
                    &mut receipt,
                    principal.dispatch_id.as_deref(),
                    now,
                )?;
            }
            if document && let Some(obj) = receipt.as_object_mut() {
                obj.remove("undoBackupPath");
                if !super::domain_auth::is_desktop_human(principal) {
                    obj.insert("path".into(), sanitized_params["path"].clone());
                }
            }
            Ok(receipt)
        }
        "mail.search" | "mail.read" | "mail.draft" | "mail.send" | "calendar.list"
        | "calendar.create" | "contacts.search" => {
            // R5-03: Personal data grant, public egress, and unknown send state are ALL derived strictly
            // from Core DB (`grants` + `effects`), NEVER from caller request params!
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Confidential],
                "local:personal",
                None,
                host.vault_epoch,
                now,
            )?;
            let personal_grant = grant
                .permitted_labels
                .contains(&SensitivityLabel::Confidential)
                && grant.permitted_destinations.contains("local:personal");
            let public_egress = dispatch_has_public_code_egress(store, principal, grant)?;
            let send_unknown = dispatch_has_unknown_mail_send(store, principal)?;
            execute_personal_comms_action(
                action,
                &req.params,
                personal_grant,
                public_egress,
                person_only_verified,
                send_unknown,
            )
        }
        "browser.navigate" => {
            // R5-03: Enforce action + `browser:sandbox` + Core DB `browser:host:<host>` allowlist
            // and Core-derived personal profile directory (NEVER trusting caller allowlist/profileDir)!
            authorize_domain_action(
                store,
                grant,
                "browser.navigate",
                &[SensitivityLabel::Internal],
                "browser:sandbox",
                None,
                host.vault_epoch,
                now,
            )?;
            let user_dir = req_str(&req.params, "userDataDir")?;
            let safe_user_dir = require_contained_in_worktree(
                principal,
                effective_root,
                Path::new(&user_dir),
                false,
            )?;
            // Core uses <app-data>/browser/{private,sites}; do not compare
            // against an invented profile location. The cache/engine remain
            // unbound and actual DOM execution is still unavailable.
            let personal_dir = host
                .data_dir
                .as_ref()
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ToolUnavailable,
                        false,
                        "orch.error.browserProfileUnavailable",
                    )
                })?
                .join("browser");
            let target_url = req_str(&req.params, "targetUrl")?;
            let redirect_url = req.params.get("redirectUrl").and_then(Value::as_str);
            let allowlist: HashSet<String> = grant
                .permitted_destinations
                .iter()
                .filter_map(|d| d.strip_prefix("browser:host:"))
                .map(|s| s.to_ascii_lowercase())
                .collect();
            validate_sandbox_browser_navigation(
                &safe_user_dir,
                &personal_dir,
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
            let egress = req
                .params
                .get("egressPolicy")
                .and_then(Value::as_str)
                .unwrap_or("local_llm_only");
            let required_dest = if matches!(action, "ocr.recognize" | "voice.transcribe")
                && egress == "allow_cloud_llm"
            {
                "cloud:llm"
            } else {
                "local:desktop"
            };
            authorize_domain_action(
                store,
                grant,
                action,
                &[SensitivityLabel::Internal],
                required_dest,
                None,
                host.vault_epoch,
                now,
            )?;
            // R5-03: Strip caller self-reported `cloudOptIn` and derive it strictly from DB grant!
            let mut sanitized_params = req.params.clone();
            if let Some(obj) = sanitized_params.as_object_mut() {
                obj.insert(
                    "cloudOptIn".into(),
                    json!(grant.permitted_destinations.contains("cloud:llm")),
                );
            }
            execute_media_and_mfa_action(
                action,
                &sanitized_params,
                person_only_verified,
                host.vault_locked,
            )
        }
        super::delegate_plan::STATUS => {
            super::delegate_authority::status::read(store, principal, req, host.vault_epoch, now)
        }
        "delegate.task" => {
            authorize_domain_action(
                store,
                grant,
                "delegate.task",
                &[SensitivityLabel::Internal],
                "local:workspace",
                None,
                host.vault_epoch,
                now,
            )?;
            let input: DelegateTaskInput = parse_params(&req.params)?;
            let child_grant = GrantScope {
                actions: input.requested_scope.iter().cloned().collect(),
                ..grant.clone()
            };
            let now = recheck_before_effect(store, principal, grant, None, now)?;
            let receipt =
                handle_internal_delegate_task(store, principal, grant, &child_grant, &input, now)?;
            Ok(serde_json::to_value(receipt).unwrap_or(Value::Null))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedDomainAction",
        )),
    }
}
