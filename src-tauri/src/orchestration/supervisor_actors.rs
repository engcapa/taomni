//! Provider actor wrapper, process launch/resume helpers, and private 0600 lease file writer
//! extracted from `supervisor.rs` to keep modules modular and within size bounds.

use super::acp_actor::{AcpActor, AcpLaunchPlan};
use super::actor_io::{PendingPermission, PermissionDecision, PermissionKey, ProcessExitProof};
use super::adapters::{AcpProtocolVersion, AdapterEventEnvelope};
use super::cc_actor::{CcActor, CcLaunchPlan};
use super::cli_install::resolve_managed_cli_binary;
use super::codex_actor::{CodexActor, CodexLaunchPlan};
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::ClaimedDispatch;
use super::service::OrchestrationService;
use super::supervisor::SupervisorConfig;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Clone)]
pub(crate) enum WorkerActor {
    Claude(Arc<CcActor>),
    Codex(Arc<CodexActor>),
    Acp(Arc<AcpActor>),
}

impl WorkerActor {
    pub(crate) fn pending_permissions(&self) -> Vec<PendingPermission> {
        match self {
            Self::Claude(a) => a.pending_permissions(),
            Self::Codex(a) => a.pending_permissions(),
            Self::Acp(a) => a.pending_permissions(),
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<AdapterEventEnvelope> {
        match self {
            Self::Claude(a) => a.subscribe(),
            Self::Codex(a) => a.subscribe(),
            Self::Acp(a) => a.subscribe(),
        }
    }

    pub(crate) async fn submit_followup(&self, text: &str) -> Result<(), OrchestrationError> {
        match self {
            Self::Claude(a) => a.submit_prompt(text).await.map(|_| ()),
            Self::Codex(a) => a.start_turn(text).await.map(|_| ()),
            Self::Acp(a) => {
                let a_bg = a.clone();
                let owned = text.to_string();
                tokio::spawn(async move {
                    let _ = a_bg.prompt(&owned).await;
                });
                Ok(())
            }
        }
    }

    pub(crate) async fn answer_permission(
        &self,
        key: &PermissionKey,
        decision: PermissionDecision,
    ) -> Result<(), OrchestrationError> {
        match self {
            Self::Claude(a) => a.answer_permission(key, decision).await,
            Self::Codex(a) => a.answer_permission(key, decision).await,
            Self::Acp(a) => {
                let opt = match decision {
                    PermissionDecision::AllowOnce { .. } => "allow_once",
                    PermissionDecision::DenyOnce { .. } => "reject_once",
                };
                a.answer_permission(key, opt, false).await
            }
        }
    }

    pub(crate) async fn stop(&self) -> ProcessExitProof {
        match self {
            Self::Claude(a) => a.stop().await,
            Self::Codex(a) => a.stop().await,
            Self::Acp(a) => a.stop().await,
        }
    }
}

pub(crate) fn build_worker_env(
    service: &OrchestrationService,
    config: &SupervisorConfig,
    claim: &ClaimedDispatch,
    agent_id: &str,
    lease_file: &Path,
) -> Vec<(String, String)> {
    let mut extra_env = vec![
        ("TAOMNI_RUN_ID".into(), claim.run_id.clone()),
        ("TAOMNI_TASK_ID".into(), claim.task_id.clone()),
        ("TAOMNI_DISPATCH_ID".into(), claim.dispatch_id.clone()),
        (
            "TAOMNI_LEASE_FILE".into(),
            lease_file.to_string_lossy().into_owned(),
        ),
        ("TAOMNI_AGENT_ID".into(), agent_id.to_string()),
    ];
    if let Some(dir) = service.data_dir() {
        extra_env.push((
            "TAOMNI_PROFILE_DIR".into(),
            dir.to_string_lossy().into_owned(),
        ));
    }
    let resolved_cli = config.cli_binary.clone().or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| resolve_managed_cli_binary(&exe).ok())
            .map(|r| r.path)
    });
    if let Some(ref cli) = resolved_cli {
        extra_env.push(("TAOMNI_CLI_BIN".into(), cli.to_string_lossy().into_owned()));
    }
    extra_env
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn spawn_and_submit_actor(
    config: &SupervisorConfig,
    codex_binary: Option<&str>,
    acp_binary: Option<&str>,
    claim: &ClaimedDispatch,
    agent_id: &str,
    cwd: PathBuf,
    resume_session_id: Option<String>,
    prompt: &str,
    extra_env: Vec<(String, String)>,
) -> Result<(WorkerActor, broadcast::Receiver<AdapterEventEnvelope>), OrchestrationError> {
    let lower_agent = agent_id.to_lowercase();
    if lower_agent.contains("codex") {
        let bin = codex_binary.unwrap_or("codex").to_string();
        let cwd_str = cwd.to_string_lossy().into_owned();
        let a = Arc::new(
            CodexActor::spawn(CodexLaunchPlan {
                binary: bin,
                worktree_cwd: cwd,
                attempt_epoch: claim.epoch as u64,
                context_generation: claim.attempt_seq as u64,
                resume_thread_id: resume_session_id.clone(),
                model: None,
                approval_policy: "on-request".into(),
                sandbox: "workspace-write".into(),
                proxy_url: config.proxy_url.clone(),
                extra_args: vec![],
                extra_env,
            })
            .await?,
        );
        let rx = a.subscribe();
        if let Err(e) = a
            .start_or_resume_thread(
                resume_session_id.as_deref(),
                &cwd_str,
                "on-request",
                "workspace-write",
            )
            .await
        {
            let _ = a.stop().await;
            return Err(e);
        }
        if let Err(e) = a.start_turn(prompt).await {
            let _ = a.stop().await;
            return Err(e);
        }
        Ok((WorkerActor::Codex(a), rx))
    } else if lower_agent.starts_with("acp") || lower_agent.contains("gemini") {
        let bin = acp_binary.unwrap_or("gemini").to_string();
        let cwd_str = cwd.to_string_lossy().into_owned();
        let a = Arc::new(
            AcpActor::spawn(AcpLaunchPlan {
                binary: bin,
                args: vec!["--acp".into()],
                worktree_cwd: cwd,
                requested_version: AcpProtocolVersion::V1,
                attempt_epoch: claim.epoch as u64,
                context_generation: claim.attempt_seq as u64,
                proxy_url: config.proxy_url.clone(),
                extra_env,
            })
            .await?,
        );
        let rx = a.subscribe();
        if let Err(e) = a
            .ensure_session(resume_session_id.as_deref(), &cwd_str)
            .await
        {
            let _ = a.stop().await;
            return Err(e);
        }
        let a_bg = a.clone();
        let prompt_bg = prompt.to_string();
        tokio::spawn(async move {
            let _ = a_bg.prompt(&prompt_bg).await;
        });
        Ok((WorkerActor::Acp(a), rx))
    } else {
        let a = Arc::new(
            CcActor::spawn(CcLaunchPlan {
                binary: config.claude_binary.clone(),
                worktree_cwd: cwd,
                attempt_epoch: claim.epoch as u64,
                context_generation: claim.attempt_seq as u64,
                resume_session_id,
                permission_prompts_host: true,
                restricted: true,
                extra_args: vec![],
                proxy_url: config.proxy_url.clone(),
                extra_env,
            })
            .await?,
        );
        let rx = a.subscribe();
        if let Err(e) = a.submit_prompt(prompt).await {
            let _ = a.stop().await;
            return Err(e);
        }
        Ok((WorkerActor::Claude(a), rx))
    }
}

pub(crate) fn write_private_lease_file(
    base_dir: &Path,
    dispatch_id: &str,
    token: &str,
) -> Result<PathBuf, OrchestrationError> {
    let dir = base_dir.join(".leases");
    std::fs::create_dir_all(&dir).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.leaseDirCreate",
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = dir.join(format!("{dispatch_id}.lease"));
    std::fs::write(&path, format!("{token}\n")).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.leaseWriteFailed",
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(path)
}
