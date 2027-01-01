//! Reconnect the same read-only turn at most once, without calling
//! session/new or session/prompt. A local process exit alone never counts
//! as completion of a provider session.
use super::*;
use crate::orchestration::{
    acp_peer::Pin,
    actor_event_cursor::ActorEventCursor,
    adapters::{AcpActivity, LivenessState},
    billing_admission, launch_admission,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
    supervisor::{ActiveWorker, OrchestrationSupervisor},
    supervisor_actors::{WorkerActor, build_worker_env},
    supervisor_lease::PublishedLease,
    worker_authority,
    worktree_mgr::ProvisionedWorktree,
};

#[path = "acp_reconnect_record.rs"]
mod record;
#[path = "acp_reconnect_tree.rs"]
mod tree;
type Result<T> = std::result::Result<T, OrchestrationError>;
type Link = (WorkerActor, broadcast::Receiver<AdapterEventEnvelope>);

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::EffectUnknown,
        false,
        "orch.error.acpUnsynchronized",
    )
}

struct Binding {
    claim: ClaimedDispatch,
    session: String,
    pin: Pin,
    waiting: Option<AcpActivity>,
    prior_activity: Vec<AcpActivity>,
    closed_tree: Option<crate::orchestration::acp_activity::AcpTreeSummary>,
    prompt: u64,
}

struct Ticket {
    bound: Binding,
    lease: PublishedLease,
    vault: u64,
    reviewed: (i64, String),
    prompt: u64,
    message: String,
    background: Option<v2::Retained>,
    started: std::time::Instant,
    prior: Vec<[u8; 32]>,
    worktree: Option<ProvisionedWorktree>,
}

impl Ticket {
    fn begin(
        runtime: &OrchestrationSupervisor,
        worker: &ActiveWorker,
        actor: &AcpActor,
        env: &AdapterEventEnvelope,
    ) -> Result<Self> {
        let pin = actor
            .peer_pin
            .clone()
            .filter(Pin::active_resume)
            .ok_or_else(stale)?;
        if !runtime.managed
            || pin != Pin::configured()?
            || worker.agent_id != "acp-v2"
            || worker.pending_resume.is_some()
            || !worker.approval_keys.is_empty()
            || !worker.event_cursor.reconnecting(env)
            || !(1..=128).contains(&worker.claim.epoch)
            || worker.claim.resumed != (worker.claim.epoch > 1)
            || (worker.claim.resumed && !pin.resident_resume())
            || env.attempt_epoch != 1
            || env.context_generation != 1
            || actor.attempt_epoch != 1
            || actor.context_generation != 1
            || actor.stopped.load(Ordering::Acquire)
        {
            return Err(stale());
        }
        let (prompt, message, prior, background, started) = {
            let state = actor.shared.lock().map_err(|_| stale())?;
            let prompt = state.active_prompt.ok_or_else(stale)?;
            if state.session_id.as_ref() != Some(&env.session_ref)
                || env.turn_ref.as_deref() != Some(&format!("acp-{prompt}"))
                || state.source_seq != env.source_seq
                || !state.pending_permissions.is_empty()
                || !state.pending_rpc.is_empty()
            {
                return Err(stale());
            }
            let message = state.v2.lost_message().ok_or_else(stale)?;
            let prior = state.v2.prior_messages(worker.claim.epoch, &message)?;
            let background = state.v2.lost_background();
            if background.as_ref().is_some_and(|v| {
                !pin.background_resume()
                    || !v.belongs_to(&env.session_ref)
                    || pin.background_tree_resume() != v.tree_summary().is_some()
                    || pin.background_tree_history_resume() != v.tree_history_enabled()
            }) {
                return Err(stale());
            }
            (
                prompt,
                message,
                prior,
                background,
                state.v2.lost_at().ok_or_else(stale)?,
            )
        };
        let bound = Binding {
            claim: worker.claim.clone(),
            session: env.session_ref.clone(),
            pin,
            waiting: background.as_ref().map(|v| v.activity),
            closed_tree: background
                .as_ref()
                .and_then(v2::Retained::tree_summary)
                .filter(|tree| tree.closed.is_some()),
            prior_activity: background
                .as_ref()
                .map(v2::Retained::prior_activity)
                .unwrap_or_default(),
            prompt,
        };
        let lease = worker.lease_file.clone().ok_or_else(stale)?;
        let host = &runtime.service;
        let vault = host.capture_request_epoch(launch_admission::COMMAND)?;
        let reviewed = host.commit_admitted(launch_admission::COMMAND, vault, |s| {
            if background.is_some() && !timely(started) {
                return Err(stale());
            }
            let now = verify_lease(host, s, &bound, &lease, vault)?;
            let revision = bound.revision(s, false, now)?;
            bound.transition(s, true, now)?;
            Ok(revision)
        })?;
        Ok(Self {
            bound,
            lease,
            vault,
            reviewed,
            prompt,
            message,
            background,
            started,
            prior,
            worktree: worker.worktree.clone(),
        })
    }

