//! Mobile orchestration API routes: host-verified transport security on ALL sensitive reads/writes,
//! fine-grained device capabilities (`observe`, `reply`, `approve`, `operate`), single-use desktop
//! person verification for `person_only`, reconnect generation/target checks, isolated literal-file
//! Git commits, host-authorized clone sources & proxy, immediate revocation, and raw-byte HMAC
//! webhook ingress (R3-04, R3-05, CR-01, CR-12, CR-14 / TASK-19, 21b).

use super::auth::DeviceCapability;
use super::orchestration_git::{
    isolated_literal_commit, resolve_authorized_workspace_target, resolve_host_clone_proxy,
    validate_clone_source, validate_commit_files,
};
use super::server::{ApiError, ApiResult, Service, authenticated};
use crate::orchestration::automation_rt::{
    WEBHOOK_FRESHNESS_WINDOW_SECS, verify_webhook_hmac_sha256,
};
use crate::orchestration::contract::{
    AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, PrincipalRole,
};
use crate::orchestration::store::now_ms;
use crate::orchestration::worktree_mgr::WorktreeManager;
use axum::{
    Json,
    body::Bytes,
    extract::{ConnectInfo, Path, Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;

const PERSON_VERIFY_MAX_AGE_SECS: i64 = 300;

/// Host-authoritative encrypted-transport gate (R3-05):
/// NEVER trusts spoofable HTTP headers (`X-Forwarded-Proto`, `X-Taomni-Tls-Verified`) or raw IP
/// address ranges (even CGNAT 100.64.0.0/10) without host-verified TLS termination!
/// Permits ONLY loopback peers OR connections accepted by a host-verified TLS listener.
pub(crate) fn require_trusted_transport(s: &Service, remote: SocketAddr) -> Result<(), ApiError> {
    if remote.ip().is_loopback() || s.runtime.is_tls_verified_listener() {
        return Ok(());
    }
    Err("plaintext_transport_denied".into())
}

fn require_capability(
    s: &Service,
    headers: &HeaderMap,
    cap: DeviceCapability,
) -> Result<String, ApiError> {
    let device_id = authenticated(s, headers)?;
    let allowed = s
        .runtime
        .auth
        .lock()
        .map_err(|_| "auth_unavailable")?
        .has_capability(&device_id, cap);
    if !allowed {
        return Err("capability_denied".into());
    }
    Ok(device_id)
}

fn mobile_principal(device_id: &str, role: PrincipalRole) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("mobile:{device_id}"),
        role,
        channel: format!("mobile:{device_id}"),
        device_id: Some(device_id.to_string()),
        run_id: None,
        dispatch_id: None,
        epoch: None,
        audience: "mobile".into(),
        authenticated_at_ms: now_ms(),
    }
}

fn check_generation(s: &Service, expected: Option<&str>) -> Result<(), ApiError> {
    if let Some(exp) = expected {
        let cur = s.core.state().core.orchestration.service().generation();
        if exp != cur {
            return Err("generation_mismatch".into());
        }
    }
    Ok(())
}

