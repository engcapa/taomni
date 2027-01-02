//! Authenticate before queueing and revalidate the same pairing at execution.
use super::*;
use crate::mobile::{orchestration_clone, orchestration_commit};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOpBody {
    pub action: String,
    pub target_dir: String,
    #[serde(default)]
    pub repo_url: Option<String>,
    #[serde(default)]
    pub commit_message: Option<String>,
    #[serde(default)]
    pub expected_head_oid: Option<String>,
    pub expected_branch_ref: Option<String>,
    pub expected_worktree_id: Option<String>,
    pub candidate_head_oid: Option<String>,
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
    #[serde(default)]
    pub operation_id: Option<String>,
}

fn workspace_target(s: &Service, raw: &str) -> Result<PathBuf, ApiError> {
    let data_dir = s.core.state().core.orchestration.service().data_dir();
    let roots = s.runtime.authorized_workspace_roots(data_dir);
    resolve_authorized_workspace_target(raw, &roots)
}

fn recheck_workspace(
    s: &Service,
    body: &WorkspaceOpBody,
    auth: &Auth,
    device: &str,
    epoch: i64,
    target: &StdPath,
) -> Result<(), ApiError> {
    check_generation(s, body.expected_generation.as_deref())?;
    if auth.handover_epoch(device) != Some(epoch) {
        return Err("capability_denied".into());
    }
    if workspace_target(s, &body.target_dir)? != target {
        return Err("path_denied".into());
    }
    Ok(())
}

fn publish_workspace(
    staged: &StdPath,
    target: &StdPath,
    error: &'static str,
) -> Result<(), ApiError> {
    // A conflicting empty directory must NOT be replaced either.
    crate::filebrowser::local_ops::rename_no_replace(staged, target).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists || target.symlink_metadata().is_ok() {
            "workspace_already_exists".into()
        } else {
            error.into()
        }
    })
}

pub async fn workspace_op(
    State(s): State<Service>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<WorkspaceOpBody>,
) -> ApiResult {
    require_trusted_transport(&s, remote)?;
    let admission = capture_workspace(&s, &headers, &body)?;
    tokio::task::spawn_blocking(move || workspace_op_blocking(s, headers, body, admission))
        .await
        .map_err(|_| "workspace_outcome_unresolved")?
}

pub(in crate::mobile) struct Admission {
    device: String,
    epoch: i64,
    vault_epoch: u64,
}
pub(in crate::mobile) fn capture_workspace(
    s: &Service,
    headers: &HeaderMap,
    body: &WorkspaceOpBody,
) -> Result<Admission, ApiError> {
    let core = s.core.state().core.orchestration.service();
    let request_vault_epoch = if matches!(
        body.action.as_str(),
        "inspect" | "clone_status" | "clone_cancel" | "commit_status" | "commit_cancel"
    ) {
        core.vault_epoch()
    } else {
        core.capture_request_epoch("mobile.workspace.mutate")
            .map_err(|e| e.message_key)?
    };
    let (auth, device) = lock_capability(s, headers, DeviceCapability::Operate)?;
    let epoch = auth.handover_epoch(&device).ok_or("capability_denied")?;
    check_generation(s, body.expected_generation.as_deref())?;
    Ok(Admission {
        device,
        epoch,
        vault_epoch: request_vault_epoch,
    })
}

