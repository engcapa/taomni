//! Mobile orchestration API routes: fine-grained device capabilities (`observe`, `reply`,
//! `approve`, `operate`), recent person verification for `person_only`, plaintext-transport guard,
//! offline approval rejection, authorized-root atomic workspace create/clone/commit/handover,
//! immediate revocation, and raw-byte HMAC webhook ingress (CR-01, CR-12, CR-14 / TASK-19, 21b).

use super::auth::DeviceCapability;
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
use std::net::{IpAddr, SocketAddr};
use std::path::{Component, Path as StdPath, PathBuf};

const PERSON_VERIFY_MAX_AGE_SECS: i64 = 300;

fn is_tailscale_cgnat(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            a == 100 && (64..=127).contains(&b)
        }
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            segs[0] == 0xfd7a && segs[1] == 0x115c && segs[2] == 0xa1e0
        }
    }
}

/// Reject plaintext non-loopback/non-Tailscale transport on sensitive approvals and workspace mutations (CR-14).
fn require_trusted_transport(remote: SocketAddr, headers: &HeaderMap) -> Result<(), ApiError> {
    if remote.ip().is_loopback() || is_tailscale_cgnat(remote.ip()) {
        return Ok(());
    }
    if headers
        .get("x-taomni-tls-verified")
        .and_then(|v| v.to_str().ok())
        == Some("1")
    {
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

/// Resolve `raw_target` strictly inside one of the host-authorized workspace roots (CR-01).
/// Rejects relative paths, `..`, symlink escapes, and the root directory itself.
fn resolve_authorized_workspace_target(
    raw_target: &str,
    authorized_roots: &[PathBuf],
) -> Result<PathBuf, ApiError> {
    if authorized_roots.is_empty() {
        return Err("path_denied".into());
    }
    let target = PathBuf::from(raw_target);
    if !target.is_absolute()
        || target
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("path_denied".into());
    }
    // Walk up to deepest existing ancestor so we can canonicalize symlinks before target exists.
    let mut existing = target.clone();
    let mut tail = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(ToOwned::to_owned) else {
            return Err("path_denied".into());
        };
        tail.push(name);
        let Some(parent) = existing.parent() else {
            return Err("path_denied".into());
        };
        existing = parent.to_path_buf();
    }
    let canon_existing = std::fs::canonicalize(&existing).map_err(|_| "path_denied")?;
    let mut resolved = canon_existing;
    for part in tail.into_iter().rev() {
        resolved.push(part);
    }

    for root in authorized_roots {
        let _ = std::fs::create_dir_all(root);
        let Ok(canon_root) = std::fs::canonicalize(root) else {
            continue;
        };
        if resolved.starts_with(&canon_root) && resolved != canon_root {
            return Ok(resolved);
        }
    }
    Err("path_denied".into())
}

/// Validate clone source URL against explicit allowlist (CR-01):
/// `https://`, `ssh://`, `git@...`, or local repo strictly inside authorized workspace roots.
fn validate_clone_source(url: &str, authorized_roots: &[PathBuf]) -> Result<String, ApiError> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains('\0') {
        return Err("repo_source_denied".into());
    }
    if trimmed.starts_with("https://")
        || trimmed.starts_with("ssh://")
        || (trimmed.starts_with("git@") && trimmed.contains(':'))
    {
        return Ok(trimmed.to_string());
    }
    // Local repo source: strip optional `file://`, then strictly verify it sits inside an authorized root.
    let local_raw = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let local_path = StdPath::new(local_raw);
    if !local_path.is_absolute() {
        return Err("repo_source_denied".into());
    }
    let canon = std::fs::canonicalize(local_path).map_err(|_| "repo_source_denied")?;
    for root in authorized_roots {
        if let Ok(canon_root) = std::fs::canonicalize(root) {
            if canon.starts_with(&canon_root) {
                return Ok(canon.to_string_lossy().into_owned());
            }
        }
    }
    Err("repo_source_denied".into())
}

/// Validate explicit relative file paths to stage on commit (CR-01: never blind `git add -A`).
fn validate_commit_files(repo_root: &StdPath, files: &[String]) -> Result<Vec<String>, ApiError> {
    if files.is_empty() {
        return Err("missing_commit_files".into());
    }
    let canon_repo = std::fs::canonicalize(repo_root).map_err(|_| "path_denied")?;
    let mut verified = Vec::with_capacity(files.len());
    for raw in files {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            return Err("path_denied".into());
        }
        let rel = StdPath::new(trimmed);
        if rel.is_absolute() {
            return Err("path_denied".into());
        }
        for comp in rel.components() {
            match comp {
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err("path_denied".into());
                }
                Component::Normal(name) if name == ".git" => return Err("path_denied".into()),
                _ => {}
            }
        }
        let full = canon_repo.join(rel);
        if full.exists() {
            let canon_file = std::fs::canonicalize(&full).map_err(|_| "path_denied")?;
            if !canon_file.starts_with(&canon_repo) {
                return Err("path_denied".into());
            }
        }
        verified.push(trimmed.to_string());
    }
    Ok(verified)
}

pub async fn snapshot(State(s): State<Service>, headers: HeaderMap) -> ApiResult {
    let device_id = require_capability(&s, &headers, DeviceCapability::Observe)?;
    let snap = s
        .core
        .state()
        .core
        .orchestration
        .subscribe(format!("mobile:{device_id}"))
        .map_err(|e| e.message_key)?;
    let caps = s
        .runtime
        .auth
        .lock()
        .ok()
        .and_then(|a| a.capabilities_for(&device_id));
    Ok(Json(json!({
        "snapshot": snap,
        "deviceCapabilities": caps
    })))
}

#[derive(Deserialize)]
pub struct EventsQuery {
    pub generation: String,
    pub after_seq: Option<String>,
}