    fn check(&self, host: &OrchestrationService, store: &OrchestrationStore) -> Result<i64> {
        if self.background.is_some() && !timely(self.started) {
            return Err(stale());
        }
        let now = verify_lease(host, store, &self.bound, &self.lease, self.vault)?;
        if self.bound.pin != Pin::configured()?
            || self.bound.revision(store, true, now)? != self.reviewed
        {
            return Err(stale());
        }
        Ok(now)
    }

    fn current(&self, host: &OrchestrationService) -> Result<()> {
        let s = host.store_guard()?;
        self.check(host, &s)?;
        let _guard = host.authority_guard(launch_admission::COMMAND, self.vault)?;
        Ok(())
    }

    fn plan(&self, runtime: &OrchestrationSupervisor, old: &WorkerActor) -> Result<AcpLaunchPlan> {
        let c = &self.bound.claim;
        let binary = runtime.acp_binary.clone().ok_or_else(stale)?;
        let cwd = self
            .worktree
            .as_ref()
            .map(|t| t.worktree_path.clone())
            .unwrap_or_else(|| {
                runtime
                    .config
                    .worktree_base_dir
                    .join(&c.run_id)
                    .join(&c.dispatch_id)
            });
        runtime.check_renewal_context(old, self.worktree.as_ref(), &self.lease, c, "acp-v2")?;
        let mut env = build_worker_env(&runtime.service, &runtime.config, c, "acp-v2", &self.lease);
        env.extend([
            ("TAOMNI_MANAGED_PROVIDER".into(), "1".into()),
            ("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()),
            ("TAOMNI_PROVIDER_INSTANCE".into(), "acp".into()),
            ("TAOMNI_PROVIDER_RESUME".into(), "1".into()),
        ]);
        self.current(&runtime.service)?;
        Ok(AcpLaunchPlan {
            binary,
            args: vec!["--acp".into()],
            worktree_cwd: cwd,
            requested_version: AcpProtocolVersion::V2,
            attempt_epoch: u64::try_from(c.epoch).map_err(|_| stale())?,
            context_generation: 2,
            proxy_url: runtime.config.proxy_url.clone(),
            extra_env: env,
        })
    }

    async fn resume(
        self: &Arc<Self>,
        host: &Arc<OrchestrationService>,
        peer: &AcpActor,
        cwd: &str,
    ) -> Result<()> {
        if peer.peer_pin.as_ref() != Some(&self.bound.pin)
            || !peer.negotiated().is_some_and(|n| n.session_resume_v2)
        {
            return Err(stale());
        }
        self.current(host)?;
        {
            let mut state = peer.shared.lock().map_err(|_| stale())?;
            if state.active_prompt.is_some()
                || state.session_id.is_some()
                || !state.pending_rpc.is_empty()
                || !state.pending_permissions.is_empty()
            {
                return Err(stale());
            }
            state.v2.expect_ordered(&self.message, &self.prior)?;
            if let Some(background) = &self.background {
                state.v2.expect_background(background.clone())?;
            }
            state.active_prompt = Some(self.prompt);
            // A later resident turn cannot reuse the old local prompt ID.
            peer.next_id.fetch_max(
                self.prompt.checked_add(1).ok_or_else(stale)?,
                Ordering::AcqRel,
            );
        }
        let owner = Arc::downgrade(host);
        let expected = self.clone();
        let (id,reply)=peer.begin_rpc("session/resume",json!({
            "sessionId":self.bound.session,"cwd":cwd,"mcpServers":[],"replayFrom":{"type":"start"}
        }),Some(Box::new(move || owner.upgrade().is_some_and(|s|expected.current(&s).is_ok())))).await?;
        peer.wait_rpc(id, reply, 15).await?;
        let state = peer.shared.lock().map_err(|_| stale())?;
        if !state.v2.matches_replacement(self.background.as_ref())
            || state.session_id.as_deref() != Some(&self.bound.session)
            || !state.pending_permissions.is_empty()
            || !peer.transport_live()
        {
            return Err(stale());
        }
        Ok(())
    }

    async fn install(
        &self,
        runtime: &OrchestrationSupervisor,
        old: &WorkerActor,
        peer: &Arc<AcpActor>,
    ) -> Result<()> {
        let c = &self.bound.claim;
        let mut workers = runtime.workers.lock().await;
        let worker = workers.get_mut(&c.dispatch_id).ok_or_else(stale)?;
        if !worker.actor.same_actor(old)
            || worker.claim != *c
            || worker.pending_resume.is_some()
            || !worker.approval_keys.is_empty()
            || worker.agent_id != "acp-v2"
            || worker.lease_file.as_deref() != Some(self.lease.as_ref())
            || !peer.transport_live()
        {
            return Err(stale());
        }
        let host = &runtime.service;
        host.commit_admitted(launch_admission::COMMAND, self.vault, |s| {
            let now = self.check(host, s)?;
            // Observe the replacement while holding the writer, using the
            // same writer -> actor lock order as background cancellation.
            let state = peer.shared.lock().map_err(|_| stale())?;
            if !peer.transport_live()
                || !state.pending_permissions.is_empty()
                || !state.pending_rpc.is_empty()
                || state.session_id.as_deref() != Some(&self.bound.session)
                || !state.v2.matches_replacement(self.background.as_ref())
                || (self.background.is_some() && state.active_prompt != Some(self.prompt))
            {
                return Err(stale());
            }
            self.bound.transition(s, false, now)?;
            self.bound.confirm_tree(s, state.v2.recovered_tree(), now)
        })?;
        worker.actor = WorkerActor::Acp(peer.clone());
        worker.event_cursor = ActorEventCursor::new(
            peer.attempt_epoch,
            peer.context_generation,
            Some(self.bound.session.clone()),
        );
        Ok(())
    }

    async fn replace(
        self: &Arc<Self>,
        runtime: &OrchestrationSupervisor,
        old: &WorkerActor,
    ) -> Result<Link> {
        let WorkerActor::Acp(original) = old else {
            return Err(stale());
        };
        let proof = original.stop_transport().await;
        if !reclaimed(&proof) {
            return Err(stale());
        }
        // A replacement reuses its existing lease. It cannot borrow the
        // initial process's host check, even for the same read-only turn.
        self.current(&runtime.service)?;
        runtime.verify_linux_isolation().await?;
        let plan = self.plan(runtime, old)?;
        let cwd = plan.worktree_cwd.to_str().ok_or_else(stale)?.to_owned();
        let peer = Arc::new(AcpActor::spawn(plan).await?);
        let rx = peer.subscribe();
        let result = async {
            self.resume(&runtime.service, &peer, &cwd).await?;
            runtime.check_renewal_context(
                &WorkerActor::Acp(peer.clone()),
                self.worktree.as_ref(),
                &self.lease,
                &self.bound.claim,
                "acp-v2",
            )?;
            self.install(runtime, old, &peer).await
        }
        .await;
        if let Err(err) = result {
            peer.stop().await;
            return Err(err);
        }
        Ok((WorkerActor::Acp(peer), rx))
    }
}

// Include the time a clean EOF spent waiting in the event queue.
fn timely(started: std::time::Instant) -> bool {
    started.elapsed() < Duration::from_secs(30)
}

fn reclaimed(proof: &ProcessExitProof) -> bool {
    proof.confirmed_exited && proof.liveness == LivenessState::ExitedReclaimed
}

fn verify_lease(
    host: &OrchestrationService,
    s: &OrchestrationStore,
    bound: &Binding,
    lease: &PublishedLease,
    vault: u64,
) -> Result<i64> {
    if !host.is_primary_writer() || host.is_frozen() || s.generation() != host.generation() {
        return Err(stale());
    }
    let guard = lease.original(&bound.claim.dispatch_id)?;
    if guard.delegate.is_some() {
        return Err(stale());
    }
    lease
        .owner
        .as_ref()
        .ok_or_else(stale)?
        .reconnect(host, s, &bound.claim, lease, vault)
}

// Run on the existing event pump. A failed attempt returns to normal
// abnormal-disconnect handling, preserving the original exit uncertainty.
pub(in crate::orchestration) async fn try_reconnect(
    runtime: &OrchestrationSupervisor,
    dispatch: &str,
    old: &WorkerActor,
    env: &AdapterEventEnvelope,
) -> Option<Link> {
    let WorkerActor::Acp(actor) = old else {
        return None;
    };
    let ticket = {
        let workers = runtime.workers.lock().await;
        let worker = workers.get(dispatch)?;
        if !worker.actor.same_actor(old) || worker.claim.dispatch_id != dispatch {
            return None;
        }
        Arc::new(Ticket::begin(runtime, worker, actor, env).ok()?)
    };
    let result = launch_admission::scope(
        runtime.service.clone(),
        ticket.vault,
        billing_admission::launch(None, ticket.replace(runtime, old)),
    )
    .await;
    match result {
        Ok(link) => Some(link),
        Err(_) => {
            let _ = runtime.service.commit(|s| ticket.bound.mark_failed(s));
            None
        }
    }
}

#[cfg(test)]
#[path = "acp_reconnect_tests.rs"]
mod tests;
