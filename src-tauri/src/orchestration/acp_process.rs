//! The protocol actor owns a fully contained process or fails before
//! sending a prompt. Offline text transports never receive a worktree.
use super::{
    AcpLaunchPlan, ErrorCode, OrchestrationError, ProcessExitProof, json,
    prepare_windowless_command,
};
use crate::orchestration::{acp_peer::Pin, actor_process::ActorProcess};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};

#[cfg(target_os = "linux")]
#[path = "acp_linux.rs"]
mod linux;
#[cfg(target_os = "macos")]
#[path = "acp_macos.rs"]
mod macos;
#[cfg(windows)]
#[path = "acp_windows.rs"]
mod windows;

pub(super) enum Process {
    Standard(ActorProcess),
    #[cfg(windows)]
    Text(windows::Text),
    #[cfg(target_os = "macos")]
    Text(macos::Text),
    #[cfg(target_os = "linux")]
    Text(linux::Text),
}

pub(super) struct Transport {
    pub owner: Process,
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: Option<ChildStderr>,
}

impl Transport {
    pub(super) async fn spawn(
        plan: &AcpLaunchPlan,
        pin: Option<&Pin>,
    ) -> Result<Self, OrchestrationError> {
        if let Some(peer) = pin.filter(|p| p.text_only()) {
            #[cfg(windows)]
            return windows::open(plan, peer).await;
            #[cfg(target_os = "macos")]
            return macos::open(plan, peer).await;
            #[cfg(target_os = "linux")]
            return linux::open(plan, peer).await;
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            {
                let _ = peer;
                return Err(crate::orchestration::provider_private::unavailable());
            }
        }
        let mut cmd = prepare_windowless_command(
            &plan.binary,
            &plan.args,
            &plan.worktree_cwd,
            plan.proxy_url.as_deref(),
            &plan.extra_env,
        )?;
        #[cfg(target_os = "linux")]
        if !cmd.acp_matches(pin) {
            return Err(crate::orchestration::provider_private::unavailable());
        }
        let mut child = ActorProcess::spawn(&mut cmd, &plan.extra_env).map_err(|e| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                true,
                "orch.error.acpSpawnFailed",
            )
            .with_details(json!({ "reason": e.to_string() }))
        })?;
        let stdin = child.stdin.take().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.acpNoStdin",
            )
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.acpNoStdout",
            )
        })?;
        let stderr = child.stderr.take();
        Ok(Self {
            owner: Process::Standard(child),
            stdin,
            stdout,
            stderr,
        })
    }
}

impl Process {
    pub(super) fn running(&mut self) -> bool {
        match self {
            Self::Standard(child) => child.try_wait().is_ok_and(|s| s.is_none()),
            #[cfg(windows)]
            Self::Text(child) => child.session.running(),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Self::Text(child) => child.session.try_wait().is_ok_and(|s| s.is_none()),
        }
    }

    pub(super) async fn stop(&mut self) -> ProcessExitProof {
        match self {
            Self::Standard(child) => child.stop().await,
            #[cfg(windows)]
            Self::Text(child) => child.stop().await,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Self::Text(child) => child.session.stop().await,
        }
    }

    pub(super) fn terminate_now(&mut self) {
        match self {
            Self::Standard(child) => child.terminate_now(),
            #[cfg(windows)]
            Self::Text(child) => child.session.terminate(),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Self::Text(child) => child.session.terminate_now(),
        }
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub(super) fn cwd(&self) -> Result<String, OrchestrationError> {
        match self {
            Self::Standard(_) => Err(crate::orchestration::provider_private::unavailable()),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Self::Text(_) => Ok("/".into()),
            #[cfg(windows)]
            Self::Text(child) => child
                .session
                .root()
                .to_str()
                .map(str::to_owned)
                .ok_or_else(crate::orchestration::provider_private::unavailable),
        }
    }
}
