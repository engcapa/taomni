//! The supervisor retains the original actor for this entire operation.
//! No runtime lock is held across await. The host invokes this on its
//! blocking pool, never on a UI or transport thread.
use super::{Action, COMMAND, OrchestrationService, Request, Result, Source, Value, denied, turn};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::orchestration::lease_renewal::source::read_private;
use crate::orchestration::{
    acp_actor::{AcpActor, Process},
    acp_peer::Pin,
    scheduler::ClaimedDispatch,
    service_client::OrchestrationClient,
    supervisor::OrchestrationSupervisor,
    supervisor_actors::WorkerActor,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
#[cfg(windows)]
use taomni_profile_locks::windows_private_files::read_private;

pub(crate) fn execute(
    client: &OrchestrationClient,
    window: &tauri::WebviewWindow,
    epoch: u64,
    request: Request,
) -> Result<Value> {
    use tauri_plugin_dialog::DialogExt;
    let owner = client.service();
    if window.label() != "main" || epoch != owner.capture_request_epoch(COMMAND)? {
        return Err(denied());
    }
    let runtime = client.active_supervisor().ok_or_else(denied)?;
    if matches!(
        request.action,
        Action::PickTurnWorkspace { .. }
            | Action::PickTurnSources { .. }
            | Action::PickTurnJsonl { .. }
            | Action::PickTurnNdjson { .. }
            | Action::PickTurnTsv { .. }
            | Action::PickTurnTables { .. }
            | Action::PickTurnQuotedTables { .. }
            | Action::PickTurnColumns { .. }
            | Action::PickTurnObjects { .. }
            | Action::PickTurnRecords { .. }
    ) {
        let types = match request.action {
            Action::PickTurnSources { .. } => turn::SOURCE_TYPES,
            Action::PickTurnJsonl { .. } => turn::JSONL_TYPES,
            Action::PickTurnNdjson { .. } => turn::NDJSON_TYPES,
            Action::PickTurnTsv { .. } => turn::TSV_TYPES,
            Action::PickTurnTables { .. } | Action::PickTurnQuotedTables { .. } => {
                turn::TABLE_TYPES
            }
            Action::PickTurnRecords { .. }
            | Action::PickTurnObjects { .. }
            | Action::PickTurnColumns { .. } => turn::RECORD_TYPES,
            _ => turn::PROSE_TYPES,
        };
        pick_workspace_live(owner, &runtime, window.label(), request, |root| {
            window
                .dialog()
                .file()
                .set_parent(window)
                .set_directory(root)
                .add_filter("UTF-8", types)
                .blocking_pick_files()
                .map(|files| {
                    if !(2..=8).contains(&files.len()) {
                        return Err(denied());
                    }
                    files
                        .into_iter()
                        .map(|file| file.into_path().map_err(|_| denied()))
                        .collect::<Result<Vec<_>>>()
                })
                .transpose()
        })
    } else if matches!(
        request.action,
        Action::PickTurnFile { .. } | Action::PickFollowingFile { .. }
    ) {
        pick_live(owner, &runtime, window.label(), request, |root| {
            window
                .dialog()
                .file()
                .set_parent(window)
                .set_directory(root)
                .add_filter("UTF-8", turn::PROSE_TYPES)
                .blocking_pick_file()
                .map(|file| file.into_path().map_err(|_| denied()))
                .transpose()
        })
    } else {
        execute_live(owner, &runtime, window.label(), request)
    }
}

// Keep the OS picker outside the runtime, store and Vault locks. Never
// accept any path or bytes from a command argument, CLI or worker.
pub(in crate::orchestration::acp_actor) fn pick_live(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    window: &str,
    request: Request,
    choose: impl FnOnce(&Path) -> Result<Option<PathBuf>>,
) -> Result<Value> {
    if !matches!(
        request.action,
        Action::PickTurnFile { .. } | Action::PickFollowingFile { .. }
    ) {
        return Err(denied());
    }
    pick_checked(owner, runtime, window, request, choose, |original, path| {
        original.capture(owner, &path)
    })
}

pub(in crate::orchestration::acp_actor) fn pick_workspace_live(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    window: &str,
    request: Request,
    choose: impl FnOnce(&Path) -> Result<Option<Vec<PathBuf>>>,
) -> Result<Value> {
    let capture = match &request.action {
        Action::PickTurnWorkspace { .. } => turn::Permit::capture_workspace,
        Action::PickTurnSources { .. } => turn::Permit::capture_sources,
        Action::PickTurnJsonl { .. } => turn::Permit::capture_jsonl,
        Action::PickTurnNdjson { .. } => turn::Permit::capture_ndjson,
        Action::PickTurnTsv { .. } => turn::Permit::capture_tsv,
        Action::PickTurnTables { .. } => turn::Permit::capture_tables,
        Action::PickTurnQuotedTables { .. } => turn::Permit::capture_quoted_tables,
        Action::PickTurnRecords { .. } => turn::Permit::capture_records,
        Action::PickTurnColumns { .. } => turn::Permit::capture_columns,
        Action::PickTurnObjects { .. } => turn::Permit::capture_objects,
        _ => return Err(denied()),
    };
    pick_checked(
        owner,
        runtime,
        window,
        request,
        choose,
        |original, paths| capture(original, owner, &paths),
    )
}

fn pick_checked<T>(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    window: &str,
    request: Request,
    choose: impl FnOnce(&Path) -> Result<Option<T>>,
    capture: impl FnOnce(&turn::Permit, T) -> Result<turn::Preview>,
) -> Result<Value> {
    let permit = || {
        with_current(owner, runtime, window, &request, |source, v2, check| {
            let store = owner.store_guard()?;
            check()?;
            let bound = v2
                .read_text(|answer| source.turn_permit(&store, owner, window, &request, answer))
                .ok_or_else(denied)??;
            check()?;
            Ok(bound)
        })
    };
    let original = permit()?;
    turn::exclusive(owner, || {
        let Some(path) = choose(original.root())? else {
            return Ok(Value::Null);
        };
        if !original.matches(&permit()?, owner) {
            return Err(denied());
        }
        let preview = capture(&original, path)?;
        with_current(owner, runtime, window, &request, |source, v2, check| {
            let store = owner.store_guard()?;
            check()?;
            let bound = v2
                .read_text(|answer| source.turn_permit(&store, owner, window, &request, answer))
                .ok_or_else(denied)??;
            let result = preview.publish(owner, &bound, &request.revision)?;
            check()?;
            Ok(result)
        })
    })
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

fn with_current<T>(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    window: &str,
    request: &Request,
    run: impl FnOnce(&Source<'_>, &mut super::super::v2::State, &dyn Fn() -> Result<()>) -> Result<T>,
) -> Result<T> {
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
    let session = state.session_id.clone().ok_or_else(denied)?;
    let source = Source {
        claim,
        pin,
        vault,
        original: actor.initial_material.get(),
        cursor: &worker.event_cursor,
        process: &actor.stopped,
        session: &session,
    };
    let result = run(&source, &mut state.v2, &check)?;
    let _guard = owner.authority_guard(COMMAND, vault)?;
    Ok(result)
}

pub(in crate::orchestration::acp_actor) fn execute_live(
    owner: &Arc<OrchestrationService>,
    runtime: &OrchestrationSupervisor,
    window: &str,
    request: Request,
) -> Result<Value> {
    with_current(owner, runtime, window, &request, |source, v2, check| {
        let vault = source.vault;
        // The reader cannot replace or retract a sealed message during this
        // final comparison. A stale process or Vault still invalidates access.
        let result = match &request.action {
            Action::ReadText {} => {
                let store = owner.store_guard()?;
                check()?;
                let view = v2
                    .read_text(|answer| source.read(&store, owner, window, &request, answer))
                    .ok_or_else(denied)??;
                check()?;
                view
            }
            Action::PickTurnFile { .. }
            | Action::PickFollowingFile { .. }
            | Action::PickTurnWorkspace { .. }
            | Action::PickTurnSources { .. }
            | Action::PickTurnJsonl { .. }
            | Action::PickTurnNdjson { .. }
            | Action::PickTurnTsv { .. }
            | Action::PickTurnTables { .. }
            | Action::PickTurnQuotedTables { .. }
            | Action::PickTurnColumns { .. }
            | Action::PickTurnObjects { .. }
            | Action::PickTurnRecords { .. } => return Err(denied()),
            Action::DismissTurnFile { release, .. } => {
                let store = owner.store_guard()?;
                let bound = v2
                    .read_text(|answer| source.turn_permit(&store, owner, window, &request, answer))
                    .ok_or_else(denied)??;
                check()?;
                bound.discard(owner, release)?;
                serde_json::json!({"dismissed":true})
            }
            Action::FollowText { .. }
            | Action::FollowContext { .. }
            | Action::FollowTurnFile { .. }
            | Action::FollowTurnWorkspace { .. }
            | Action::FollowTurnSources { .. }
            | Action::FollowTurnJsonl { .. }
            | Action::FollowTurnNdjson { .. }
            | Action::FollowTurnTsv { .. }
            | Action::FollowTurnTables { .. }
            | Action::FollowTurnQuotedTables { .. }
            | Action::FollowTurnColumns { .. }
            | Action::FollowTurnObjects { .. }
            | Action::FollowTurnRecords { .. } => {
                let (receipt, pending) = owner.commit_admitted(COMMAND, vault, |store| {
                    check()?;
                    let approved = v2
                        .read_text(|answer| source.queue(store, owner, window, &request, answer))
                        .ok_or_else(denied)??;
                    check()?;
                    Ok(approved)
                })?;
                v2.queue_text(pending);
                receipt
            }
            Action::ReportText { .. } => {
                let receipt = owner.commit_admitted(COMMAND, vault, |store| {
                    check()?;
                    let value = v2
                        .read_text(|answer| source.finish(store, owner, window, &request, answer))
                        .ok_or_else(denied)??;
                    check()?;
                    Ok(value)
                })?;
                v2.clear_text();
                receipt
            }
        };
        Ok(result)
    })
}
