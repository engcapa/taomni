//! The supervisor retains the original actor for this entire operation.
//! No runtime lock is held across await. The host invokes this on its
//! blocking pool, never on a UI or transport thread.
use super::{Action, COMMAND, OrchestrationService, Request, Result, Source, Value, denied};
#[cfg(target_os = "macos")]
use crate::orchestration::lease_renewal::source::read_private;
use crate::orchestration::{
    acp_actor::{AcpActor, Process},
    acp_peer::Pin,
    scheduler::ClaimedDispatch,
    service_client::OrchestrationClient,
    supervisor::OrchestrationSupervisor,
    supervisor_actors::WorkerActor,
};
use std::{path::Path, sync::Arc};
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::read_private;

pub(crate) fn execute(
    client: &OrchestrationClient,
    window: &str,
    request: Request,
) -> Result<Value> {
    let owner = client.service();
    let runtime = client.active_supervisor().ok_or_else(denied)?;
    execute_live(owner, &runtime, window, request)
}

pub(in crate::orchestration::acp_actor) fn current(
    actor: &AcpActor,
    owner: &OrchestrationService,
    claim: &ClaimedDispatch,
    lease: &Path,
    binary: &str,
) -> Result<()> {
    if !actor.transport_live() {
        return Err(denied());
    }
    actor.verify_text(owner, claim, lease, None, binary)?;
    let child = actor.child.try_lock().map_err(|_| denied())?;
    let Process::Text(text) = &*child else {
        return Err(denied());
    };
    if text.binding.pin != *actor.peer_pin.as_ref().ok_or_else(denied)? {
        return Err(denied());
    }
    text.binding
        .issuance(owner, claim.epoch as u64, None, read_private)
}

pub(in crate::orchestration::acp_actor) fn execute_live(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    window: &str,
    request: Request,
) -> Result<Value> {
    let vault = owner.capture_request_epoch(COMMAND)?;
    if window != "main"
        || !owner.is_primary_writer()
        || request.generation != owner.generation()
        || !runtime.managed
        || !Arc::ptr_eq(owner, &runtime.service)
    {
        return Err(denied());
    }
    let workers = runtime.workers.try_lock().map_err(|_| denied())?;
    let worker = workers.get(&request.dispatch_id).ok_or_else(denied)?;
    let WorkerActor::Acp(actor) = &worker.actor else {
        return Err(denied());
    };
    let claim = &worker.claim;
    let pin = actor.peer_pin.as_ref().ok_or_else(denied)?;
    if claim.dispatch_id != request.dispatch_id
        || claim.run_id != request.run_id
        || claim.task_id != request.task_id
        || !(1..=super::follow::MAX_TURNS).contains(&claim.epoch)
        || claim.attempt_seq != 1
        || claim.resumed != (claim.epoch > 1)
        || worker.pending_resume.is_some()
        || worker.worktree.is_some()
        || worker.agent_id != "acp-v2"
        || actor.attempt_epoch != 1
        || actor.context_generation != 1
        || !pin.text_only()
        || pin.binding() != request.peer_ref
        || pin != &Pin::configured()?
    {
        return Err(denied());
    }
    let binary = runtime.acp_binary.as_deref().ok_or_else(denied)?;
    let lease = worker.lease_file.as_deref().ok_or_else(denied)?;
    let check = || current(actor, owner, claim, lease, binary);
    check()?;
    let mut state = actor.shared.try_lock().map_err(|_| denied())?;
    if !state.pending_permissions.is_empty()
        || state.active_prompt.is_some()
        || !state.pending_rpc.is_empty()
    {
        return Err(denied());
    }
    let source = Source {
        claim,
        pin,
        vault,
        original: actor.initial_material.get(),
        cursor: &worker.event_cursor,
        session: state.session_id.as_deref().ok_or_else(denied)?,
    };
    // The reader cannot replace or retract a sealed message during this
    // final comparison. A stale process or Vault still invalidates access.
    let result = match &request.action {
        Action::ReadText {} => {
            let store = owner.store_guard()?;
            check()?;
            let view = state
                .v2
                .read_text(|answer| source.read(&store, owner, window, &request, answer))
                .ok_or_else(denied)??;
            check()?;
            view
        }
        Action::FollowText { .. } | Action::FollowContext { .. } => {
            let (receipt, pending) = owner.commit_admitted(COMMAND, vault, |store| {
                check()?;
                let approved = state
                    .v2
                    .read_text(|answer| source.queue(store, owner, window, &request, answer))
                    .ok_or_else(denied)??;
                check()?;
                Ok(approved)
            })?;
            state.v2.queue_text(pending);
            receipt
        }
        Action::ReportText { .. } => {
            let receipt = owner.commit_admitted(COMMAND, vault, |store| {
                check()?;
                let value = state
                    .v2
                    .read_text(|answer| source.finish(store, owner, window, &request, answer))
                    .ok_or_else(denied)??;
                check()?;
                Ok(value)
            })?;
            state.v2.clear_text();
            receipt
        }
    };
    let _guard = owner.authority_guard(COMMAND, vault)?;
    Ok(result)
}
