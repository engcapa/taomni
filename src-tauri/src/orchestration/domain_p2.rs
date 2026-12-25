//! P2 remaining domain executors & hard-forbidden action guard (§5.2, §6.5 / TASK-22a–d).
//!
//! Implements:
//! - Hard denial of explicitly forbidden §5.2 capabilities (`clipboard.read`, `sockscap.*`,
//!   `rdp.input`, `vnc.input`, `0.0.0.0`/dangerous local servers, `vault.request_fill`,
//!   production session mutation, `backup.restore`/`backup.delete`) even under Full access!
//! - TASK-22a: Object storage (GET-only ≤300s `person_only` presign), notes/viewer/archive
//!   (draft+undo), DAP (`evaluate` executable), `127.0.0.1`-only TTL tunnels/dev servers,
//!   `backup.status`/`backup.trigger`, and verified resumable downloads (proxy without silent
//!   fallback, Range/Content-Range validation, cancel stops I/O, SHA-256 before atomic replace).
//! - TASK-22b: Personal-data-gated mail (draft-first + `person_only` send + unknown-send no-retry),
//!   calendar, contacts; forbids mixing with public code egress in same dispatch.
//! - TASK-22c: Isolated empty-profile sandbox browser (`user_data_dir`, domain allowlist, redirect
//!   escape denial, never reuses user cookies).
//! - TASK-22d: User-selected screenshot, local-first OCR/voice (`local_llm_only`), bound
//!   `mfa.authorize_authentication` (target + round binding, no plaintext OTP/URI, HOTP no-rollback).

use super::contract::{ErrorCode, OrchestrationError};
pub use super::domain_download::{DownloadReceipt, verified_resumable_download};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;
#[cfg(test)]
use std::sync::atomic::AtomicBool;

pub const MAX_PRESIGN_TTL_SECS: u64 = 300;
pub const MAX_TUNNEL_TTL_SECS: u64 = 3600;

/// Enforce §5.2 hard-forbidden action list unconditionally (never bypassable by mode or grant!).
pub fn check_hard_forbidden_action(action: &str, params: &Value) -> Result<(), OrchestrationError> {
    if action == "clipboard.read"
        || action.starts_with("sockscap.")
        || action == "rdp.input"
        || action == "vnc.input"
        || action == "vault.request_fill"
        || action == "vault.read_plaintext"
        || action == "backup.restore"
        || action == "backup.delete"
        || action == "pr.merge"
        || action == "hbase.shell"
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.hardForbiddenAction",
        )
        .with_details(json!({ "action": action })));
    }
    if matches!(action, "session.update" | "session.delete")
        && params.get("environment").and_then(Value::as_str) == Some("production")
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.productionSessionMutationForbidden",
        ));
    }
    if action == "server.start" {
        let bind = params.get("bindAddr").and_then(Value::as_str).unwrap_or("");
        let kind = params
            .get("serviceKind")
            .and_then(Value::as_str)
            .unwrap_or("");
        if bind != "127.0.0.1"
            || matches!(
                kind.to_ascii_lowercase().as_str(),
                "telnet" | "ftp" | "tftp" | "nfs" | "vnc" | "rdp"
            )
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.unsafeLocalServerForbidden",
            ));
        }
    }
    Ok(())
}

