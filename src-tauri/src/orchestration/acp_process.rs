//! The protocol actor owns a fully contained process or fails before
//! sending a prompt. Only the Windows text transport has a private cwd.
use super::{
    AcpLaunchPlan, ErrorCode, OrchestrationError, ProcessExitProof, json,
    prepare_windowless_command,
};
use crate::orchestration::{acp_peer::Pin, actor_process::ActorProcess};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};

#[cfg(windows)]
#[path = "acp_windows.rs"]
mod windows;

pub(super) enum Process {
    Standard(ActorProcess),
    #[cfg(windows)]
    Text(windows::Text),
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
            #[cfg(not(windows))]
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
    pub(super) async fn stop(&mut self) -> ProcessExitProof {
        match self {
            Self::Standard(child) => child.stop().await,
            #[cfg(windows)]
            Self::Text(child) => child.stop().await,
        }
    }

    pub(super) fn terminate_now(&mut self) {
        match self {
            Self::Standard(child) => child.terminate_now(),
            #[cfg(windows)]
            Self::Text(child) => child.session.terminate(),
        }
    }

    #[cfg(windows)]
    pub(super) fn cwd(&self) -> Result<String, OrchestrationError> {
        match self {
            Self::Standard(_) => Err(crate::orchestration::provider_private::unavailable()),
            Self::Text(child) => child
                .session
                .root()
                .to_str()
                .map(str::to_owned)
                .ok_or_else(crate::orchestration::provider_private::unavailable),
        }
    }
}