pub async fn snapshot(
    State(s): State<Service>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> ApiResult {
    require_trusted_transport(&s, remote)?;
    let device_id = require_capability(&s, &headers, DeviceCapability::Observe)?;
    let auth = s.runtime.auth.lock().map_err(|_| "auth_unavailable")?;
    if !auth.exists(&device_id) || !auth.has_capability(&device_id, DeviceCapability::Observe) {
        return Err("capability_denied".into());
    }
    let service = s.core.state().core.orchestration.service();
    let label = format!("mobile:{device_id}");
    let mut snap = service.subscribe(&label).map_err(|e| e.message_key)?;
    // HTTP snapshots do not retain a Tauri subscription or an unbounded registry entry.
    service.unsubscribe_window(&snap.subscription_id, &label);
    let epoch = auth.handover_epoch(&device_id);
    if let Some(runs) = snap.runs.as_array_mut() {
        for run in runs {
            let visible =
                run["mobileHandover"]["id"]
                    .as_str()
                    .zip(epoch)
                    .is_some_and(|(id, epoch)| {
                        service
                            .with_store(|store| Ok(store.visible_handover(id, &device_id, epoch)))
                            .unwrap_or(false)
                    });
            if !visible {
                run["mobileHandover"] = Value::Null;
            } else if let Some(receipt) = run["mobileHandover"].as_object_mut() {
                receipt.remove("deviceId");
            }
        }
    }
    let caps = auth.capabilities_for(&device_id);
    drop(auth);
    let data_dir = s.core.state().core.orchestration.service().data_dir();
    let roots: Vec<String> = s
        .runtime
        .authorized_workspace_roots(data_dir)
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    Ok(Json(json!({
        "snapshot": snap,
        "deviceCapabilities": caps,
        "authorizedWorkspaceRoots": roots,
        "allowedCloneOrigins": s.runtime.allowed_clone_origins()
    })))
}

#[derive(Deserialize)]
pub struct EventsQuery {
    pub generation: String,
    pub after_seq: Option<String>,
}

pub async fn events(
    State(s): State<Service>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
) -> ApiResult {
    require_trusted_transport(&s, remote)?;
    let device_id = require_capability(&s, &headers, DeviceCapability::Observe)?;
    let auth = s.runtime.auth.lock().map_err(|_| "auth_unavailable")?;
    if !auth.exists(&device_id) || !auth.has_capability(&device_id, DeviceCapability::Observe) {
        return Err("capability_denied".into());
    }
    let req = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: format!("mob-ev-{}", uuid::Uuid::new_v4().simple()),
        command: "events.since".into(),
        params: json!({
            "_deviceEpoch": auth.handover_epoch(&device_id),
            "generation": q.generation,
            "afterSeq": q.after_seq.unwrap_or_else(|| "0".into())
        }),
    };
    let resp = s
        .core
        .state()
        .core
        .orchestration
        .execute(&mobile_principal(&device_id, PrincipalRole::Human), req);
    if !resp.ok {
        return Err(resp
            .error
            .map(|e| e.message_key)
            .unwrap_or_else(|| "events_failed".into())
            .into());
    }
    Ok(Json(resp.result.unwrap_or_else(|| json!({"events": []}))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerBody {
    pub question_id: String,
    pub dispatch_id: String,
    pub revision: String,
    pub body: String,
    #[serde(default)]
    pub expected_generation: Option<String>,
    #[serde(default)]
    pub request_id: Option<String>,
}

pub async fn answer(
    State(s): State<Service>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<AnswerBody>,
) -> ApiResult {
    require_trusted_transport(&s, remote)?;
    let device_id = require_capability(&s, &headers, DeviceCapability::Reply)?;
    let auth = s.runtime.auth.lock().map_err(|_| "auth_unavailable")?;
    if !auth.exists(&device_id) || !auth.has_capability(&device_id, DeviceCapability::Reply) {
        return Err("capability_denied".into());
    }
    check_generation(&s, body.expected_generation.as_deref())?;
    let req = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: body
            .request_id
            .unwrap_or_else(|| format!("mob-ans-{}", uuid::Uuid::new_v4().simple())),
        command: "question.answer".into(),
        params: json!({
            "questionId": body.question_id,
            "dispatchId": body.dispatch_id,
            "revision": body.revision,
            "body": body.body
        }),
    };
    let resp = s
        .core
        .state()
        .core
        .orchestration
        .execute(&mobile_principal(&device_id, PrincipalRole::Human), req);
    if !resp.ok {
        return Err(resp
            .error
            .map(|e| e.message_key)
            .unwrap_or_else(|| "answer_failed".into())
            .into());
    }
    Ok(Json(resp.result.unwrap_or_else(|| json!({"ok": true}))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveBody {
    pub approval_id: String,
    pub expected_revision: i64,
    pub expected_owner_label: String,
    pub preview_hash: String,
    pub decision: String,
    #[serde(default)]
    pub expected_generation: Option<String>,
    #[serde(default)]
    pub expected_target_id: Option<String>,
    #[serde(default)]
    pub cached_offline: bool,
    #[serde(default)]
    pub request_id: Option<String>,
}

pub async fn approve(
    State(s): State<Service>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<ApproveBody>,
) -> ApiResult {
    require_trusted_transport(&s, remote)?;
    if body.cached_offline {
        return Err("offline_approval_rejected".into());
    }
    let device_id = require_capability(&s, &headers, DeviceCapability::Approve)?;
    let auth = s.runtime.auth.lock().map_err(|_| "auth_unavailable")?;
    if !auth.exists(&device_id) || !auth.has_capability(&device_id, DeviceCapability::Approve) {
        return Err("capability_denied".into());
    }
    check_generation(&s, body.expected_generation.as_deref())?;

    let appr_meta: Option<(bool, String)> = s
        .core
        .state()
        .core
        .orchestration
        .service()
        .with_store(|st| {
            use rusqlite::OptionalExtension;
            st.conn
                .query_row(
                    "SELECT person_only, target_id FROM approvals WHERE id = ?1",
                    [&body.approval_id],
                    |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())
        })
        .ok()
        .flatten();
    if let Some((is_person_only, actual_target)) = appr_meta {
        if let Some(ref exp_target) = body.expected_target_id {
            if exp_target != &actual_target {
                return Err("target_mismatch".into());
            }
        }
        if is_person_only {
            if s.core
                .state()
                .core
                .orchestration
                .service()
                .is_vault_locked()
            {
                return Err("person_verification_required".into());
            }
            let verified =
                auth.has_recent_person_verification(&device_id, PERSON_VERIFY_MAX_AGE_SECS);
            if !verified {
                return Err("person_verification_required".into());
            }
        }
    }

    let req = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: body
            .request_id
            .unwrap_or_else(|| format!("mob-appr-{}", uuid::Uuid::new_v4().simple())),
        command: "approval.decide".into(),
        params: json!({
            "approvalId": body.approval_id,
            "expectedRevision": body.expected_revision,
            "expectedOwnerLabel": body.expected_owner_label,
            "previewHash": body.preview_hash,
            "decision": body.decision
        }),
    };
    let resp = s
        .core
        .state()
        .core
        .orchestration
        .execute(&mobile_principal(&device_id, PrincipalRole::Human), req);
    if !resp.ok {
        return Err(resp
            .error
            .map(|e| e.message_key)
            .unwrap_or_else(|| "approval_failed".into())
            .into());
    }
    Ok(Json(resp.result.unwrap_or_else(|| json!({"ok": true}))))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOpBody {
    pub action: String, // "create" | "clone" | "commit" | "handover"
    pub target_dir: String,
    #[serde(default)]
    pub repo_url: Option<String>,
    #[serde(default)]
    pub commit_message: Option<String>,
    #[serde(default)]
    pub expected_head_oid: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub author_name: Option<String>,
    #[serde(default)]
    pub author_email: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub handover_id: Option<String>,
    #[serde(default)]
    pub expected_generation: Option<String>,
    #[serde(default)]
    pub proxy_url: Option<String>,
}

pub async fn workspace_op(
    State(s): State<Service>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceOpBody>,
) -> ApiResult {
    require_trusted_transport(&s, remote)?;
    let device_id = require_capability(&s, &headers, DeviceCapability::Operate)?;
    check_generation(&s, body.expected_generation.as_deref())?;
    let data_dir = s.core.state().core.orchestration.service().data_dir();
    let authorized_roots = s.runtime.authorized_workspace_roots(data_dir);
    let target = resolve_authorized_workspace_target(&body.target_dir, &authorized_roots)?;

    if matches!(body.action.as_str(), "commit" | "inspect") {
        let top = WorktreeManager::run_safe_git(&target, &["rev-parse", "--show-toplevel"])
            .map_err(|_| "workspace_not_repository")?;
        if std::fs::canonicalize(top).map_err(|_| "path_denied")? != target {
            return Err("workspace_not_repository".into());
        }
    }
    match body.action.as_str() {
        "inspect" => {
            let oid = WorktreeManager::run_safe_git(&target, &["rev-parse", "--verify", "HEAD"])
                .or_else(|_| {
                    let branch = WorktreeManager::run_safe_git(&target, &["symbolic-ref", "HEAD"])
                        .map_err(|_| "git_head_unavailable")?;
                    let refs = WorktreeManager::run_safe_git(
                        &target,
                        &["for-each-ref", "--format=%(refname)"],
                    )
                    .map_err(|_| "git_head_unavailable")?;
                    if refs.lines().any(|s| s == branch) {
                        return Err("git_head_unavailable");
                    }
                    Ok("UNBORN".to_owned())
                })
                .map_err(|_: &str| "git_head_unavailable")?;
            Ok(Json(
                json!({"action":"inspect","targetDir":target,"headOid":oid}),
            ))
        }
        "create" => {
            if target.exists() {
                return Err("workspace_already_exists".into());
            }
            let parent = target.parent().ok_or("path_denied")?;
            std::fs::create_dir_all(parent).map_err(|_| "workspace_create_failed")?;
            let tmp = tempfile::Builder::new()
                .prefix(".taomni-create-")
                .tempdir_in(parent)
                .map_err(|_| "workspace_create_failed")?;
            let staged = tmp.path().join("repo");
            std::fs::create_dir_all(&staged).map_err(|_| "workspace_create_failed")?;
            WorktreeManager::run_safe_git(&staged, &["init", "-q", "-b", "main"])
                .map_err(|_| "git_init_failed")?;
            std::fs::rename(&staged, &target).map_err(|_| "workspace_create_failed")?;
            Ok(Json(json!({
                "action": "create",
                "targetDir": target,
                "setupScriptsExecuted": false
            })))
        }
        "clone" => {
            if body.proxy_url.is_some() {
                // R3-04: Never honor client-supplied proxy URLs; clone uses host proxy policy only!
                return Err("client_proxy_denied".into());
            }
            if target.exists() {
                return Err("workspace_already_exists".into());
            }
            let raw_url = body.repo_url.as_deref().ok_or("missing_repo_url")?;
            let allowed_origins = s.runtime.allowed_clone_origins();
            let safe_url = validate_clone_source(raw_url, &authorized_roots, &allowed_origins)?;
            let host_proxy = resolve_host_clone_proxy(&s)?;
            let parent = target.parent().ok_or("path_denied")?;
            std::fs::create_dir_all(parent).map_err(|_| "workspace_create_failed")?;
            let tmp = tempfile::Builder::new()
                .prefix(".taomni-clone-")
                .tempdir_in(parent)
                .map_err(|_| "workspace_create_failed")?;
            let staged = tmp.path().join("repo");

            let mut cmd = std::process::Command::new("git");
            cmd.env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args([
                    "-c",
                    "core.hooksPath=/dev/null",
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "submodule.recurse=false",
                    "clone",
                    "--quiet",
                    "--",
                    &safe_url,
                    &staged.to_string_lossy(),
                ]);
            if let Some(ref p) = host_proxy {
                cmd.env("HTTPS_PROXY", p).env("HTTP_PROXY", p);
            }
            let status = cmd.status().map_err(|_| "git_clone_failed")?;
            if !status.success() {
                return Err("git_clone_failed".into());
            }
            if target.exists() {
                return Err("workspace_already_exists".into());
            }
            std::fs::rename(&staged, &target).map_err(|_| "git_clone_failed")?;
            Ok(Json(json!({
                "action": "clone",
                "targetDir": target,
                "setupScriptsExecuted": false,
                "hostProxyUsed": host_proxy.is_some()
            })))
        }
        "commit" => {
            let msg = body
                .commit_message
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .ok_or("missing_commit_message")?;
            let expected_head = body
                .expected_head_oid
                .as_deref()
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .ok_or("head_mismatch")?;
            let author_name = body
                .author_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("missing_commit_author")?;
            let author_email = body
                .author_email
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("missing_commit_author")?;
            let verified_files = validate_commit_files(&target, &body.files)?;
            let (head, committed_files) = isolated_literal_commit(
                &target,
                expected_head,
                &verified_files,
                msg,
                author_name,
                author_email,
            )?;
            Ok(Json(json!({
                "action": "commit",
                "headOid": head,
                "committedFiles": committed_files,
                "authorName": author_name,
                "authorEmail": author_email
            })))
        }
        "handover" | "handover_accept" | "handover_reject" => {
            let auth = s.runtime.auth.lock().map_err(|_| "auth_unavailable")?;
            if !auth.exists(&device_id)
                || !auth.has_capability(&device_id, DeviceCapability::Observe)
                || !auth.has_capability(&device_id, DeviceCapability::Operate)
            {
                return Err("capability_denied".into());
            }
            let service = s.core.state().core.orchestration.service().clone();
            if body.expected_generation.as_deref() != Some(service.generation()) {
                return Err("generation_mismatch".into());
            }
            let run_id = body
                .run_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .ok_or("missing_run_id")?;
            if !target.is_dir() {
                return Err("workspace_not_found".into());
            }
            let epoch = auth.handover_epoch(&device_id).ok_or("capability_denied")?;
            if body.action != "handover" {
                let id = body.handover_id.as_deref().ok_or("missing_handover_id")?;
                let path = target.to_str().ok_or("path_denied")?;
                let decision = if body.action == "handover_accept" {
                    "accepted"
                } else {
                    "rejected"
                };
                let receipt = service
                    .commit(|store| {
                        store.decide_phone_handover(
                            &device_id,
                            epoch,
                            run_id,
                            id,
                            path,
                            decision,
                            now_ms(),
                        )
                    })
                    .map_err(|_| "handover_target_conflict")?;
                return Ok(Json(receipt));
            }
            let request_id = service
                .commit(|store| {
                    store.request_mobile_handover(&device_id, epoch, run_id, &target, now_ms())
                })
                .map_err(|_| "handover_target_conflict")?;
            // Only a refresh hint belongs in the shared WebSocket replay buffer.
            // The device-specific receipt comes from the authenticated snapshot.
            s.runtime
                .events
                .publish(json!({"type":"orchestration_refresh"}));
            Ok(Json(json!({
                "action": "handover",
                "target": "desktop",
                "id":request_id,
                "runId": run_id,
                "targetDir": target
            })))
        }
        _ => Err("unsupported_workspace_action".into()),
    }
}

/// Real inbound HTTP webhook handler authenticating raw request bytes via HMAC-SHA256,
/// enforcing freshness & persistent `webhook_deliveries` dedupe, and rejecting scope overrides (CR-12).
pub async fn webhook_ingress(
    State(s): State<Service>,
    Path(trigger_id): Path<String>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> ApiResult {
    let delivery_id = headers
        .get("x-taomni-delivery")
        .or_else(|| headers.get("x-github-delivery"))
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.trim().is_empty())
        .ok_or("missing_delivery_id")?
        .to_string();
    let signature = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .ok_or("unauthorized")?;
    let ts_sec: i64 = headers
        .get("x-taomni-timestamp")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<i64>().ok())
        .ok_or("unauthorized")?;

    let svc = s.core.state().core.orchestration.service();
    let secret_ref: String = svc
        .with_store(|st| {
            let cfg_raw: String = st
                .conn
                .query_row(
                    "SELECT config_json FROM automation_triggers WHERE id = ?1 AND kind = 'webhook' AND enabled = 1",
                    [&trigger_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let cfg: Value = serde_json::from_str(&cfg_raw).unwrap_or_default();
            cfg.get("secretRef")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .ok_or_else(|| "missing_webhook_secret".to_string())
        })
        .map_err(|_| "unauthorized")?;

    let now = now_ms();
    let epoch = svc.vault_epoch();
    let secret = s
        .core
        .state()
        .core
        .vault
        .resolve_for_kind(&secret_ref, "orchestration-webhook")
        .map_err(|_| "unauthorized")?
        .filter(|key| !key.is_empty())
        .ok_or("unauthorized")?;
    if (now / 1000).abs_diff(ts_sec) > WEBHOOK_FRESHNESS_WINDOW_SECS as u64 {
        return Err("unauthorized".into());
    }
    verify_webhook_hmac_sha256(secret.as_bytes(), raw_body.as_ref(), signature)
        .map_err(|_| "unauthorized")?;

    let outcome = svc
        .commit(|st| {
            let bound: bool = st
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM automation_triggers WHERE id=?1 AND kind='webhook'
                AND enabled=1 AND json_extract(config_json,'$.secretRef')=?2)",
                    rusqlite::params![trigger_id, secret_ref],
                    |r| r.get(0),
                )
                .map_err(|e| {
                    crate::orchestration::scheduler::store_err("verify webhook binding", e)
                })?;
            if !bound || svc.vault_epoch() != epoch || svc.is_vault_locked() {
                return Err(crate::orchestration::contract::OrchestrationError::new(
                    crate::orchestration::contract::ErrorCode::Unauthorized,
                    false,
                    "unauthorized",
                ));
            }
            let cond = st.evaluate_trigger_host_conditions(&trigger_id, false)?;
            st.ingest_webhook_delivery(
                &trigger_id,
                &delivery_id,
                secret.as_bytes(),
                raw_body.as_ref(),
                signature,
                ts_sec,
                cond.credentials_ok,
                cond.budget_ok,
                now,
            )
        })
        .map_err(|e| e.message_key)?;
    Ok(Json(
        json!({ "triggerId": trigger_id, "deliveryId": delivery_id, "outcome": outcome }),
    ))
}

#[cfg(test)]
#[path = "orchestration_routes_tests.rs"]
mod tests;
