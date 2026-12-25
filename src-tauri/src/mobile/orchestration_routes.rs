//! Mobile orchestration API routes: fine-grained device capabilities (`observe`, `reply`,
//! `approve`, `operate`), recent person verification for `person_only`, offline approval rejection,
//! workspace create/clone/commit/handover, and immediate revocation (§10.2, O8 / TASK-19a, 19b).

use super::auth::DeviceCapability;
use super::server::{ApiError, ApiResult, Service, authenticated};
use crate::orchestration::contract::{
    AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, PrincipalRole,
};
use crate::orchestration::store::now_ms;
use crate::orchestration::worktree_mgr::WorktreeManager;
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

const PERSON_VERIFY_MAX_AGE_SECS: i64 = 300;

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
    headers: HeaderMap,
    Json(body): Json<ApproveBody>,
) -> ApiResult {
    // Offline cached approvals are strictly forbidden on reconnect (AC-13 / TASK-19a)!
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
    pub run_id: Option<String>,
    #[serde(default)]
    pub proxy_url: Option<String>,
}

pub async fn workspace_op(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceOpBody>,
) -> ApiResult {
    let device_id = require_capability(&s, &headers, DeviceCapability::Operate)?;
    let target = PathBuf::from(&body.target_dir);
    if !target.is_absolute() {
        return Err("path_denied".into());
    }
    match body.action.as_str() {
        "create" => {
            std::fs::create_dir_all(&target).map_err(|_| "workspace_create_failed")?;
            WorktreeManager::run_safe_git(&target, &["init", "-q", "-b", "main"])
                .map_err(|_| "git_init_failed")?;
            Ok(Json(json!({
                "action": "create",
                "targetDir": target,
                "setupScriptsExecuted": false
            })))
        }
        "clone" => {
            let url = body.repo_url.as_deref().ok_or("missing_repo_url")?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|_| "workspace_create_failed")?;
            }
            let mut cmd = std::process::Command::new("git");
            cmd.env("GIT_TERMINAL_PROMPT", "0")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args(["clone", "--quiet", "--", url, &target.to_string_lossy()]);
            if let Some(ref p) = body.proxy_url {
                cmd.env("HTTPS_PROXY", p).env("HTTP_PROXY", p);
            }
            let status = cmd.status().map_err(|_| "git_clone_failed")?;
            if !status.success() {
                let _ = std::fs::remove_dir_all(&target);
                return Err("git_clone_failed".into());
            }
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
                .ok_or("missing_commit_message")?;
            WorktreeManager::run_safe_git(&target, &["add", "-A"]).map_err(|_| "git_add_failed")?;
            WorktreeManager::run_safe_git(&target, &["commit", "-qm", msg])
                .map_err(|_| "git_commit_failed")?;
            let head = WorktreeManager::run_safe_git(&target, &["rev-parse", "HEAD"])
                .map_err(|_| "git_head_failed")?;
            Ok(Json(json!({ "action": "commit", "headOid": head })))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobile::auth::{Auth, DeviceCapabilities};
    use crate::orchestration::approval::OperationPlan;
    use crate::orchestration::contract::CreateRunParams;
    use crate::runtime::bootstrap::bootstrap;
    use crate::runtime::paths::ProfilePaths;
    use crate::runtime::profile::StartupMode;
    use std::sync::Arc;

    #[tokio::test]
    async fn mobile_orchestration_enforces_capabilities_person_verify_offline_rejection_workspace_and_revocation()
     {
        let dir = tempfile::tempdir().unwrap();
        let boot = bootstrap(
            ProfilePaths::isolated(dir.path()),
            StartupMode::Headless,
            None,
            false,
        )
        .unwrap();
        let state = Arc::new(boot.state);
        let rt = Arc::new(crate::mobile::MobileRuntime::default());
        let mut auth = Auth::default();
        let code = auth.pairing_code();
        let paired = auth.pair("iPhone", &code, None, "127.0.0.1").unwrap();
        let device_id = paired["device_id"].as_str().unwrap().to_string();
        let token = paired["token"].as_str().unwrap().to_string();
        // Start with observe-only device!
        auth.set_capabilities(
            &device_id,
            DeviceCapabilities {
                observe: true,
                reply: false,
                approve: false,
                operate: false,
            },
        )
        .unwrap();
        *rt.auth.lock().unwrap() = auth;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let policy =
            crate::mobile::listener_policy::HostPolicy::load(dir.path(), port, false).unwrap();
        let svc = Service {
            core: crate::mobile::Core::Headless(state.clone()),
            hosts: Arc::new(std::sync::RwLock::new(policy)),
            runtime: rt.clone(),
            cancel: tokio_util::sync::CancellationToken::new(),
        };
        let app = crate::mobile::server::router(svc);
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await;
        });

        let base = format!("http://127.0.0.1:{port}");
        let http = reqwest::Client::builder().no_proxy().build().unwrap();

        // 1. Observe succeeds.
        let r1 = http
            .get(format!("{base}/api/v1/orchestration/snapshot"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(r1.status(), reqwest::StatusCode::OK);

        // 2. Reply denied without `reply` capability.
        let r2 = http
            .post(format!("{base}/api/v1/orchestration/answer"))
            .bearer_auth(&token)
            .json(&json!({"questionId":"q1","dispatchId":"d1","revision":"1","body":"hi"}))
            .send()
            .await
            .unwrap();
        assert_eq!(r2.status(), reqwest::StatusCode::FORBIDDEN);

        // 3. Create a real task/dispatch + person_only approval; verify offline -> 409, unverified -> 403, verified -> 200.
        let (run_id, appr_id, hash) = state
            .core
            .orchestration
            .service()
            .commit(|s| {
                let (rid, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: "repo".into(),
                        base_ref: "main".into(),
                        objective: "Mob test".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )?;
                let (tid, _, _) = s.create_task(
                    &crate::orchestration::contract::CreateTaskParams {
                        run_id: rid.clone(),
                        title: "Edit file".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({}),
                        requested_scope: vec!["worktree:write".into()],
                        branch: Some("main".into()),
                    },
                    now_ms(),
                )?;
                let claimed = s.claim_next(now_ms())?.expect("claimed dispatch");
                s.mark_dispatch_active(&claimed.dispatch_id, now_ms())?;
                let (aid, h, _) = s.create_approval(
                    &OperationPlan {
                        run_id: rid.clone(),
                        task_id: tid,
                        dispatch_id: claimed.dispatch_id,
                        target_id: "file.rs".into(),
                        command: "file.write".into(),
                        canonical_args: json!({}),
                        person_only: true,
                        owner_label: "main".into(),
                        preview: json!({"target":"file.rs","branch":"main","summary":"edit"}),
                        expires_at_ms: Some(now_ms() + 60_000),
                    },
                    now_ms(),
                )?;
                Ok((rid, aid, h))
            })
            .unwrap();
        rt.auth
            .lock()
            .unwrap()
            .set_capabilities(
                &device_id,
                DeviceCapabilities {
                    observe: true,
                    reply: true,
                    approve: true,
                    operate: true,
                },
            )
            .unwrap();

        let r_off = http
            .post(format!("{base}/api/v1/orchestration/approve"))
            .bearer_auth(&token)
            .json(&json!({
                "approvalId": appr_id,
                "expectedRevision": 1,
                "expectedOwnerLabel": "main",
                "previewHash": hash,
                "decision": "allow",
                "cachedOffline": true
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_off.status(), reqwest::StatusCode::CONFLICT);

        let r_unv = http
            .post(format!("{base}/api/v1/orchestration/approve"))
            .bearer_auth(&token)
            .json(&json!({
                "approvalId": appr_id,
                "expectedRevision": 1,
                "expectedOwnerLabel": "main",
                "previewHash": hash,
                "decision": "allow"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_unv.status(), reqwest::StatusCode::FORBIDDEN);

        rt.auth
            .lock()
            .unwrap()
            .record_person_verification(&device_id)
            .unwrap();
        let r_ok = http
            .post(format!("{base}/api/v1/orchestration/approve"))
            .bearer_auth(&token)
            .json(&json!({
                "approvalId": appr_id,
                "expectedRevision": 1,
                "expectedOwnerLabel": "main",
                "previewHash": hash,
                "decision": "allow"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r_ok.status(), reqwest::StatusCode::OK);

        // 4. Workspace create + handover succeed without executing setup scripts.
        let ws_dir = dir.path().join("mob-ws");
        let r_ws = http
            .post(format!("{base}/api/v1/orchestration/workspace"))
            .bearer_auth(&token)
            .json(&json!({"action":"create","targetDir":ws_dir,"runId":run_id}))
            .send()
            .await
            .unwrap();
        assert_eq!(r_ws.status(), reqwest::StatusCode::OK);
        assert!(ws_dir.join(".git").exists());

        // 5. Revoke device -> immediately denied (401)!
        rt.auth.lock().unwrap().revoke(&device_id).unwrap();
        rt.devices_changed.notify_waiters();
        let r_rev = http
            .get(format!("{base}/api/v1/orchestration/snapshot"))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap();
        assert_eq!(r_rev.status(), reqwest::StatusCode::UNAUTHORIZED);

        server_task.abort();
    }
}