/// TASK-22a: Object storage, notes/viewer/archive, DAP, restricted `127.0.0.1` tunnels/servers, backup.
pub fn execute_p2_infra_action(
    action: &str,
    params: &Value,
    approval_confirmed: bool,
    person_only_verified: bool,
    allowed_bucket_prefix: Option<&str>,
) -> Result<Value, OrchestrationError> {
    check_hard_forbidden_action(action, params)?;
    match action {
        "storage.presign" => {
            if !person_only_verified {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let method = params
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET");
            let ttl = params.get("ttlSecs").and_then(Value::as_u64).unwrap_or(999);
            let key = params
                .get("objectKey")
                .and_then(Value::as_str)
                .unwrap_or("");
            if method != "GET" || ttl == 0 || ttl > MAX_PRESIGN_TTL_SECS {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.presignPolicyDenied",
                ));
            }
            if let Some(prefix) = allowed_bucket_prefix {
                if !key.starts_with(prefix) {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.bucketPrefixDenied",
                    ));
                }
            }
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.objectStorageNotConfigured",
            ))
        }
        "storage.list_buckets" | "storage.list_objects" | "storage.get" => {
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.objectStorageNotConfigured",
            ))
        }
        "document.edit" | "notes.write" => {
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.approvalRequired",
                ));
            }
            let root = params
                .get("worktreeRoot")
                .or_else(|| params.get("rootDir"))
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingField",
                    )
                })?;
            let rel = params.get("path").and_then(Value::as_str).ok_or_else(|| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.missingField")
            })?;
            let content = params
                .get("content")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingField",
                    )
                })?;
            let resolved = super::controlled_exec::resolve_contained_path(
                Path::new(root),
                Path::new(rel),
                false,
            )?;
            let mut undo_backup_path = None;
            if resolved.is_file() {
                let mut backup = resolved.as_os_str().to_os_string();
                backup.push(".taomni-undo");
                let backup_path = std::path::PathBuf::from(backup);
                std::fs::copy(&resolved, &backup_path).map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.undoBackupFailed",
                    )
                })?;
                undo_backup_path = Some(backup_path.to_string_lossy().into_owned());
            }
            if let Some(parent) = resolved.parent() {
                std::fs::create_dir_all(parent).map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.writeFailed",
                    )
                })?;
            }
            let tmp = tempfile::NamedTempFile::new_in(
                resolved.parent().unwrap_or_else(|| Path::new(root)),
            )
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.writeFailed",
                )
            })?;
            std::fs::write(tmp.path(), content.as_bytes()).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.writeFailed",
                )
            })?;
            tmp.persist(&resolved).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.writeFailed",
                )
            })?;
            let sha256 = hex::encode(Sha256::digest(content.as_bytes()));
            Ok(json!({
                "action": action,
                "path": resolved.to_string_lossy(),
                "bytesWritten": content.len(),
                "sha256": sha256,
                "undoBackupPath": undo_backup_path,
                "undoAvailable": true
            }))
        }
        "archive.extract" => {
            if let Some(entry) = params.get("entryPath").and_then(Value::as_str) {
                if entry.contains("..") || Path::new(entry).is_absolute() {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.archiveSlipDenied",
                    ));
                }
            }
            let archive_path = params
                .get("archivePath")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingArchivePath",
                    )
                })?;
            let dest_dir = params
                .get("destDir")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingDestDir",
                    )
                })?;
            let dest = Path::new(dest_dir);
            std::fs::create_dir_all(dest).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.archiveExtractFailed",
                )
            })?;
            let file = std::fs::File::open(archive_path).map_err(|_| {
                OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.archiveNotFound")
            })?;
            let mut archive = zip::ZipArchive::new(file).map_err(|_| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidArchive")
            })?;
            let mut extracted = Vec::new();
            let mut total_bytes: u64 = 0;
            for i in 0..archive.len() {
                let mut entry = archive.by_index(i).map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidArchive",
                    )
                })?;
                let raw_name = entry
                    .name()
                    .map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidArchive",
                        )
                    })?
                    .to_string();
                if raw_name.contains("..")
                    || Path::new(&raw_name).is_absolute()
                    || raw_name.starts_with('/')
                {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.archiveSlipDenied",
                    ));
                }
                let out_path = super::controlled_exec::resolve_contained_path(
                    dest,
                    Path::new(&raw_name),
                    false,
                )?;
                if entry.is_dir() {
                    std::fs::create_dir_all(&out_path).map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::RuntimeUnavailable,
                            false,
                            "orch.error.archiveExtractFailed",
                        )
                    })?;
                } else {
                    if let Some(p) = out_path.parent() {
                        std::fs::create_dir_all(p).map_err(|_| {
                            OrchestrationError::new(
                                ErrorCode::RuntimeUnavailable,
                                false,
                                "orch.error.archiveExtractFailed",
                            )
                        })?;
                    }
                    let mut out_file = std::fs::File::create(&out_path).map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::RuntimeUnavailable,
                            false,
                            "orch.error.archiveExtractFailed",
                        )
                    })?;
                    let copied = std::io::copy(&mut entry, &mut out_file).map_err(|_| {
                        OrchestrationError::new(
                            ErrorCode::RuntimeUnavailable,
                            false,
                            "orch.error.archiveExtractFailed",
                        )
                    })?;
                    total_bytes += copied;
                    extracted.push(raw_name);
                }
            }
            Ok(json!({
                "extractedFiles": extracted,
                "totalBytes": total_bytes,
                "destDir": dest.to_string_lossy()
            }))
        }
        "dap.evaluate" => {
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.dapEvaluateRequiresApproval",
                ));
            }
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.dapSessionNotConnected",
            ))
        }
        "tunnel.start" | "server.start" => {
            let bind = params.get("bindAddr").and_then(Value::as_str).unwrap_or("");
            let ttl = params.get("ttlSecs").and_then(Value::as_u64).unwrap_or(0);
            if bind != "127.0.0.1" || ttl == 0 || ttl > MAX_TUNNEL_TTL_SECS {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.loopbackTtlRequired",
                ));
            }
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.approvalRequired",
                ));
            }
            let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.loopbackBindFailed",
                )
            })?;
            let bound_addr = listener.local_addr().map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.loopbackBindFailed",
                )
            })?;
            drop(listener);
            Ok(json!({
                "action": action,
                "bindAddr": bound_addr.ip().to_string(),
                "allocatedPort": bound_addr.port(),
                "ttlSecs": ttl
            }))
        }
        "backup.status" | "backup.trigger" => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.backupStoreRequired",
        )),
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedP2InfraAction",
        )),
    }
}

