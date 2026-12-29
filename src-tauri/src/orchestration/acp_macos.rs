//! The only native process for offline ACP is our separately signed
//! App Sandbox helper. It grants a fresh WASI instance stdio and at most
//! one reviewed, memory-only stream on its separate workspace contract.
use super::{AcpLaunchPlan, OrchestrationError, Pin, Process, Transport};
use crate::orchestration::{
    acp_actor::{AcpActor, text_binding::Binding},
    acp_document::SnapshotRevocation,
    actor_process::ActorProcess,
    cli_install::resolve_managed_cli_binary,
    launch_admission,
    lease_renewal::source::read_private,
    provider_guard::PreparedCommand,
    provider_private::unavailable,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
};
use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use taomni_agent_isolation::macos::text;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

type Result<T> = std::result::Result<T, OrchestrationError>;

pub(in crate::orchestration::acp_actor) struct Text {
    pub session: ActorProcess,
    pub(in crate::orchestration::acp_actor) binding: Binding,
    revocation: Option<Arc<SnapshotRevocation>>,
}

pub(super) async fn open(plan: &AcpLaunchPlan, pin: &Pin) -> Result<Transport> {
    if !pin.mac_text() {
        return Err(unavailable());
    }
    let (weak, vault) = launch_admission::model_owner()?;
    let owner = weak.upgrade().ok_or_else(unavailable)?;
    let cli = std::env::current_exe().map_err(|_| unavailable())?;
    let cli = resolve_managed_cli_binary(&cli)?.path;
    let path = std::env::var("TAOMNI_ORCH_ACP_BIN").map_err(|_| unavailable())?;
    let binding = Binding::new(plan, pin, &cli, Path::new(&path), vault)?;
    let epoch = plan.attempt_epoch;
    binding.verify(&owner, epoch, None, read_private)?;
    binding.verify_document(&owner)?;
    let candidate = binding.clone();
    let guarded = tokio::task::spawn_blocking(move || {
        let prepare = if candidate.pin.mac_workspace() {
            text::Plan::prepare_workspace
        } else {
            text::Plan::prepare
        };
        prepare(
            &candidate.cli,
            &candidate.pin.cli_sha256,
            &candidate.program,
            &candidate.pin.worker_sha256,
        )
    })
    .await
    .map_err(|_| unavailable())?
    .map_err(|_| unavailable())?;
    let mut command = PreparedCommand::text_helper(&guarded).map_err(|_| unavailable())?;
    binding.verify(&owner, epoch, None, read_private)?;
    binding.verify_document(&owner)?;
    let mut session = ActorProcess::spawn(&mut command, &[]).map_err(|_| unavailable())?;
    let pid = session.id().ok_or_else(unavailable)?;
    let mut stdin = session.stdin.take().ok_or_else(unavailable)?;
    let mut stdout = session.stdout.take().ok_or_else(unavailable)?;
    let stderr = session.stderr.take();
    let handshake = async {
        stdin
            .write_all(text::START)
            .await
            .map_err(|_| unavailable())?;
        stdin.flush().await.map_err(|_| unavailable())?;
        let mut ready = vec![0u8; guarded.ready().len()];
        stdout
            .read_exact(&mut ready)
            .await
            .map_err(|_| unavailable())?;
        let wire = tokio::task::spawn_blocking(move || guarded.release(pid, &ready))
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| unavailable())?;
        if pin != &Pin::configured()?
            || session.id() != Some(pid)
            || session.try_wait().map_err(|_| unavailable())?.is_some()
        {
            return Err(unavailable());
        }
        binding.verify(&owner, epoch, None, read_private)?;
        stdin.write_all(&wire).await.map_err(|_| unavailable())?;
        stdin.flush().await.map_err(|_| unavailable())?;
        binding.verify(&owner, epoch, None, read_private)
    };
    if !matches!(
        timeout(Duration::from_secs(10), handshake).await,
        Ok(Ok(()))
    ) {
        let _ = session.stop().await;
        return Err(unavailable());
    }
    Ok(Transport {
        owner: Process::Text(Text {
            session,
            binding,
            revocation: None,
        }),
        stdin,
        stdout,
        stderr,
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
        if !pin.mac_workspace()
            || self.peer_pin.as_ref() != Some(pin)
            || !self.transport_live()
            || bytes.is_empty()
            || bytes.len() > 128 * 1024
        {
            return false;
        }
        let Ok(mut process) = self.child.try_lock() else {
            return false;
        };
        let Process::Text(text) = &mut *process else {
            return false;
        };
        let Some(pid) = text.session.id() else {
            return false;
        };
        // Verify the live signed helper outside database and authority guards.
        if text.binding.pin != *pin
            || !text.binding.matches(claim)
            || self.attempt_epoch != claim.epoch as u64
            || text.revocation.is_some()
            || !text.binding.live(owner)
            || !text::running(pid)
        {
            return false;
        }
        let (stop, signal) = SnapshotRevocation::pair(self.stopped.clone());
        let target = Arc::downgrade(&stop);
        if !approve(&mut || {
            let Ok(state) = self.shared.try_lock() else {
                return false;
            };
            !self.stopped.load(Ordering::Acquire)
                && state.session_id.is_some()
                && state.v2.awaiting_snapshot()
                && state.pending_permissions.is_empty()
                && state.pending_rpc.len() == 1
                && state.active_prompt == Some(3)
                && state.pending_rpc.contains_key(&3)
                && Pin::configured().is_ok_and(|current| current == *pin)
                && text.binding.live(owner)
                && text.session.id() == Some(pid)
                && text.session.try_wait().is_ok_and(|result| result.is_none())
                && owner.acp_documents.track_snapshot(&target)
        }) {
            return false;
        }
        text.revocation = Some(stop);
        let child = Arc::downgrade(&self.child);
        // The sender and ActorProcess have exactly the same lifetime. Never
        // signal a later application or actor by looking up a recycled PID.
        tokio::spawn(async move {
            if signal.await.is_err() {
                return;
            }
            let Some(child) = child.upgrade() else {
                return;
            };
            let mut process = child.lock().await;
            if let Process::Text(text) = &mut *process
                && text
                    .revocation
                    .as_ref()
                    .is_some_and(|current| target.ptr_eq(&Arc::downgrade(current)))
                && text.session.id() == Some(pid)
                && !matches!(text.session.try_wait(), Ok(Some(_)))
            {
                text.session.terminate_now();
            }
        });
        !self.stopped.load(Ordering::Acquire)
    }

    pub(in crate::orchestration) fn verify_text(
        &self,
        owner: &OrchestrationService,
        claim: &ClaimedDispatch,
        lease: &Path,
        rotated: Option<&str>,
        binary: &str,
    ) -> Result<()> {
        let mut child = self.child.try_lock().map_err(|_| unavailable())?;
        let Process::Text(text) = &mut *child else {
            return Err(unavailable());
        };
        let binding = &text.binding;
        if self.stopped.load(Ordering::Acquire)
            || !binding.live(owner)
            || binding.pin != Pin::configured()?
            || binding.program != Path::new(binary)
            || binding.lease != lease
            || !binding.matches(claim)
            || text
                .session
                .try_wait()
                .map_err(|_| unavailable())?
                .is_some()
            || !text.session.id().is_some_and(text::running)
        {
            return Err(unavailable());
        }
        if let Some(token) = rotated {
            binding.verify(owner, claim.epoch as u64, Some(token), read_private)?;
        }
        Ok(())
    }
}
