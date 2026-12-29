//! Recover a missed provider decision only for the exact responder on
//! the same resident ACP v1 transport. No hibernation or process restart.
use super::*;
use crate::orchestration::{
    acp_actor::AcpActor, launch_admission::COMMAND, store::OrchestrationStore,
    supervisor_lease::PublishedLease,
};
use serde_json::Value;
#[cfg(test)]
#[path = "resident_permission_hosted.rs"]
mod hosted;
#[path = "resident_projection.rs"]
mod projection;
#[path = "resident_record.rs"]
mod record;
#[cfg(test)]
#[path = "resident_permission_tests.rs"]
mod tests;
#[path = "resident_watch.rs"]
pub(in crate::orchestration) mod watch;

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Clone, Copy)]
pub(in crate::orchestration) enum Source {
    Live(bool),
    Ledger(i64),
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.permissionNotPending",
    )
}

pub(super) fn supported(runtime: &OrchestrationSupervisor, worker: &ActiveWorker) -> bool {
    runtime.managed && matches!(&worker.actor,WorkerActor::Acp(actor) if actor.resident_only())
}

fn context(
    host: &OrchestrationService,
    store: &OrchestrationStore,
    worker: &ActiveWorker,
    request: &PendingPermission,
) -> Result<(record::Origin, i64)> {
    let WorkerActor::Acp(actor) = &worker.actor else {
        return Err(stale());
    };
    if worker.pending_resume.is_some() || !actor.resident_only() {
        return Err(stale());
    }
    let file = worker.lease_file.as_ref().ok_or_else(stale)?;
    let owner = file.owner.as_ref().ok_or_else(stale)?;
    let (now, cli, delegate) =
        owner.resident_permission(host, store, &worker.claim, &worker.agent_id, file)?;
    Ok((
        record::Origin {
            claim: worker.claim.clone(),
            agent: worker.agent_id.clone(),
            physical: actor.resident_identity(request)?,
            instance: host.instance_id().into(),
            session: request.key.session_ref.clone(),
            vault: owner.resident_vault(),
            cli,
            delegate,
        },
        now,
    ))
}

// Called inside the same transaction as creation of the original approval.
pub(super) fn bind(
    runtime: &OrchestrationSupervisor,
    s: &mut OrchestrationStore,
    worker: &ActiveWorker,
    request: &PendingPermission,
    plan: &OperationPlan,
    id: &str,
) -> Result<()> {
    if !supported(runtime, worker) {
        return Ok(());
    }
    let (source, now) = context(&runtime.service, s, worker, request)?;
    record::attach(s, &source, id, plan, now)
}

struct Candidate {
    actor: WorkerActor,
    claim: ClaimedDispatch,
    agent: String,
    key: PermissionKey,
    worktree: Option<ProvisionedWorktree>,
    lease: PublishedLease,
}

impl Candidate {
    fn capture(
        runtime: &OrchestrationSupervisor,
        worker: &ActiveWorker,
        id: &str,
        expected: Option<WorkerActor>,
    ) -> Result<Self> {
        if !supported(runtime, worker)
            || worker.pending_resume.is_some()
            || expected
                .as_ref()
                .is_some_and(|a| !worker.actor.same_actor(a))
        {
            return Err(stale());
        }
        Ok(Self {
            actor: worker.actor.clone(),
            claim: worker.claim.clone(),
            agent: worker.agent_id.clone(),
            key: worker.approval_keys.get(id).ok_or_else(stale)?.clone(),
            lease: worker.lease_file.clone().ok_or_else(stale)?,
            worktree: worker.worktree.clone(),
        })
    }

    fn verify(&self, runtime: &OrchestrationSupervisor) -> Result<()> {
        let owner = self.lease.owner.as_ref().ok_or_else(stale)?;
        owner.with_resident_login(|| {
            runtime.check_renewal_context(
                &self.actor,
                self.worktree.as_ref(),
                &self.lease,
                &self.claim,
                &self.agent,
            )
        })
    }

    fn owns(&self, worker: &ActiveWorker, id: &str) -> bool {
        self.actor.same_actor(&worker.actor)
            && self.claim == worker.claim
            && self.agent == worker.agent_id
            && worker.pending_resume.is_none()
            && worker.approval_keys.get(id) == Some(&self.key)
            && worker
                .lease_file
                .as_ref()
                .is_some_and(|f| f.as_ref() == self.lease.as_ref())
    }
}

struct Delivery {
    id: String,
    host: Arc<OrchestrationService>,
    lease: PublishedLease,
    origin: record::Origin,
    request: PendingPermission,
    sending: record::Sending,
}

