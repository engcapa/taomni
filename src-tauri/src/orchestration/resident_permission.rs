//! Recover a missed provider decision only for the exact responder on
//! the same live ACP v1, Codex or Claude Code transport. No hibernation or process restart.
use super::*;
use crate::orchestration::{
    launch_admission::COMMAND, store::OrchestrationStore, supervisor_lease::PublishedLease,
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

pub(in crate::orchestration) fn withdraw(
    s: &mut OrchestrationStore,
    claim: &ClaimedDispatch,
    id: &str,
    now: i64,
    claude: bool,
) -> Result<bool> {
    // A notification can be a reply receipt or a cancellation. Never
    // turn it into successful delivery or overwrite an in-flight receipt.
    if s.conn.is_autocommit() {
        return Err(stale());
    }
    let n=s.conn.execute(
        "UPDATE approvals SET state='expired',version=version+1,canonical_args_json=NULL
           WHERE id=?1 AND dispatch_id=?2 AND task_id=?3 AND run_id=?4
           AND request_binding=CAST(?5 AS TEXT) AND consumed_at IS NULL
           AND state IN ('open','allowed','denied') AND command GLOB 'provider.*'
           AND json_extract(action_binding_json,'$.acpResident') IS NULL
           AND ((?7=0 AND command IN
             ('provider.item/commandExecution/requestApproval','provider.item/fileChange/requestApproval')
             AND json_extract(action_binding_json,'$.codexResident.phase')='waiting'
             AND json_extract(action_binding_json,'$.codexResident.generation')=?6
             AND json_extract(action_binding_json,'$.claudeResident') IS NULL)
             OR (?7=1 AND json_extract(action_binding_json,'$.claudeResident.phase')='waiting'
             AND json_extract(action_binding_json,'$.claudeResident.generation')=?6
             AND json_extract(action_binding_json,'$.codexResident') IS NULL))",
        params![id,claim.dispatch_id,claim.task_id,claim.run_id,claim.epoch,s.generation(),claude]
    ).map_err(|_|stale())?;
    if n == 1 {
        record::block(s, claim, id, now)?;
    }
    Ok(n == 1)
}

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
    runtime.managed
        && match &worker.actor {
            WorkerActor::Acp(actor) => actor.resident_only(),
            WorkerActor::Codex(_) | WorkerActor::Claude(_) => true,
            _ => false,
        }
}

fn context(
    host: &OrchestrationService,
    store: &OrchestrationStore,
    worker: &ActiveWorker,
    request: &PendingPermission,
) -> Result<(record::Origin, i64)> {
    let (physical, accepted_turn) = match &worker.actor {
        WorkerActor::Acp(actor) if actor.resident_only() => {
            (actor.resident_identity(request)?, None)
        }
        WorkerActor::Claude(actor) => (
            actor.resident_identity(request)?,
            Some(request.key.turn_ref.clone().ok_or_else(stale)?),
        ),
        WorkerActor::Codex(actor) => (
            actor.resident_identity(request)?,
            Some(request.key.turn_ref.clone().ok_or_else(stale)?),
        ),
        _ => return Err(stale()),
    };
    if worker.pending_resume.is_some() {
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
            physical,
            accepted_turn,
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

    // Executed by the actual native writer after any queue delay. Do not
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

    async fn send(self: Arc<Self>, actor: &WorkerActor) -> Result<()> {
        let check = self.clone();
        let request = self.request.clone();
        let connection = self.origin.physical.clone();
        let allow = self.sending.allow;
        let result = match actor {
            WorkerActor::Acp(actor) => {
                actor
                    .answer_resident(request, connection, allow, move || check.admitted().is_ok())
                    .await
            }
            WorkerActor::Claude(actor) => {
                actor
                    .answer_resident(request, connection, allow, move || check.admitted().is_ok())
                    .await
            }
            WorkerActor::Codex(actor) => {
                actor
                    .answer_resident(request, connection, allow, move || check.admitted().is_ok())
                    .await
            }
            _ => Err(stale()),
        };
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
    let actor = &candidate.actor;
    // A delayed writer must not pin the global worker table. Serialize the
    // live and ledger paths on this physical actor and recheck after the
    // wait. Keep the original key registered until the outcome is known.
    let _answer = match actor {
        WorkerActor::Acp(a) => a.resident_answers.lock().await,
        WorkerActor::Codex(a) => a.resident_answers.lock().await,
        WorkerActor::Claude(a) => a.resident_answers.lock().await,
        _ => return Err(stale()),
    };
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
            || !match actor {
                WorkerActor::Acp(a) => a.transport_live(),
                WorkerActor::Codex(a) => a.transport_live(),
                WorkerActor::Claude(a) => a.transport_live(),
                _ => false,
            }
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
