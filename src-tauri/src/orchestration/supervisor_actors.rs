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
    #[cfg(target_os = "linux")]
    Pty(Arc<super::managed_pty::Actor>),
}

impl WorkerActor {
    pub(super) fn adapter(&self) -> ResolvedAdapter {
        match self {
            Self::Claude(_) => ResolvedAdapter::ClaudeCode,
            Self::Codex(_) => ResolvedAdapter::Codex,
            Self::Acp(actor)
                if actor
                    .negotiated()
                    .is_some_and(|c| c.version == AcpProtocolVersion::V2) =>
            {
                ResolvedAdapter::AcpV2
            }
            Self::Acp(_) => ResolvedAdapter::Acp,
            #[cfg(target_os = "linux")]
            Self::Pty(_) => ResolvedAdapter::Pty,
        }
    }

    pub(super) fn same_actor(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Claude(a), Self::Claude(b)) => Arc::ptr_eq(a, b),
            (Self::Codex(a), Self::Codex(b)) => Arc::ptr_eq(a, b),
            (Self::Acp(a), Self::Acp(b)) => Arc::ptr_eq(a, b),
            #[cfg(target_os = "linux")]
            (Self::Pty(a), Self::Pty(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub(crate) fn pending_permissions(&self) -> Vec<PendingPermission> {
        match self {
            Self::Claude(a) => a.pending_permissions(),
            Self::Codex(a) => a.pending_permissions(),
            Self::Acp(a) => a.pending_permissions(),
            #[cfg(target_os = "linux")]
            Self::Pty(_) => Vec::new(),
        }
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<AdapterEventEnvelope> {
        match self {
            Self::Claude(a) => a.subscribe(),
            Self::Codex(a) => a.subscribe(),
            Self::Acp(a) => a.subscribe(),
            #[cfg(target_os = "linux")]
            Self::Pty(a) => a.subscribe(),
        }
    }

    pub(crate) async fn submit_followup(&self, text: &str) -> Result<(), OrchestrationError> {
        match self {
            Self::Claude(a) => a.submit_prompt(text).await.map(|_| ()),
            Self::Codex(a) => a.start_turn(text).await.map(|_| ()),
            Self::Acp(a) => a.submit_supervised_prompt(text).await,
            #[cfg(target_os = "linux")]
            Self::Pty(_) => Err(super::pty_catalog::denied()),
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
            #[cfg(target_os = "linux")]
            Self::Pty(_) => Err(super::pty_catalog::denied()),
            Self::Acp(a) => {
                a.answer_once(
                    key,
                    matches!(decision, PermissionDecision::AllowOnce { .. }),
                )
                .await
            }
        }
    }

    pub(crate) async fn stop(&self) -> ProcessExitProof {
        match self {
            Self::Claude(a) => a.stop().await,
            Self::Codex(a) => a.stop().await,
            Self::Acp(a) => a.stop().await,
            #[cfg(target_os = "linux")]
            Self::Pty(a) => a.stop().await,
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
    if let Some(cli) = managed_cli(config) {
        extra_env.push(("TAOMNI_CLI_BIN".into(), cli.to_string_lossy().into_owned()));
    }
    extra_env
}

pub(super) fn managed_cli(config: &SupervisorConfig) -> Option<PathBuf> {
    config.cli_binary.clone().or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| resolve_managed_cli_binary(&exe).ok())
            .map(|r| r.path)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolvedAdapter {
    ClaudeCode,
    Codex,
    Acp,
    AcpV2,
    #[cfg(target_os = "linux")]
    Pty,
}
impl ResolvedAdapter {
    pub(super) fn binary<'a>(
        self,
        config: &'a SupervisorConfig,
        codex: Option<&'a str>,
        acp: Option<&'a str>,
    ) -> Result<&'a str, OrchestrationError> {
        Ok(match self {
            Self::ClaudeCode => &config.claude_binary,
            Self::Codex => codex.unwrap_or("codex"),
            Self::Acp => acp.unwrap_or("gemini"),
            #[cfg(target_os = "linux")]
            Self::Pty => return Err(super::pty_catalog::denied()),
            // V2 requires an explicit host-selected executable. Never
            // discover one from an agent name or fall back to Gemini v1.
            Self::AcpV2 => acp
                .filter(|path| Path::new(path).is_absolute())
                .ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::ToolUnavailable,
                        false,
                        "orch.error.unsupportedAgent",
                    )
                })?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedProviderModel {
    pub(crate) adapter: ResolvedAdapter,
    pub(crate) provider_instance: &'static str,
    pub(crate) model: Option<String>,
}

/// R4-01 & R4-10: Explicitly resolve provider adapter + model from `(agent_id, explicit_model)`.
/// Strictly rejects `Taomni Built-in` and any unknown/unregistered agent — NEVER falls back to Claude!
pub(crate) fn resolve_provider_model(
    agent_id: &str,
    explicit_model: Option<&str>,
) -> Result<ResolvedProviderModel, OrchestrationError> {
    let trimmed = agent_id.trim();
    if trimmed.eq_ignore_ascii_case("Taomni Built-in") {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.builtInCannotSpawnExternalActor",
        ));
    }
    #[cfg(target_os = "linux")]
    if super::pty_catalog::requested(agent_id) {
        if explicit_model.is_some() {
            return Err(super::pty_catalog::denied());
        }
        super::pty_catalog::target(agent_id)?;
        return Ok(ResolvedProviderModel {
            adapter: ResolvedAdapter::Pty,
            provider_instance: "pty",
            model: None,
        });
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower == "acp-v2" || lower.starts_with("acp-v2:") {
        let suffix = trimmed.split_once(':').map(|(_, m)| m.trim());
        if suffix.is_some_and(str::is_empty) {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.unsupportedAgent",
            ));
        }
        return Ok(ResolvedProviderModel {
            adapter: ResolvedAdapter::AcpV2,
            provider_instance: "acp",
            model: explicit_model
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(suffix)
                .map(ToOwned::to_owned),
        });
    }
    if (lower.starts_with("acp-v") || lower.starts_with("acp v"))
        && !matches!(lower.as_str(), "acp-v1" | "acp v1")
    {
        return Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.unsupportedAgent",
        ));
    }
    let norm_model = explicit_model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    // Explicit provider/model prefix syntax (`claude-code:claude-sonnet-4-5`, `codex:gpt-5-codex`, `acp:gemini-2.5-pro`)
    if let Some((prov, model_part)) = trimmed.split_once(':') {
        let p = prov.trim().to_ascii_lowercase();
        let m = model_part.trim();
        if m.is_empty() {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.unsupportedAgent",
            ));
        }
        return match p.as_str() {
            "claude" | "claude-code" | "claude code" => Ok(ResolvedProviderModel {
                adapter: ResolvedAdapter::ClaudeCode,
                provider_instance: "claude-code",
                model: Some(norm_model.unwrap_or_else(|| m.to_string())),
            }),
            "codex" | "openai-codex" => Ok(ResolvedProviderModel {
                adapter: ResolvedAdapter::Codex,
                provider_instance: "codex",
                model: Some(norm_model.unwrap_or_else(|| m.to_string())),
            }),
            "acp" | "gemini" => Ok(ResolvedProviderModel {
                adapter: ResolvedAdapter::Acp,
                provider_instance: "acp",
                model: Some(norm_model.unwrap_or_else(|| m.to_string())),
            }),
            _ => Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.unsupportedAgent",
            )),
        };
    }

    if lower == "claude code" || lower == "claude-code" || lower == "claude" {
        return Ok(ResolvedProviderModel {
            adapter: ResolvedAdapter::ClaudeCode,
            provider_instance: "claude-code",
            model: norm_model,
        });
    }
    if lower.starts_with("claude-") {
        return Ok(ResolvedProviderModel {
            adapter: ResolvedAdapter::ClaudeCode,
            provider_instance: "claude-code",
            model: Some(norm_model.unwrap_or_else(|| trimmed.to_string())),
        });
    }
    if lower == "codex" || lower == "openai codex" {
        return Ok(ResolvedProviderModel {
            adapter: ResolvedAdapter::Codex,
            provider_instance: "codex",
            model: norm_model,
        });
    }
    if lower.starts_with("codex-")
        || lower.starts_with("gpt-5")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
    {
        return Ok(ResolvedProviderModel {
            adapter: ResolvedAdapter::Codex,
            provider_instance: "codex",
            model: Some(norm_model.unwrap_or_else(|| trimmed.to_string())),
        });
    }
    if lower == "acp"
        || lower.starts_with("acp ")
        || lower.starts_with("acp-")
        || lower.starts_with("acp:")
        || lower.starts_with("acp ·")
        || lower == "gemini"
        || lower.starts_with("gemini-")
    {
        let inferred = if lower.starts_with("gemini-") {
            Some(trimmed.to_string())
        } else {
            None
        };
        return Ok(ResolvedProviderModel {
            adapter: ResolvedAdapter::Acp,
            provider_instance: "acp",
            model: norm_model.or(inferred),
        });
    }
    Err(OrchestrationError::new(
        ErrorCode::InvalidInput,
        false,
        "orch.error.unsupportedAgent",
    ))
}

