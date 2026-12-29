//! The LPAC job and stdio belong to the ACP actor throughout the session.
//! The core retains the unshared lease and checks the process and dispatch
//! on each resident wake. Re-creating an ephemeral session is forbidden.
use super::{AcpLaunchPlan, OrchestrationError, Pin, Process, ProcessExitProof, Transport};
use crate::orchestration::{
    acp_actor::{AcpActor, text_binding::Binding},
    actor_io::DEFAULT_STOP_GRACE_MS,
    adapters::LivenessState,
    cli_install::resolve_managed_cli_binary,
    launch_admission,
    provider_private::unavailable,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
};
use std::{path::Path, sync::atomic::Ordering, time::Duration};
use taomni_agent_isolation::text::{Request, Session};
use taomni_profile_locks::windows_private_files::read_private;
use tokio::{
    process::{ChildStderr, ChildStdin, ChildStdout},
    time::{Instant, sleep},
};

type Result<T> = std::result::Result<T, OrchestrationError>;

pub(in crate::orchestration::acp_actor) struct Text {
    pub session: Session,
    pub(in crate::orchestration::acp_actor) binding: Binding,
}

pub(super) async fn open(plan: &AcpLaunchPlan, pin: &Pin) -> Result<Transport> {
    let (weak, vault) = launch_admission::model_owner()?;
    let owner = weak.upgrade().ok_or_else(unavailable)?;
    let cli = std::env::current_exe().map_err(|_| unavailable())?;
    let cli = resolve_managed_cli_binary(&cli)?.path;
    let path = std::env::var("TAOMNI_ORCH_ACP_BIN").map_err(|_| unavailable())?;
    let binding = Binding::new(plan, pin, &cli, Path::new(&path), vault)?;
    let epoch = plan.attempt_epoch;
    binding.verify(&owner, epoch, None, read_private)?;
    binding.verify_document(&owner)?;
    // Prepare and measure in a blocking task without the Vault or SQLite
    // locks. A dropped future cannot release the suspended provider.
    let candidate = binding.clone();
    let suspended = tokio::task::spawn_blocking(move || {
        Request {
            cli: &candidate.cli,
            cli_sha256: &candidate.pin.cli_sha256,
            worker: &candidate.program,
            worker_sha256: &candidate.pin.worker_sha256,
            version: env!("CARGO_PKG_VERSION"),
        }
        .prepare(|| weak.upgrade().is_some_and(|s| candidate.live(&s)))
    })
    .await
    .map_err(|_| unavailable())?
    .map_err(|_| unavailable())?;
    if pin != &Pin::configured()? {
        return Err(unavailable());
    }
    binding.verify(&owner, epoch, None, read_private)?;
    binding.verify_document(&owner)?;
    let (session, streams) =
        launch_admission::spawn(move || suspended.start()).map_err(|_| unavailable())?;
    Ok(Transport {
        owner: Process::Text(Text { session, binding }),
        stdin: ChildStdin::from_std(streams.stdin).map_err(|_| unavailable())?,
        stdout: ChildStdout::from_std(streams.stdout).map_err(|_| unavailable())?,
        stderr: Some(ChildStderr::from_std(streams.stderr).map_err(|_| unavailable())?),
    })
}

impl AcpActor {
    pub(in crate::orchestration) fn publish_snapshot(
        &self,
        owner: &OrchestrationService,
        pin: &Pin,
        claim: &ClaimedDispatch,
        bytes: &[u8],
        approve: impl FnOnce(&mut dyn FnMut() -> bool) -> bool,
    ) -> bool {
        if !pin.windows_workspace() || self.peer_pin.as_ref() != Some(pin) || !self.transport_live()
        {
            return false;
        }
        let Ok(mut process) = self.child.try_lock() else {
            return false;
        };
        let Process::Text(text) = &mut *process else {
            return false;
        };
        if text.binding.pin != *pin
            || !text.binding.matches(claim)
            || self.attempt_epoch != claim.epoch as u64
            || !text.binding.live(owner)
        {
            return false;
        }
        let Ok(stop) = text.session.snapshot_revocation() else {
            return false;
        };
        text.session
            .publish_snapshot(bytes, |grant| {
                approve(&mut || {
                    let Ok(state) = self.shared.try_lock() else {
                        return false;
                    };
                    !self.stopped.load(Ordering::Acquire)
                        && state.session_id.is_some()
                        && state.v2.awaiting_snapshot()
                        && state.pending_permissions.is_empty()
                        && state.pending_rpc.len() == 1
                        && state
                            .active_prompt
                            .is_some_and(|id| state.pending_rpc.contains_key(&id))
                        && Pin::configured().is_ok_and(|current| current == *pin)
                        && owner.acp_documents.track_snapshot(&stop)
                        && grant()
                })
            })
            .is_ok()
    }

    pub(in crate::orchestration) fn verify_text(
        &self,
        owner: &OrchestrationService,
        claim: &ClaimedDispatch,
        lease: &Path,
        rotated: Option<&str>,
        binary: &str,
    ) -> Result<()> {
        let child = self.child.try_lock().map_err(|_| unavailable())?;
        let Process::Text(text) = &*child else {
            return Err(unavailable());
        };
        let binding = &text.binding;
        if self.stopped.load(Ordering::Acquire)
            || !text.session.running()
            || !binding.live(owner)
            || binding.pin != Pin::configured()?
            || binding.program != Path::new(binary)
            || binding.lease != lease
            || !binding.matches(claim)
        {
            return Err(unavailable());
        }
        // The previous lease is already being fenced during the first
        // pass. Only the second pass may use the freshly rotated lease.
        if let Some(token) = rotated {
            binding.verify(owner, claim.epoch as u64, Some(token), read_private)?;
        }
        Ok(())
    }
}

impl Text {
    async fn wait(&mut self, ms: u64) -> Option<i32> {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            if let Ok(Some(code)) = self.session.try_wait() {
                return Some(code);
            }
            if Instant::now() >= end {
                return None;
            }
            sleep(Duration::from_millis(25)).await;
        }
    }

    pub(super) async fn stop(&mut self) -> ProcessExitProof {
        let mut exit = self.wait(DEFAULT_STOP_GRACE_MS).await;
        if exit.is_none() {
            self.session.terminate();
            exit = self.wait(2000).await;
        }
        ProcessExitProof {
            pid: Some(self.session.pid()),
            exit_code: exit,
            confirmed_exited: exit.is_some(),
            liveness: if exit.is_some() {
                LivenessState::ExitedReclaimed
            } else {
                LivenessState::Unverifiable
            },
        }
    }
}