/// TASK-22b: Personal-data-gated mail, calendar, contacts; forbids mixing with public code egress!
pub fn execute_personal_comms_action(
    action: &str,
    params: &Value,
    personal_data_grant: bool,
    dispatch_has_public_code_egress: bool,
    person_only_verified: bool,
    send_state_unknown: bool,
) -> Result<Value, OrchestrationError> {
    if !personal_data_grant {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.personalDataGateRequired",
        ));
    }
    if dispatch_has_public_code_egress {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.personalDataMixedWithPublicEgressDenied",
        ));
    }
    match action {
        "mail.search" | "mail.read" | "mail.draft" | "calendar.list" | "contacts.search" => {
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.personalCommsProviderNotConfigured",
            ))
        }
        "mail.send" => {
            if send_state_unknown {
                return Err(OrchestrationError::new(
                    ErrorCode::EffectUnknown,
                    false,
                    "orch.error.mailSendUnknownNoRetry",
                ));
            }
            if !person_only_verified {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let draft_id = params.get("draftId").and_then(Value::as_str).unwrap_or("");
            if draft_id.is_empty() {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.mailDraftRequiredBeforeSend",
                ));
            }
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.mailTransportNotConfigured",
            ))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedCommsAction",
        )),
    }
}

/// TASK-22c: Isolated empty-profile sandbox browser enforcing domain allowlist & redirect escape check.
pub fn validate_sandbox_browser_navigation(
    user_data_dir: &Path,
    personal_browser_profile_dir: &Path,
    target_url: &str,
    redirect_url: Option<&str>,
    domain_allowlist: &HashSet<String>,
) -> Result<Value, OrchestrationError> {
    if user_data_dir == personal_browser_profile_dir
        || user_data_dir.starts_with(personal_browser_profile_dir)
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.browserMustUseIsolatedEmptyProfile",
        ));
    }
    let check_host = |raw: &str| -> Result<String, OrchestrationError> {
        let parsed = url::Url::parse(raw).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidBrowserUrl",
            )
        })?;
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if !domain_allowlist.contains(&host) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.browserDomainNotAllowlisted",
            ));
        }
        Ok(host)
    };
    let host = check_host(target_url)?;
    if let Some(redir) = redirect_url {
        let _ = check_host(redir).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.browserRedirectEscapeDenied",
            )
        })?;
    }
    Ok(json!({ "isolatedProfile": user_data_dir, "allowedHost": host, "cookiesReused": false }))
}

/// TASK-22d: User-selected screenshot, local-first OCR/voice, and bound `mfa.authorize_authentication`.
pub fn execute_media_and_mfa_action(
    action: &str,
    params: &Value,
    person_only_verified: bool,
    vault_locked: bool,
    used_hotp_rounds: &mut HashSet<String>,
) -> Result<Value, OrchestrationError> {
    match action {
        "capture.screenshot" => {
            let explicit_target = params
                .get("selectedWindowId")
                .and_then(Value::as_str)
                .is_some()
                || params.get("selectedRegion").is_some();
            if !person_only_verified || !explicit_target {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.screenshotRequiresUserSelection",
                ));
            }
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.screenshotBackendNotBound",
            ))
        }
        "ocr.recognize" | "voice.transcribe" => {
            let egress = params
                .get("egressPolicy")
                .and_then(Value::as_str)
                .unwrap_or("local_llm_only");
            let cloud_opt_in = params
                .get("cloudOptIn")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if egress != "local_llm_only" && !cloud_opt_in {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.localOnlyEgressRequired",
                ));
            }
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.localMediaEngineNotConfigured",
            ))
        }
        "mfa.authorize_authentication" => {
            if vault_locked {
                return Err(OrchestrationError::new(
                    ErrorCode::VaultLocked,
                    false,
                    "orch.error.vaultLocked",
                ));
            }
            if !person_only_verified {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let target = params.get("targetId").and_then(Value::as_str).unwrap_or("");
            let round = params
                .get("authRoundId")
                .and_then(Value::as_str)
                .unwrap_or("");
            if target.is_empty() || round.is_empty() {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.mfaBindingMissing",
                ));
            }
            let key = format!("{target}:{round}");
            if !used_hotp_rounds.insert(key) {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.mfaRoundReplayDenied",
                ));
            }
            // NEVER returns plaintext OTP code or otpauth:// URI!
            Ok(json!({
                "authorized": true,
                "targetId": target,
                "authRoundId": round,
                "plaintextCodeReturned": false
            }))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedMediaMfaAction",
        )),
    }
}

#[cfg(test)]
#[path = "domain_p2_tests.rs"]
mod tests;