pub async fn events(
    State(s): State<Service>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
) -> ApiResult {
    let device_id = require_capability(&s, &headers, DeviceCapability::Observe)?;
    let req = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: format!("mob-ev-{}", uuid::Uuid::new_v4().simple()),
        command: "events.since".into(),
        params: json!({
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
    pub request_id: Option<String>,
}

pub async fn answer(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(body): Json<AnswerBody>,
) -> ApiResult {
    let device_id = require_capability(&s, &headers, DeviceCapability::Reply)?;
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
    require_trusted_transport(remote, &headers)?;
    // Offline cached approvals are strictly forbidden on reconnect (AC-13 / TASK-19a).
    if body.cached_offline {
        return Err("offline_approval_rejected".into());
    }
    let device_id = require_capability(&s, &headers, DeviceCapability::Approve)?;
    let is_person_only: bool = s
        .core
        .state()
        .core
        .orchestration
        .service()
        .with_store(|st| {
            st.conn
                .query_row(
                    "SELECT person_only FROM approvals WHERE id = ?1",
                    [&body.approval_id],
                    |r| r.get::<_, i64>(0).map(|v| v != 0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap_or(false);
    if is_person_only {
        let verified = s
            .runtime
            .auth
            .lock()
            .map_err(|_| "auth_unavailable")?
            .has_recent_person_verification(&device_id, PERSON_VERIFY_MAX_AGE_SECS);
        if !verified {
            return Err("person_verification_required".into());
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
    pub proxy_url: Option<String>,
}

pub async fn workspace_op(
    State(s): State<Service>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceOpBody>,
) -> ApiResult {
    require_trusted_transport(remote, &headers)?;
    let device_id = require_capability(&s, &headers, DeviceCapability::Operate)?;
    let data_dir = s.core.state().core.orchestration.service().data_dir();
    let authorized_roots = s.runtime.authorized_workspace_roots(data_dir);
    let target = resolve_authorized_workspace_target(&body.target_dir, &authorized_roots)?;

    match body.action.as_str() {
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
            if target.exists() {
                // Never delete or overwrite an existing workspace directory (CR-01)!
                return Err("workspace_already_exists".into());
            }
            let raw_url = body.repo_url.as_deref().ok_or("missing_repo_url")?;
            let safe_url = validate_clone_source(raw_url, &authorized_roots)?;
            let parent = target.parent().ok_or("path_denied")?;
            std::fs::create_dir_all(parent).map_err(|_| "workspace_create_failed")?;
            let tmp = tempfile::Builder::new()
                .prefix(".taomni-clone-")
                .tempdir_in(parent)
                .map_err(|_| "workspace_create_failed")?;
            let staged = tmp.path().join("repo");

            let mut cmd = std::process::Command::new("git");
            cmd.env("GIT_TERMINAL_PROMPT", "0")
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
            if let Some(ref p) = body.proxy_url {
                cmd.env("HTTPS_PROXY", p).env("HTTP_PROXY", p);
            }
            let status = cmd.status().map_err(|_| "git_clone_failed")?;
            if !status.success() {
                // Temp dir drops automatically; existing files outside tmp are untouched (CR-01).
                return Err("git_clone_failed".into());
            }
            if target.exists() {
                return Err("workspace_already_exists".into());
            }
            std::fs::rename(&staged, &target).map_err(|_| "git_clone_failed")?;
            Ok(Json(json!({
                "action": "clone",
                "targetDir": target,
                "setupScriptsExecuted": false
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
            let current_head = WorktreeManager::run_safe_git(&target, &["rev-parse", "HEAD"])
                .unwrap_or_else(|_| "UNBORN".into());
            if current_head != expected_head {
                return Err("head_mismatch".into());
            }
            let verified_files = validate_commit_files(&target, &body.files)?;
            let mut add_args: Vec<&str> = vec!["add", "--"];
            for f in &verified_files {
                add_args.push(f.as_str());
            }
            WorktreeManager::run_safe_git(&target, &add_args).map_err(|_| "git_add_failed")?;
            let name_cfg = format!("user.name={author_name}");
            let email_cfg = format!("user.email={author_email}");
            WorktreeManager::run_safe_git(
                &target,
                &["-c", &name_cfg, "-c", &email_cfg, "commit", "-qm", msg],
            )
            .map_err(|_| "git_commit_failed")?;
            let head = WorktreeManager::run_safe_git(&target, &["rev-parse", "HEAD"])
                .map_err(|_| "git_head_failed")?;
            Ok(Json(json!({
                "action": "commit",
                "headOid": head,
                "committedFiles": verified_files,
                "authorName": author_name,
                "authorEmail": author_email
            })))
        }
        "handover" => {
            let run_id = body.run_id.as_deref().unwrap_or("handover");
            s.runtime.events.publish(json!({
                "type": "orchestration_handover",
                "deviceId": device_id,
                "runId": run_id,
                "targetDir": target
            }));
            Ok(Json(json!({
                "action": "handover",
                "target": "desktop",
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
    let secret: String = svc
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
            cfg.get("secret")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .ok_or_else(|| "missing_webhook_secret".to_string())
        })
        .map_err(|_| "unauthorized")?;

    let now = now_ms();
    if ((now / 1000) - ts_sec).abs() > WEBHOOK_FRESHNESS_WINDOW_SECS {
        return Err("unauthorized".into());
    }
    verify_webhook_hmac_sha256(secret.as_bytes(), raw_body.as_ref(), signature)
        .map_err(|_| "unauthorized")?;

    let vault_locked = svc.is_vault_locked();
    let outcome = svc
        .commit(|st| {
            let cond = st.evaluate_trigger_host_conditions(&trigger_id, vault_locked)?;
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