/// R4-08: Single shared production launch-plan builder for Claude Code used by BOTH the
/// production supervisor AND real-binary handshake tests (`permission_prompts_host: true`,
/// `restricted: true`, explicit model, and read-only tool restriction when `read_only == true`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_claude_launch_plan(
    binary: String,
    cwd: PathBuf,
    attempt_epoch: u64,
    context_generation: u64,
    resume_session_id: Option<String>,
    model: Option<&str>,
    read_only: bool,
    proxy_url: Option<String>,
    mut extra_env: Vec<(String, String)>,
) -> CcLaunchPlan {
    let mut extra_args = vec![];
    if let Some(m) = model.map(str::trim).filter(|s| !s.is_empty()) {
        extra_args.push("--model".into());
        extra_args.push(m.to_string());
    }
    if read_only {
        extra_args.push("--disallowedTools".into());
        extra_args.push("Edit,Write,NotebookEdit".into());
        extra_env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
    }
    CcLaunchPlan {
        binary,
        worktree_cwd: cwd,
        attempt_epoch,
        context_generation,
        resume_session_id,
        permission_prompts_host: true,
        restricted: true,
        extra_args,
        proxy_url,
        extra_env,
    }
}

/// R4-08 & R4-10: Single shared production launch-plan builder for Codex enforcing
/// `sandbox: "read-only"` whenever the task lacks `worktree:write` and forwarding `model`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_codex_launch_plan(
    binary: String,
    cwd: PathBuf,
    attempt_epoch: u64,
    context_generation: u64,
    resume_thread_id: Option<String>,
    model: Option<String>,
    read_only: bool,
    proxy_url: Option<String>,
    mut extra_env: Vec<(String, String)>,
) -> CodexLaunchPlan {
    if read_only {
        extra_env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
    }
    CodexLaunchPlan {
        binary,
        worktree_cwd: cwd,
        attempt_epoch,
        context_generation,
        resume_thread_id,
        model,
        approval_policy: "on-request".into(),
        sandbox: if read_only {
            "read-only".into()
        } else {
            "workspace-write".into()
        },
        proxy_url,
        extra_args: vec![],
        extra_env,
    }
}