pub(in crate::mobile) fn workspace_op_blocking(
    s: Service,
    headers: HeaderMap,
    body: WorkspaceOpBody,
    admission: Admission,
) -> ApiResult {
    let (auth, device_id) = lock_capability(&s, &headers, DeviceCapability::Operate)?;
    let epoch = auth.handover_epoch(&device_id).ok_or("capability_denied")?;
    if device_id != admission.device || epoch != admission.epoch {
        return Err("workspace_authority_changed".into());
    }
    let request_vault_epoch = admission.vault_epoch;
    check_generation(&s, body.expected_generation.as_deref())?;
    let data_dir = s.core.state().core.orchestration.service().data_dir();
    let authorized_roots = s.runtime.authorized_workspace_roots(data_dir);
    let target = resolve_authorized_workspace_target(&body.target_dir, &authorized_roots)?;

    let mut response = match body.action.as_str() {
        "inspect" => {
            drop(auth);
            let baseline = WorkspaceMutation::inspect(
                &s,
                device_id,
                epoch,
                body.expected_generation
                    .as_deref()
                    .ok_or("generation_mismatch")?,
                target.clone(),
            )?;
            Ok(Json(
                json!({"action":"inspect","targetDir":body.target_dir,"headOid":baseline.head_oid,"branchRef":baseline.branch_ref,"worktreeId":baseline.worktree_id}),
            ))
        }
        "create" => {
            drop(auth);
            let gate = WorkspaceMutation::begin(
                &s,
                device_id,
                epoch,
                request_vault_epoch,
                body.expected_generation
                    .as_deref()
                    .ok_or("generation_mismatch")?,
                target.clone(),
            )?;
            if target.exists() {
                return Err("workspace_already_exists".into());
            }
            let parent = target.parent().ok_or("path_denied")?;
            let tmp = gate.with_live(|| {
                std::fs::create_dir_all(parent).map_err(|_| "workspace_create_failed")?;
                tempfile::Builder::new()
                    .prefix(".taomni-create-")
                    .tempdir_in(parent)
                    .map_err(|_| "workspace_create_failed".into())
            })?;
            let staged = tmp.path().join("repo");
            std::fs::create_dir_all(&staged).map_err(|_| "workspace_create_failed")?;
            run_git_env(&gate, &staged, &[], &["init", "-q", "-b", "main"])?;
            gate.with_live(|| publish_workspace(&staged, &target, "workspace_create_failed"))?;
            Ok(Json(json!({
                "action": "create",
                "targetDir": target,
                "setupScriptsExecuted": false
            })))
        }
        "clone" => {
            if body.proxy_url.is_some() {
                return Err("client_proxy_denied".into());
            }
            // Preserve the old client's no-overwrite conflict; managed
            // requests may instead be replaying their exact prior receipt.
            if body.operation_id.is_none() && target.symlink_metadata().is_ok() {
                return Err("workspace_already_exists".into());
            }
            let raw_url = body.repo_url.as_deref().ok_or("missing_repo_url")?;
            let source = validate_clone_source(
                raw_url,
                &authorized_roots,
                &s.runtime.allowed_clone_origins(),
            )?;
            let proxy = resolve_host_clone_proxy(&s)?;
            recheck_workspace(&s, &body, &auth, &device_id, epoch, &target)?;
            let generation = body
                .expected_generation
                .as_deref()
                .ok_or("generation_mismatch")?;
            drop(auth);
            orchestration_clone::start(
                &s,
                device_id,
                epoch,
                request_vault_epoch,
                generation,
                target,
                source,
                proxy,
                body.operation_id.as_deref(),
            )
            .map(Json)
        }
        "clone_status" | "clone_cancel" => {
            recheck_workspace(&s, &body, &auth, &device_id, epoch, &target)?;
            orchestration_clone::status(
                &s,
                &device_id,
                epoch,
                &target,
                body.operation_id.as_deref(),
                body.action == "clone_cancel",
            )
            .map(Json)
        }
        "commit" => {
            let required = |value: Option<&str>, message: &'static str| {
                value
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .ok_or(message)
            };
            let intent = orchestration_commit::Intent {
                expected_head: required(body.expected_head_oid.as_deref(), "head_mismatch")?,
                files: validate_commit_files(&target, &body.files)?,
                expected_branch: required(
                    body.expected_branch_ref.as_deref(),
                    "commit_client_upgrade_required",
                )?,
                expected_worktree: required(
                    body.expected_worktree_id.as_deref(),
                    "commit_client_upgrade_required",
                )?,
                message: required(body.commit_message.as_deref(), "missing_commit_message")?,
                author_name: required(body.author_name.as_deref(), "missing_commit_author")?,
                author_email: required(body.author_email.as_deref(), "missing_commit_author")?,
            };
            recheck_workspace(&s, &body, &auth, &device_id, epoch, &target)?;
            drop(auth);
            orchestration_commit::start(
                &s,
                device_id,
                epoch,
                request_vault_epoch,
                body.expected_generation
                    .as_deref()
                    .ok_or("generation_mismatch")?,
                target,
                body.operation_id.as_deref(),
                intent,
            )
            .map(Json)
        }
        "commit_reconcile" => {
            recheck_workspace(&s, &body, &auth, &device_id, epoch, &target)?;
            drop(auth);
            let gate = WorkspaceMutation::begin(
                &s,
                device_id.clone(),
                epoch,
                request_vault_epoch,
                body.expected_generation
                    .as_deref()
                    .ok_or("generation_mismatch")?,
                target.clone(),
            )?;
            orchestration_commit::reconcile(
                &s,
                &gate,
                &device_id,
                &target,
                body.operation_id.as_deref(),
                body.candidate_head_oid
                    .as_deref()
                    .ok_or("commit_request_mismatch")?,
                request_vault_epoch,
            )
            .map(Json)
        }
        "commit_status" | "commit_cancel" => {
            recheck_workspace(&s, &body, &auth, &device_id, epoch, &target)?;
            orchestration_commit::status(
                &s,
                &device_id,
                &target,
                body.operation_id.as_deref(),
                body.action == "commit_cancel",
            )
            .map(Json)
        }
        "handover" | "handover_accept" | "handover_reject" | "handover_withdraw" => {
            recheck_workspace(&s, &body, &auth, &device_id, epoch, &target)?;
            let service = s.core.state().core.orchestration.service().clone();
            let run_id = body
                .run_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .ok_or("missing_run_id")?;
            // A withdrawal only revokes a view. Keep the exact authorized path
            // above, but do not require the workspace to still exist.
            if body.action != "handover_withdraw" && !target.is_dir() {
                return Err("workspace_not_found".into());
            }
            if body.action != "handover" {
                let id = body
                    .handover_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .ok_or("missing_handover_id")?;
                let path = target.to_str().ok_or("path_denied")?;
                let decision = match body.action.as_str() {
                    "handover_accept" => Some("accepted"),
                    "handover_reject" => Some("rejected"),
                    "handover_withdraw" => None,
                    _ => return Err("unsupported_workspace_action".into()),
                };
                let receipt = service
                    .commit_for_request("mobile.workspace.handover", request_vault_epoch, |store| {
                        let Some(decision) = decision else {
                            return store.withdraw_desktop_request(
                                &device_id,
                                epoch,
                                run_id,
                                id,
                                path,
                                now_ms(),
                            );
                        };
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
                .commit_for_request("mobile.workspace.handover", request_vault_epoch, |store| {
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
        _ => Err(ApiError::from("unsupported_workspace_action")),
    }?;
    // Echo the validated client spelling. Windows canonical paths can carry
    // a verbatim prefix that was absent from the paired phone's request.
    if response.0.get("targetDir").is_some() {
        response.0["targetDir"] = json!(body.target_dir);
    }
    Ok(response)
}