impl Delivery {
    fn reserve(
        runtime: &OrchestrationSupervisor,
        worker: &ActiveWorker,
        candidate: &Candidate,
        id: &str,
        source: Source,
    ) -> Result<Self> {
        let request = worker
            .actor
            .pending_permissions()
            .into_iter()
            .find(|p| p.key == candidate.key)
            .ok_or_else(stale)?;
        let lease = worker.lease_file.clone().ok_or_else(stale)?;
        let vault = lease.owner.as_ref().ok_or_else(stale)?.resident_vault();
        let host = runtime.service.clone();
        let (origin, sending) = host.commit_admitted(COMMAND, vault, |s| {
            let (origin, now) = context(&host, s, worker, &request)?;
            let sending = record::begin(s, &origin, id, &request, source, now)?;
            Ok((origin, sending))
        })?;
        Ok(Self {
            id: id.to_owned(),
            host,
            origin,
            sending,
            request,
            lease,
        })
    }

    // Executed by the actual ACP writer after any queue delay. Do not
    // retain a database or Vault lock over a potentially blocked pipe.
    fn admitted(&self) -> Result<()> {
        let host = &self.host;
        let o = &self.origin;
        let s = host.store_guard()?;
        let _permit = host.authority_guard(COMMAND, o.vault)?;
        let owner = self.lease.owner.as_ref().ok_or_else(stale)?;
        let (now, cli, delegate) =
            owner.resident_permission(host, &s, &o.claim, &o.agent, &self.lease)?;
        if cli != o.cli || delegate != o.delegate || o.instance != host.instance_id() {
            return Err(stale());
        }
        self.sending.validate(&s, o, &self.id, &self.request, now)
    }

    async fn send(self: Arc<Self>, actor: &Arc<AcpActor>) -> Result<()> {
        let check = self.clone();
        let result = actor
            .answer_resident(
                self.request.clone(),
                self.origin.physical.clone(),
                self.sending.allow,
                move || check.admitted().is_ok(),
            )
            .await;
        // A lost receipt leaves Writing visible as uncertain. Consumption
        // already committed, so neither a lag nor a restart can resend it.
        self.host.commit(|s| {
            self.sending
                .finish(s, &self.origin, &self.id, result.is_ok(), now_ms())
        })?;
        result
    }
}

pub(in crate::orchestration) async fn deliver(
    runtime: &OrchestrationSupervisor,
    dispatch: &str,
    id: &str,
    expected: Option<WorkerActor>,
    source: Source,
) -> Result<()> {
    let candidate = {
        let workers = runtime.workers.lock().await;
        let worker = workers.get(dispatch).ok_or_else(stale)?;
        Candidate::capture(runtime, worker, id, expected)?
    };
    let WorkerActor::Acp(actor) = &candidate.actor else {
        return Err(stale());
    };
    // A delayed writer must not pin the global worker table. Serialize the
    // live and ledger paths on this physical actor and recheck after the
    // wait. Keep the original key registered until the outcome is known.
    let _answer = actor.resident_answers.lock().await;
    let checked = candidate.verify(runtime);
    let reserved = {
        let workers = runtime.workers.lock().await;
        let worker = workers
            .get(dispatch)
            .filter(|w| candidate.owns(w, id))
            .ok_or_else(stale)?;
        checked.and_then(|_| Delivery::reserve(runtime, worker, &candidate, id, source))
    };
    let result = match reserved {
        Ok(delivery) => Arc::new(delivery).send(actor).await,
        Err(error) => {
            let _ = runtime
                .service
                .commit(|s| record::block(s, &candidate.claim, id, now_ms()));
            Err(error)
        }
    };
    // Do not stop a new turn if an earlier permission was withdrawn
    // before consumption. A failed send always requires reconciliation.
    let stop = result.is_err()
        && (actor
            .pending_permissions()
            .iter()
            .any(|p| p.key == candidate.key)
            || !actor.transport_live()
            || matches!(&result,Err(e) if e.code==ErrorCode::EffectUnknown));
    // Preserve the key until the failing worker has actually been
    // fenced. A queued event must not reopen the same native RPC.
    if !stop {
        let mut workers = runtime.workers.lock().await;
        if let Some(worker) = workers.get_mut(dispatch).filter(|w| candidate.owns(w, id)) {
            worker.approval_keys.remove(id);
        }
    }
    drop(_answer);
    if stop {
        let _ = runtime
            .handle_abnormal_disconnect(
                dispatch,
                "provider_approval_delivery_unknown",
                Some(&candidate.actor),
            )
            .await;
    }
    result
}
