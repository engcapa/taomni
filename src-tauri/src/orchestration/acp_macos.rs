//! The only native process for offline ACP is our separately signed
//! App Sandbox helper. It grants a fresh WASI instance just its stdio.
use super::{AcpLaunchPlan, OrchestrationError, Pin, Process, Transport};
use crate::orchestration::{
    acp_actor::{AcpActor, text_binding::Binding},
    actor_process::ActorProcess,
    cli_install::resolve_managed_cli_binary,
    launch_admission,
    lease_renewal::source::read_private,
    provider_guard::PreparedCommand,
    provider_private::unavailable,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
};
use std::{path::Path, sync::atomic::Ordering, time::Duration};
use taomni_agent_isolation::macos::text;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

type Result<T> = std::result::Result<T, OrchestrationError>;

pub(in crate::orchestration::acp_actor) struct Text {
    pub session: ActorProcess,
    binding: Binding,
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
        text::Plan::prepare(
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
        let mut ready = vec![0u8; text::READY.len()];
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
        owner: Process::Text(Text { session, binding }),
        stdin,
        stdout,
        stderr,
    })
}

impl AcpActor {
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