/// The actor may have started even if the adapter cannot confirm the prompt.
/// Carry the actual stop proof separately from the launch error.
pub(crate) struct ActorLaunchFailure {
    pub error: OrchestrationError,
    pub exit: Option<ProcessExitProof>,
}
impl From<OrchestrationError> for ActorLaunchFailure {
    fn from(error: OrchestrationError) -> Self {
        let exit = super::launch_admission::before_spawn().then_some(ProcessExitProof {
            pid: None,
            confirmed_exited: true,
            exit_code: None,
            liveness: super::adapters::LivenessState::ExitedReclaimed,
        });
        Self { error, exit }
    }
}
impl ActorLaunchFailure {
    fn stopped(
        error: OrchestrationError,
        exit: ProcessExitProof,
        prompt_may_have_been_sent: bool,
        fresh: Option<&super::provider_guard::FreshHome>,
    ) -> Self {
        super::provider_guard::FreshHome::after_failed_start(fresh, exit.clone());
        let error = if prompt_may_have_been_sent && !super::launch_admission::unsubmitted() {
            OrchestrationError::new(ErrorCode::EffectUnknown, false, &error.message_key)
        } else {
            error
        };
        Self {
            error,
            exit: Some(exit),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn spawn_and_submit_actor(
    config: &SupervisorConfig,
    codex_binary: Option<&str>,
    acp_binary: Option<&str>,
    claim: &ClaimedDispatch,
    agent_id: &str,
    explicit_model: Option<&str>,
    max_usd: Option<String>,
    read_only: bool,
    cwd: PathBuf,
    resume_session_id: Option<String>,
    prompt: &str,
    delegate: Option<super::delegate_server::Server>,
    mut extra_env: Vec<(String, String)>,
) -> Result<
    (
        WorkerActor,
        broadcast::Receiver<AdapterEventEnvelope>,
        ResolvedProviderModel,
    ),
    ActorLaunchFailure,
> {
    let (resolved, binary) = resolve_provider_model(agent_id, explicit_model)
        .and_then(|resolved| {
            #[cfg(target_os = "linux")]
            if resolved.adapter == ResolvedAdapter::Pty {
                if !read_only
                    || max_usd.is_some()
                    || resume_session_id.is_some()
                    || delegate.is_some()
                {
                    return Err(super::pty_catalog::denied());
                }
                // The terminal actor resolves its program from the pinned
                // preset, never from a provider fallback or caller path.
                return Ok((resolved, None));
            }
            #[cfg(target_os = "linux")]
            if let Some(paired) = super::model_gateway::gemini::launch(
                agent_id,
                &claim.dispatch_id,
                config,
                read_only,
                resume_session_id.is_some() || delegate.is_some() || explicit_model.is_some(),
                &extra_env,
            )? {
                return Ok((
                    ResolvedProviderModel {
                        provider_instance: "google-gemini",
                        ..resolved
                    },
                    Some(paired),
                ));
            }
            let binary = resolved.adapter.binary(config, codex_binary, acp_binary)?;
            Ok((resolved, Some(binary.to_owned())))
        })
        .map_err(|error| ActorLaunchFailure {
            error,
            // Resolver runs before any process constructor. This is the only
            // deterministic no-launch proof; adapter spawn errors remain unknown.
            exit: Some(ProcessExitProof {
                pid: None,
                confirmed_exited: true,
                exit_code: None,
                liveness: super::adapters::LivenessState::ExitedReclaimed,
            }),
        })?;
    if extra_env
        .iter()
        .any(|(key, _)| key == "TAOMNI_MANAGED_PROVIDER")
    {
        extra_env.push((
            "TAOMNI_PROVIDER_INSTANCE".into(),
            resolved.provider_instance.into(),
        ));
        if resume_session_id.is_some() {
            extra_env.push(("TAOMNI_PROVIDER_RESUME".into(), "1".into()));
        }
    }
    #[cfg(target_os = "linux")]
    if resolved.adapter == ResolvedAdapter::Pty {
        let (actor, rx) = super::managed_pty::Actor::start(
            claim,
            agent_id,
            &cwd,
            &config.worktree_base_dir,
            &extra_env,
        )?;
        return Ok((WorkerActor::Pty(actor), rx, resolved));
    }
    let binary = binary.ok_or_else(super::pty_catalog::denied)?;
    use super::provider_guard::FreshHome;
    let fresh = FreshHome::from_env(&extra_env);
    match resolved.adapter {
        #[cfg(target_os = "linux")]
        ResolvedAdapter::Pty => Err(super::pty_catalog::denied().into()),
        ResolvedAdapter::Codex => {
            let cwd_str = cwd.to_string_lossy().into_owned();
            let plan = build_codex_launch_plan(
                binary,
                cwd,
                claim.epoch as u64,
                claim.epoch as u64,
                resume_session_id.clone(),
                resolved.model.clone(),
                read_only,
                config.proxy_url.clone(),
                extra_env,
            );
            let approval_policy = plan.approval_policy.clone();
            let sandbox = plan.sandbox.clone();
            let a = Arc::new(CodexActor::spawn(plan).await?);
            let rx = a.subscribe();
            let opened = a
                .open_thread(
                    resume_session_id.as_deref(),
                    &cwd_str,
                    &approval_policy,
                    &sandbox,
                    delegate.as_ref(),
                )
                .await;
            if let Err(e) = verify_session(opened, resume_session_id.as_deref()) {
                return Err(ActorLaunchFailure::stopped(
                    e,
                    a.stop().await,
                    false,
                    fresh.as_ref(),
                ));
            }
            if let Err(e) = a.start_turn(prompt).await {
                return Err(ActorLaunchFailure::stopped(
                    e,
                    a.stop().await,
                    true,
                    fresh.as_ref(),
                ));
            }
            Ok((WorkerActor::Codex(a), rx, resolved))
        }
        ResolvedAdapter::Acp | ResolvedAdapter::AcpV2 => {
            let cwd_str = cwd.to_string_lossy().into_owned();
            let mut args = vec!["--acp".into()];
            if let Some(ref m) = resolved.model {
                args.push("--model".into());
                args.push(m.clone());
            }
            let mut acp_env = extra_env;
            if read_only {
                acp_env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
            }
            let a = Arc::new(
                AcpActor::spawn(AcpLaunchPlan {
                    binary,
                    args,
                    worktree_cwd: cwd,
                    requested_version: if resolved.adapter == ResolvedAdapter::AcpV2 {
                        AcpProtocolVersion::V2
                    } else {
                        AcpProtocolVersion::V1
                    },
                    attempt_epoch: claim.epoch as u64,
                    context_generation: claim.epoch as u64,
                    proxy_url: config.proxy_url.clone(),
                    extra_env: acp_env,
                })
                .await?,
            );
            let rx = a.subscribe();
            let opened = a
                .ensure_session_with_delegate(
                    resume_session_id.as_deref(),
                    &cwd_str,
                    delegate.as_ref(),
                )
                .await;
            if let Err(e) = verify_session(opened, resume_session_id.as_deref()) {
                return Err(ActorLaunchFailure::stopped(
                    e,
                    a.stop().await,
                    false,
                    fresh.as_ref(),
                ));
            }
            #[cfg(target_os = "linux")]
            if resolved.provider_instance == "google-gemini" {
                a.publish_gemini_session();
            }
            if let Err(err) = a.submit_initial_prompt(claim, prompt).await {
                return Err(ActorLaunchFailure::stopped(
                    err,
                    a.stop().await,
                    true,
                    fresh.as_ref(),
                ));
            }
            Ok((WorkerActor::Acp(a), rx, resolved))
        }
        ResolvedAdapter::ClaudeCode => {
            let mut plan = build_claude_launch_plan(
                binary,
                cwd,
                claim.epoch as u64,
                claim.epoch as u64,
                resume_session_id,
                resolved.model.as_deref(),
                read_only,
                config.proxy_url.clone(),
                extra_env,
            );
            if let Some(server) = delegate {
                plan.extra_args.extend([
                    "--strict-mcp-config".into(),
                    "--mcp-config".into(),
                    server.claude_config(),
                ]);
            }
            if let Some(amount) = max_usd {
                plan.extra_args.extend(["--max-budget-usd".into(), amount]);
            }
            let check_resume = plan.resume_session_id.is_some();
            let a = Arc::new(CcActor::spawn(plan).await?);
            let rx = a.subscribe();
            if check_resume {
                let verified = tokio::time::timeout(std::time::Duration::from_secs(8), async {
                    while a.session_id().is_none() && a.resume_mismatch().is_none() {
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    }
                    a.verify_resume_session().await
                })
                .await;
                if !matches!(verified, Ok(Ok(super::adapters::ResumeOutcome::Resumed))) {
                    return Err(ActorLaunchFailure::stopped(
                        OrchestrationError::new(
                            ErrorCode::Conflict,
                            false,
                            "orch.error.resumeContextMissing",
                        ),
                        a.stop().await,
                        false,
                        fresh.as_ref(),
                    ));
                }
            }
            if let Err(e) = a.submit_prompt(prompt).await {
                return Err(ActorLaunchFailure::stopped(
                    e,
                    a.stop().await,
                    true,
                    fresh.as_ref(),
                ));
            }
            Ok((WorkerActor::Claude(a), rx, resolved))
        }
    }
}

fn verify_session(
    result: Result<(String, super::adapters::ResumeOutcome), OrchestrationError>,
    expected: Option<&str>,
) -> Result<(), OrchestrationError> {
    let (id, status) = result?;
    if !matches!(status, super::adapters::ResumeOutcome::Resumed)
        || id.trim().is_empty()
        || expected.is_some_and(|s| s != id)
    {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.resumeContextMissing",
        ));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn write_private_lease_file(
    base_dir: &Path,
    dispatch_id: &str,
    token: &str,
) -> Result<PathBuf, OrchestrationError> {
    super::supervisor_lease::PublishedLease::publish(base_dir, dispatch_id, token)
        .map(super::supervisor_lease::PublishedLease::into_path)
}

#[test]
fn resume_requires_an_exact_positive_provider_receipt() {
    use super::adapters::ResumeOutcome::*;
    for status in [
        ContextMissing,
        Incompatible,
        Ambiguous,
        AuthenticationRequired,
    ] {
        assert!(verify_session(Ok(("expected".into(), status)), Some("expected")).is_err());
    }
    assert!(verify_session(Ok(("replacement".into(), Resumed)), Some("expected")).is_err());
    assert!(verify_session(Ok(("".into(), Resumed)), None).is_err());
    assert!(verify_session(Ok(("expected".into(), Resumed)), Some("expected")).is_ok());
}

#[test]
fn r88_explicit_acp_v2_never_inherits_v1_defaults_or_preview_aliases() {
    let cfg = SupervisorConfig {
        claude_binary: "claude".into(),
        cli_binary: None,
        worktree_base_dir: PathBuf::new(),
        default_repo_root: None,
        proxy_url: None,
    };
    for label in ["acp-v2-preview", "ACP v2 Preview", "acp-v2:", "acp-v3"] {
        assert!(resolve_provider_model(label, None).is_err());
    }
    let v1 = resolve_provider_model("ACP · Gemini", None).unwrap();
    assert_eq!(v1.adapter, ResolvedAdapter::Acp);
    assert_eq!(v1.adapter.binary(&cfg, None, None).unwrap(), "gemini");
    let v2 = resolve_provider_model("acp-v2:example", None).unwrap();
    assert_eq!(v2.adapter, ResolvedAdapter::AcpV2);
    assert_eq!(v2.provider_instance, v1.provider_instance);
    assert_eq!(v2.model.as_deref(), Some("example"));
    assert!(v2.adapter.binary(&cfg, None, None).is_err());
    assert!(v2.adapter.binary(&cfg, None, Some("gemini")).is_err());
    let executable = std::env::current_exe().unwrap();
    let path = executable.to_str().unwrap();
    assert_eq!(v2.adapter.binary(&cfg, None, Some(path)).unwrap(), path);
}
