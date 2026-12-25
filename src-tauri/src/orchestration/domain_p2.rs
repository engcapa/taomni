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
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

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
            Ok(json!({ "presigned": true, "method": "GET", "ttlSecs": ttl, "objectKey": key }))
        }
        "storage.list_buckets" | "storage.list_objects" | "storage.get" => {
            Ok(json!({ "action": action, "readOnly": true }))
        }
        "document.edit" | "notes.write" => {
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.approvalRequired",
                ));
            }
            Ok(json!({ "action": action, "draftMode": true, "undoAvailable": true }))
        }
        "archive.extract" => {
            let entry = params
                .get("entryPath")
                .and_then(Value::as_str)
                .unwrap_or("");
            if entry.contains("..") || Path::new(entry).is_absolute() {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.archiveSlipDenied",
                ));
            }
            Ok(json!({ "extracted": entry }))
        }
        "dap.evaluate" => {
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.dapEvaluateRequiresApproval",
                ));
            }
            Ok(json!({ "action": "dap.evaluate", "executable": true }))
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
            Ok(json!({ "action": action, "bindAddr": "127.0.0.1", "ttlSecs": ttl }))
        }
        "backup.status" => Ok(json!({ "action": "backup.status", "readOnly": true })),
        "backup.trigger" => {
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.approvalRequired",
                ));
            }
            Ok(json!({ "action": "backup.trigger", "queued": true }))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedP2InfraAction",
        )),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DownloadReceipt {
    pub bytes_received: u64,
    pub resumed_from_bytes: u64,
    pub restarted_from_zero: bool,
    pub sha256_hex: String,
    pub direct_fallback_used: bool,
}

/// TASK-22a verified resumable artifact download: honors explicit proxy/direct routing without
/// silent direct fallback, validates `Range`/`Content-Range` (reporting restart if server returns 200),
/// stops I/O immediately on cancel, verifies SHA-256 before atomic replacement!
pub async fn verified_resumable_download(
    url: &str,
    dest_path: &Path,
    partial_path: &Path,
    expected_sha256: &str,
    proxy_url: Option<&str>,
    direct_mode: bool,
    cancel: &AtomicBool,
) -> Result<DownloadReceipt, OrchestrationError> {
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;

    let mut builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(20));
    if direct_mode {
        builder = builder.no_proxy();
    } else if let Some(p) = proxy_url {
        let proxy = reqwest::Proxy::all(p).map_err(|_| {
            OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidProxy")
        })?;
        builder = builder.proxy(proxy);
    }
    let client = builder.build().map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.httpClientBuild",
        )
    })?;

    let existing_len = std::fs::metadata(partial_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let mut req = client.get(url);
    if existing_len > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
    }
    let resp = req.send().await.map_err(|e| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            true,
            "orch.error.downloadProxyOrNetFailed",
        )
        .with_details(json!({ "reason": e.to_string(), "directFallbackUsed": false }))
    })?;

    let (restarted, resumed_from) =
        if existing_len > 0 && resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
            let cr = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !cr.starts_with(&format!("bytes {existing_len}-")) {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    true,
                    "orch.error.invalidContentRange",
                ));
            }
            (false, existing_len)
        } else if resp.status().is_success() {
            (existing_len > 0, 0)
        } else {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.downloadHttpStatus",
            ));
        };

    let mut file = if resumed_from > 0 {
        tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(partial_path)
            .await
    } else {
        tokio::fs::File::create(partial_path).await
    }
    .map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.partialFileOpen",
        )
    })?;

    let mut stream = resp.bytes_stream();
    let mut received = resumed_from;
    while let Some(chunk_res) = stream.next().await {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.downloadCancelled",
            ));
        }
        let chunk = chunk_res.map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.downloadStreamErr",
            )
        })?;
        file.write_all(&chunk).await.map_err(|_| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.partialWriteErr",
            )
        })?;
        received += chunk.len() as u64;
    }
    file.flush().await.ok();
    drop(file);

    let full_bytes = std::fs::read(partial_path).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.checksumReadErr",
        )
    })?;
    let actual_sha = hex::encode(Sha256::digest(&full_bytes));
    if actual_sha != expected_sha256 {
        let _ = std::fs::remove_file(partial_path);
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.checksumMismatch",
        ));
    }
    std::fs::rename(partial_path, dest_path).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.atomicReplaceFailed",
        )
    })?;
    Ok(DownloadReceipt {
        bytes_received: received,
        resumed_from_bytes: resumed_from,
        restarted_from_zero: restarted,
        sha256_hex: actual_sha,
        direct_fallback_used: false,
    })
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
            Ok(json!({ "action": action, "personalDataGate": true }))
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
            Ok(json!({ "sent": true, "draftId": draft_id }))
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
            Ok(json!({ "captured": true, "egressPolicy": "local_llm_only" }))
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
            Ok(json!({ "action": action, "egressPolicy": egress, "localFirst": true }))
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
