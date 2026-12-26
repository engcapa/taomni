//! P2/Infra/Personal-comms/Browser/Media/Delegation handlers split from `domain_dispatch.rs`
//! (R5-03 unified Core authorization; keeps both files well under the 800-line limit).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::delegate_mcp::{DelegateTaskInput, handle_internal_delegate_task};
use super::dispatch_cmd::{DispatchHostContext, parse_params, req_str};
use super::domain_auth::{
    authorize_domain_action, dispatch_has_public_code_egress, dispatch_has_unknown_mail_send,
    require_approval_for_action, require_contained_in_worktree,
};
use super::domain_p2::{
    execute_media_and_mfa_action, execute_p2_infra_action, execute_personal_comms_action,
    validate_sandbox_browser_navigation,
};
use super::policy::{GrantScope, SensitivityLabel};
use super::store::OrchestrationStore;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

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
                grant,
                action,
                &[SensitivityLabel::Internal],
                "local:desktop",
                None,
                host.vault_epoch,
                now,
            )?;
            if action == "server.start" {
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
        "document.edit" | "notes.write" | "archive.extract" | "dap.evaluate" | "tunnel.start" => {
            let dest = if matches!(action, "document.edit" | "notes.write" | "archive.extract") {
                "local:workspace"
            } else {
                "local:desktop"
            };
            authorize_domain_action(
                grant,
                action,
                &[SensitivityLabel::Internal],
                dest,
                None,
                host.vault_epoch,
                now,
            )?;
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
                if let Some(obj) = sanitized_params.as_object_mut() {
                    obj.insert("worktreeRoot".into(), json!(root));
                    obj.remove("rootDir");
                }
            } else if action == "archive.extract" {
                let archive_path = req_str(&req.params, "archivePath")?;
                let dest_dir = req_str(&req.params, "destDir")?;
                let safe_archive = require_contained_in_worktree(
                    principal,
                    effective_root,
                    Path::new(&archive_path),
                    true,
                )?;
                let safe_dest = require_contained_in_worktree(
                    principal,
                    effective_root,
                    Path::new(&dest_dir),
                    false,
                )?;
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
            let approved = require_approval_for_action(
                store,
                principal,
                action,
                &target,
                &sanitized_params,
                false,
                now,
                approval_id,
            )?;
            execute_p2_infra_action(
                action,
                &sanitized_params,
                approved,
                person_only_verified,
                None,
            )
        }
        "mail.search" | "mail.read" | "mail.draft" | "mail.send" | "calendar.list"
        | "contacts.search" => {
            // R5-03: Personal data grant, public egress, and unknown send state are ALL derived strictly
            // from Core DB (`grants` + `effects`), NEVER from caller request params!
            authorize_domain_action(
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
            let personal_dir = host
                .data_dir
                .as_ref()
                .map(|d| d.join("browser-personal-profile"))
                .unwrap_or_else(|| PathBuf::from("/nonexistent-core-personal-profile"));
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
                && egress != "local_llm_only"
            {
                "cloud:llm"
            } else {
                "local:desktop"
            };
            authorize_domain_action(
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
            let mut rounds = host
                .used_hotp_rounds
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            execute_media_and_mfa_action(
                action,
                &sanitized_params,
                person_only_verified,
                host.vault_locked,
                &mut rounds,
            )
        }
        "delegate.task" => {
            authorize_domain_action(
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
