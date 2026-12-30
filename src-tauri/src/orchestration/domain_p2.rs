//! P2 domain admission and bounded local executors (§5.2, §6.5 / TASK-22a–d).
//!
//! Only document/notes and bounded archive extraction below perform local
//! effects. Storage signing, DAP, mail, browser, media and MFA remain guarded
//! but unavailable until their real scoped host connectors are bound.
//! The resumable download helper is not itself a production model manager.
//! Never turn a policy check or a local replay marker into an effect receipt.

use super::contract::{ErrorCode, OrchestrationError};
pub use super::domain_download::{DownloadReceipt, verified_resumable_download};
use serde_json::{Value, json};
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
        || action == "vault.fill_plaintext"
        || action == "mfa.read_secret"
        || action == "mfa.fill_plaintext"
        || action == "server.bind_wildcard"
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
    execute_p2_infra_action_scoped(
        action,
        params,
        approval_confirmed,
        person_only_verified,
        allowed_bucket_prefix,
        None,
        0,
    )
}

pub(super) fn execute_p2_infra_action_scoped(
    action: &str,
    params: &Value,
    approval_confirmed: bool,
    person_only_verified: bool,
    allowed_bucket_prefix: Option<&str>,
    profile: Option<&Path>,
    vault_epoch: u64,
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
            super::local_document::edit(
                action,
                Path::new(root),
                Path::new(rel),
                content,
                params.get("expectedSha256").and_then(Value::as_str),
                profile,
            )
        }
        "archive.extract" => {
            if !approval_confirmed {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.approvalRequired",
                ));
            }
            let selected = params.get("entryPath").and_then(Value::as_str);
            // Reject an unsafe requested entry even when required file parameters
            // are absent (the existing hard denial is preserved).
            if selected.is_some_and(|p| p.contains("..") || Path::new(p).is_absolute()) {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.archiveSlipDenied",
                ));
            }
            let raw = params
                .get("archivePath")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingArchivePath",
                    )
                })?;
            let dest = params
                .get("destDir")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.missingDestDir",
                    )
                })?;
            // Normalize the explicitly authorized destination parent. The
            // implementation never creates missing parents or replaces a directory.
            let dest = Path::new(dest);
            let parent = dest
                .parent()
                .and_then(|p| p.canonicalize().ok())
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.pathOutsideWorktree",
                    )
                })?;
            let dest = parent.join(dest.file_name().ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.pathOutsideWorktree",
                )
            })?);
            #[cfg(test)]
            return super::local_archive::extract(
                Path::new(raw),
                &dest,
                selected,
                params["expectedArchiveSha256"].as_str(),
                vault_epoch,
            );
            #[cfg(not(test))]
            {
                let _ = (raw, dest, vault_epoch);
                // The real dispatcher must bind a host-derived worktree and
                // private profile stage. No path-only production fallback.
                Err(OrchestrationError::new(
                    ErrorCode::ToolUnavailable,
                    false,
                    "orch.error.archivePrivateStageUnavailable",
                ))
            }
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
            // A successful bind alone gives the caller no usable service or lifecycle.
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.networkHostRequired",
            ))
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
        "calendar.create" => {
            if !person_only_verified {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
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

/// Resolve an existing ancestor without creating a browser profile. This
/// policy check does not launch a browser or prove network isolation.
fn resolved_profile(path: &Path) -> Result<std::path::PathBuf, OrchestrationError> {
    let deny = || {
        OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.browserMustUseIsolatedEmptyProfile",
        )
    };
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(deny());
    }
    let mut ancestor = path.to_path_buf();
    let mut tail = Vec::new();
    loop {
        match ancestor.symlink_metadata() {
            Ok(meta) => {
                if !meta.is_dir() || meta.file_type().is_symlink() {
                    return Err(deny());
                }
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tail.push(ancestor.file_name().ok_or_else(&deny)?.to_os_string());
                ancestor = ancestor.parent().ok_or_else(&deny)?.to_path_buf();
            }
            Err(_) => return Err(deny()),
        }
    }
    let mut resolved = ancestor.canonicalize().map_err(|_| deny())?;
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }
    Ok(resolved)
}

/// TASK-22c policy probe. The dispatcher still denies actual DOM execution.
pub fn validate_sandbox_browser_navigation(
    user_data_dir: &Path,
    personal_browser_profile_dir: &Path,
    target_url: &str,
    redirect_url: Option<&str>,
    domain_allowlist: &HashSet<String>,
) -> Result<Value, OrchestrationError> {
    let profile = resolved_profile(user_data_dir)?;
    let personal = resolved_profile(personal_browser_profile_dir)?;
    if profile.starts_with(&personal) || personal.starts_with(&profile) {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.browserMustUseIsolatedEmptyProfile",
        ));
    }
    if profile.exists()
        && std::fs::read_dir(&profile).map_or(true, |mut entries| entries.next().is_some())
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.browserMustUseIsolatedEmptyProfile",
        ));
    }
    let check_host = |raw: &str| -> Result<String, OrchestrationError> {
        let denied = || {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.browserDomainNotAllowlisted",
            )
        };
        let parsed = url::Url::parse(raw).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidBrowserUrl",
            )
        })?;
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
        {
            return Err(denied());
        }
        let Some(url::Host::Domain(host)) = parsed.host() else {
            return Err(denied());
        };
        let host = host.to_ascii_lowercase();
        if host == "localhost"
            || host.ends_with(".localhost")
            || host.ends_with('.')
            || !domain_allowlist.contains(&host)
        {
            return Err(denied());
        }
        Ok(host)
    };
    let host = check_host(target_url)?;
    if let Some(redirect) = redirect_url {
        check_host(redirect).map_err(|_| {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.browserRedirectEscapeDenied",
            )
        })?;
    }
    Ok(json!({"policyOnly":true,"allowedHost":host}))
}

/// TASK-22d: User-selected screenshot, local-first OCR/voice, and bound `mfa.authorize_authentication`.
pub fn execute_media_and_mfa_action(
    action: &str,
    params: &Value,
    person_only_verified: bool,
    vault_locked: bool,
) -> Result<Value, OrchestrationError> {
    if vault_locked {
        return Err(OrchestrationError::new(
            ErrorCode::VaultLocked,
            false,
            "orch.error.vaultLocked",
        ));
    }
    match action {
        "capture.screenshot" => {
            let window = params
                .get("selectedWindowId")
                .and_then(Value::as_str)
                .is_some_and(|id| {
                    !id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
                });
            let region = params
                .get("selectedRegion")
                .and_then(Value::as_object)
                .is_some_and(|r| {
                    ["x", "y"].iter().all(|k| {
                        r.get(*k)
                            .and_then(Value::as_i64)
                            .is_some_and(|v| (-65536..=65536).contains(&v))
                    }) && ["width", "height"].iter().all(|k| {
                        r.get(*k)
                            .and_then(Value::as_u64)
                            .is_some_and(|v| (1..=32768).contains(&v))
                    })
                });
            // This confirms only a well-formed selection candidate. No actual
            // capture grant is accepted here. The owner-only region broker
            // requires an independent review through local_ocr.
            let explicit_target = window || region;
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
            if !matches!(egress, "local_llm_only" | "allow_cloud_llm" | "no_llm_body")
                || (egress == "allow_cloud_llm" && !cloud_opt_in)
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.localOnlyEgressRequired",
                ));
            }
            if !person_only_verified {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.localMediaEngineNotConfigured",
            ))
        }
        "mfa.authorize_authentication" => {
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
            if [target, round]
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 256 || s.chars().any(char::is_control))
            {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.mfaBindingMissing",
                ));
            }
            // Only the dedicated primary-window endpoint can answer a live
            // SSH round. Arbitrary domain callers cannot create or consume
            // a challenge by supplying these two identifiers.
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.mfaTargetBrokerUnavailable",
            ))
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
