//! Continuous Rust orchestration supervisor (§4.1–§4.4, §5.1 / TASK-05, TASK-09a, R3-01/02/07).
//!
//! Drives the complete real execution lifecycle:
//! - claim_next (fresh OR resumed) -> isolated named-branch worktree (or adopts pre-provisioned race worktree)
//! - scoped proxy lease (0600 private file, never argv)
//! - strict wake delivery states: `queued` -> `delivering` -> `delivered` (after send succeeds) OR `delivery_unknown`
//! - full cleanup + `record_start_failure` on worktree/dir/lease/spawn failures (never leaking slots)
//! - native permission <-> SQLite Approval ticket -> real ForegroundEnded idle -> artifact integrity verification
//!   (quarantining on Partial/incomplete preservation!) -> stop with exit proof -> `confirm_stop` -> `Run.settled`.

use super::actor_io::{PendingPermission, PermissionDecision, PermissionKey, ProcessExitProof};
use super::adapters::LivenessState;
use super::approval::OperationPlan;
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::ClaimedDispatch;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor_actors::WorkerActor;
use super::supervisor_events::ensure_current_event;
use super::worktree_mgr::{ProvisionedWorktree, WorktreeManager};
use rusqlite::params;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub struct SupervisorConfig {
    pub claude_binary: String,
    pub cli_binary: Option<PathBuf>,
    pub worktree_base_dir: PathBuf,
    pub default_repo_root: Option<PathBuf>,
    pub proxy_url: Option<String>,
}

pub(super) struct ActiveWorker {
    pub(super) claim: ClaimedDispatch,
    pub(super) event_cursor: super::actor_event_cursor::ActorEventCursor,
    pub(super) agent_id: String,
    pub(super) actor: WorkerActor,
    pub(super) initial_rx:
        Option<tokio::sync::broadcast::Receiver<super::adapters::AdapterEventEnvelope>>,
    pub(super) worktree: Option<ProvisionedWorktree>,
    pub(super) lease_file: Option<PathBuf>,
    pub(super) approval_keys: HashMap<String, PermissionKey>,
    pub(super) pump_spawned: bool,
}

/// Hash the exact native request identity together with its original arguments.
fn provider_permission_args(perm: &PendingPermission) -> serde_json::Value {
    json!({
        "actorGeneration": perm.key.actor_generation,
        "requestId": perm.raw_request_id,
        "session": perm.key.session_ref,
        "turn": perm.key.turn_ref,
        "toolCallId": perm.key.tool_call_id,
        "input": perm.tool_input,
    })
}

/// Manages active provider actors (Claude Code, Codex, ACP), scoped leases, worktrees, and scheduling ticks.
pub struct OrchestrationSupervisor {
    pub(super) service: Arc<OrchestrationService>,
    pub(super) worktrees: Arc<WorktreeManager>,
    pub(super) config: SupervisorConfig,
    pub(super) codex_binary: Option<String>,
    pub(super) managed: bool,
    pub(super) acp_binary: Option<String>,
    pub(super) workers: Mutex<HashMap<String, ActiveWorker>>,
}

impl OrchestrationSupervisor {
    pub fn new(service: Arc<OrchestrationService>, config: SupervisorConfig) -> Self {
        Self {
            service,
            worktrees: Arc::new(WorktreeManager::default()),
            config,
            codex_binary: None,
            acp_binary: None,
            managed: true,
            workers: Mutex::new(HashMap::new()),
        }
    }

    /// Standalone protocol fixtures have no running IPC listener.
    #[cfg(test)]
    pub(super) fn fixture(service: Arc<OrchestrationService>, config: SupervisorConfig) -> Self {
        Self {
            managed: false,
            ..Self::new(service, config)
        }
    }

    pub fn with_provider_binaries(
        mut self,
        codex_binary: Option<String>,
        acp_binary: Option<String>,
    ) -> Self {
        self.codex_binary = codex_binary;
        self.acp_binary = acp_binary;
        self
    }

    pub(crate) fn service(&self) -> &Arc<OrchestrationService> {
        &self.service
    }

    pub(super) async fn owns_actor(&self, dispatch_id: &str, actor: &WorkerActor) -> bool {
        self.workers
            .lock()
            .await
            .get(dispatch_id)
            .is_some_and(|w| w.actor.same_actor(actor))
    }

    pub(crate) async fn worker_actor_and_agent(
        &self,
        dispatch_id: &str,
    ) -> Option<(WorkerActor, String)> {
        let workers = self.workers.lock().await;
        workers
            .get(dispatch_id)
            .map(|w| (w.actor.clone(), w.agent_id.clone()))
    }

    /// Execute one scheduling step: claim an eligible ready or resumed task.
    pub async fn tick_claim_and_launch(
        &self,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        if self.service.is_frozen() || self.service.is_read_only() {
            return Ok(None);
        }
        let Some(claim) = self.service.commit(|s| s.claim_next(now_ms()))? else {
            return Ok(None);
        };
        if claim.resumed {
            self.launch_resumed_dispatch(claim).await
        } else {
            self.launch_fresh_dispatch(claim).await
        }
    }

    pub(crate) async fn take_unpumped_worker(
        &self,
        dispatch_id: &str,
    ) -> Option<(
        WorkerActor,
        String,
        tokio::sync::broadcast::Receiver<super::adapters::AdapterEventEnvelope>,
    )> {
        let mut workers = self.workers.lock().await;
        let w = workers.get_mut(dispatch_id)?;
        if w.pump_spawned {
            return None;
        }
        w.pump_spawned = true;
        let rx = w.initial_rx.take().unwrap_or_else(|| w.actor.subscribe());
        Some((w.actor.clone(), w.agent_id.clone(), rx))
    }

    pub(crate) async fn dispatch_id_for_approval(&self, approval_id: &str) -> Option<String> {
        let workers = self.workers.lock().await;
        for (did, w) in workers.iter() {
            if w.approval_keys.contains_key(approval_id) {
                return Some(did.clone());
            }
        }
        None
    }

    pub(crate) async fn active_dispatch_ids(&self) -> Vec<String> {
        self.workers.lock().await.keys().cloned().collect()
    }

    pub async fn sync_pending_permissions(
        &self,
        dispatch_id: &str,
        owner_label: &str,
    ) -> Result<Vec<(String, String)>, OrchestrationError> {
        let mut workers = self.workers.lock().await;
        let Some(worker) = workers.get_mut(dispatch_id) else {
            return Ok(vec![]);
        };
        let mut opened = Vec::new();
        for perm in worker.actor.pending_permissions() {
            if worker.approval_keys.values().any(|k| k == &perm.key) {
                continue;
            }
            let plan = OperationPlan {
                run_id: worker.claim.run_id.clone(),
                task_id: worker.claim.task_id.clone(),
                dispatch_id: dispatch_id.to_string(),
                target_id: perm.tool_name.clone(),
                command: format!("provider.{}", perm.tool_name),
                canonical_args: provider_permission_args(&perm),
                person_only: false,
                owner_label: owner_label.to_string(),
                preview: json!({
                    "summary": format!("Allow provider tool {}", perm.tool_name),
                    "target": perm.tool_name,
                    "branch": worker.worktree.as_ref().map(|w| w.branch.as_str()).unwrap_or("main")
                }),
                expires_at_ms: Some(now_ms() + 300_000),
            };
            let (appr_id, hash, _) = self.service.commit(|s| {
                ensure_current_event(s, dispatch_id, worker.claim.epoch)?;
                s.create_approval(&plan, now_ms())
            })?;
            worker.approval_keys.insert(appr_id.clone(), perm.key);
            opened.push((appr_id, hash));
        }
        Ok(opened)
    }

    pub async fn relay_approval_decision(
        &self,
        dispatch_id: &str,
        approval_id: &str,
        allow: bool,
    ) -> Result<(), OrchestrationError> {
        let mut workers = self.workers.lock().await;
        let worker = workers.get_mut(dispatch_id).ok_or_else(|| {
            OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.dispatchNotFound")
        })?;
        let key = worker
            .approval_keys
            .get(approval_id)
            .cloned()
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.permissionNotPending",
                )
            })?;
        let actor = worker.actor.clone();
        let epoch = worker.claim.epoch;
        let pending = actor
            .pending_permissions()
            .into_iter()
            .find(|perm| perm.key == key)
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.permissionNotPending",
                )
            })?;
        self.service.commit(|s| {
            ensure_current_event(s, dispatch_id, epoch)?;
            if allow {
                s.consume_approval_bound(
                    approval_id,
                    &format!("provider.{}", pending.tool_name),
                    &pending.tool_name,
                    &provider_permission_args(&pending),
                    Some(dispatch_id),
                    false,
                    now_ms(),
                )?;
            }
            Ok(())
        })?;
        worker.approval_keys.remove(approval_id);
        // Keep the captured actor from being replaced while relaying the
        // bound answer. Never wait indefinitely on a failed native pipe.
        let decision = if allow {
            PermissionDecision::AllowOnce {
                updated_input: None,
            }
        } else {
            PermissionDecision::DenyOnce {
                message: "denied by supervisor approval".into(),
            }
        };
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            actor.answer_permission(&key, decision),
        )
        .await
        .unwrap_or_else(|_| {
            Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.providerWriteFailed",
            ))
        });
        drop(workers);
        if result.is_err() && self.owns_actor(dispatch_id, &actor).await {
            let _ = self
                .handle_abnormal_disconnect(dispatch_id, "provider_approval_delivery_unknown")
                .await;
        }
        result
    }

    pub(crate) fn dispatch_state(&self, dispatch_id: &str) -> String {
        self.service
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT state FROM dispatches WHERE id = ?1",
                        [dispatch_id],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap_or_default()
    }

    /// Handle unexpected actor disconnect/exit while dispatch is still `starting`/`active` (R3-07):
    /// revoke leases, expire open approvals, mark session unverifiable, fence/abandon dispatch,
    /// and stop any leftover process tree cleanly without leaving dispatch stuck `active` forever!
    pub(crate) async fn handle_abnormal_disconnect(
        &self,
        dispatch_id: &str,
        reason: &str,
    ) -> Result<ProcessExitProof, OrchestrationError> {
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let worker = self.workers.lock().await.remove(dispatch_id);
        let (proof, run_id) = if let Some(w) = worker {
            if let Some(ref f) = w.lease_file {
                let _ = std::fs::remove_file(f);
            }
            let p = w.actor.stop().await;
            (p, Some(w.claim.run_id))
        } else {
            (
                ProcessExitProof {
                    pid: None,
                    confirmed_exited: false,
                    exit_code: None,
                    liveness: LivenessState::Unverifiable,
                },
                None,
            )
        };
        let recorded = self.service.commit(|s| {
            let state: String = s
                .conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id=?1",
                    [dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| super::scheduler::store_err("disconnect dispatch state", e))?;
            if matches!(state.as_str(), "fenced" | "settled") {
                return Ok(());
            }
            let now = now_ms();
            s.abandon_dispatch(dispatch_id, now)?;
            s.append_event(
                run_id.as_deref(),
                dispatch_id,
                1,
                "dispatch.disconnected_unverifiable",
                &json!({
                    "dispatchId": dispatch_id,
                    "reason": reason,
                    "confirmedExited": proof.confirmed_exited
                }),
                now,
            )
            .map_err(|e| super::scheduler::store_msg_err(&e))?;
            Ok(())
        });
        if proof.confirmed_exited {
            self.remove_terminal_provider_home(dispatch_id);
        }
        if recorded.is_err() {
            self.service.shutdown();
        }
        recorded?;
        Ok(proof)
    }

    /// Snapshot current worktree artifacts when a resident actor finishes a turn without `worker.done`
    /// so user/agent edits remain preserved on disk and in `worktree_artifacts` (R4-08).
    pub(crate) async fn preserve_resident_checkpoint(&self, dispatch_id: &str) {
        let wt_and_task = {
            let workers = self.workers.lock().await;
            workers
                .get(dispatch_id)
                .and_then(|w| w.worktree.clone().map(|wt| (wt, w.claim.task_id.clone())))
        };
        if let Some((wt, task_id)) = wt_and_task {
            if wt.worktree_path.exists() {
                let _ = self.worktrees.preserve_attempt_artifacts(
                    &self.service,
                    &wt,
                    &task_id,
                    dispatch_id,
                    now_ms(),
                );
            }
        }
    }

    /// Remove a resident actor handle after clean hibernation exit while preserving worktree & session
    /// so a future wake can resume via Path B (`--resume` / `thread/resume`, R4-08).
    pub(crate) async fn detach_hibernated_worker(&self, dispatch_id: &str, exit_code: Option<i32>) {
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let worker = self.workers.lock().await.remove(dispatch_id);
        let proof = if let Some(w) = worker {
            if let Some(ref f) = w.lease_file {
                let _ = std::fs::remove_file(f);
            }
            let proof = w.actor.stop().await;
            if proof.confirmed_exited
                && let Some(ref wt) = w.worktree
                && wt.worktree_path.exists()
            {
                let _ = self.worktrees.preserve_attempt_artifacts(
                    &self.service,
                    wt,
                    &w.claim.task_id,
                    dispatch_id,
                    now_ms(),
                );
            }
            Some((proof, w.claim.epoch))
        } else {
            None
        };
        // EOF and an optional provider exit-code event are not OS proof. A
        // hibernated session may be resumed only after the owned tree stopped
        // cleanly. Unknown or nonzero exit must fence the old attempt.
        if !proof
            .as_ref()
            .is_some_and(|(p, _)| p.confirmed_exited && p.exit_code == Some(0))
            || exit_code.is_some_and(|code| code != 0)
        {
            let _ = self
                .service
                .commit(|s| s.abandon_dispatch(dispatch_id, now_ms()).map(|_| ()));
            if proof.is_some_and(|(p, _)| p.confirmed_exited) {
                self.remove_terminal_provider_home(dispatch_id);
            }
            return;
        }
        let Some((_, epoch)) = proof else { return };
        let recorded = self.service.commit(|s| {
            let changed = s.conn.execute(
                "UPDATE sessions SET liveness='exited_recoverable',foreground_state='hibernated',updated_at=?3
                 WHERE dispatch_id=?1 AND context_generation=?2
                   AND EXISTS(SELECT 1 FROM dispatches d WHERE d.id=?1 AND d.epoch=?2 AND d.slot_held=0
                       AND d.state IN ('active','stopping'))",
                params![dispatch_id, epoch, now_ms()],
            ).map_err(|e|super::scheduler::store_err("persist detached exit proof",e))?;
            if changed == 0 { return Ok(()) }
            // R5-05: Invalidate hibernated process's mailbox consumer generation on detach.
            s.rotate_mailbox_consumer(dispatch_id)?;
            if let Ok(tid) = s.conn.query_row(
                "SELECT task_id FROM dispatches WHERE id = ?1",
                [dispatch_id],
                |r| r.get::<_, String>(0),
            ) {
                s.rotate_mailbox_consumer(&tid)?;
            }
            Ok(())
        });
        if recorded.is_err() {
            self.service.shutdown();
        }
    }

    /// R4-08: Handle classified actor terminal outcomes (`auth_required`, `failed`, `cancelled`,
    /// `exited_without_done`): preserve worktree artifacts (never losing edits!), revoke leases,
    /// stop resident actor cleanly, settle/freeze budgets, release foreground slot, and record
    /// recoverable failure/cancellation state on dispatch & task.
    pub(crate) async fn handle_actor_terminal_outcome(
        &self,
        dispatch_id: &str,
        outcome_kind: &str,
        stop_reason: &str,
    ) -> Result<ProcessExitProof, OrchestrationError> {
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let worker = self.workers.lock().await.remove(dispatch_id);
        let (proof, run_id, task_id, wt_opt) = if let Some(w) = worker {
            if let Some(ref f) = w.lease_file {
                let _ = std::fs::remove_file(f);
            }
            let p = w.actor.stop().await;
            (p, Some(w.claim.run_id), Some(w.claim.task_id), w.worktree)
        } else {
            (
                ProcessExitProof {
                    pid: None,
                    confirmed_exited: false,
                    exit_code: None,
                    liveness: LivenessState::Unverifiable,
                },
                None,
                None,
                None,
            )
        };

        let mut fully_preserved = true;
        if let (Some(wt), Some(tid)) = (wt_opt.as_ref(), task_id.as_deref()) {
            if wt.worktree_path.exists() {
                match self.worktrees.preserve_attempt_artifacts(
                    &self.service,
                    wt,
                    tid,
                    dispatch_id,
                    now_ms(),
                ) {
                    Ok(art) => fully_preserved = art.fully_preserved,
                    Err(_) => {
                        fully_preserved = false;
                        let _ = self.service.commit(|s| {
                            let _ = s.conn.execute(
                                "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                                [&wt.worktree_id],
                            );
                            Ok(())
                        });
                    }
                }
            }
        }

        let now = now_ms();
        if !proof.confirmed_exited {
            // The process may still own the worktree and outstanding external
            // effects. Use the canonical abandonment transaction (mailboxes,
            // approvals, wake queue, reservation and quarantine), not settled.
            self.service.commit(|s| {
                s.abandon_dispatch(dispatch_id, now)?;
                s.conn.execute(
                    "UPDATE sessions SET liveness='unverifiable', foreground_state='disconnected', updated_at=?2 WHERE dispatch_id=?1",
                    params![dispatch_id, now],
                ).map_err(|e| super::scheduler::store_err("fence unverified exit", e))?;
                Ok(())
            })?;
            return Ok(proof);
        }
        let (disp_outcome, task_state, failure_reason, event_name, budget_outcome) =
            match outcome_kind {
                "auth_required" => (
                    "failed",
                    "failed",
                    "AUTH_REQUIRED",
                    "dispatch.auth_required",
                    if proof.confirmed_exited {
                        "settled"
                    } else {
                        "unknown"
                    },
                ),
                "cancelled" => (
                    "cancelled",
                    "cancelled",
                    "INTERRUPTED",
                    "dispatch.interrupted",
                    if proof.confirmed_exited {
                        "settled"
                    } else {
                        "unknown"
                    },
                ),
                "exited_without_done" => (
                    "failed",
                    "failed",
                    "ACTOR_EXITED_WITHOUT_WORKER_DONE",
                    "dispatch.exited_without_done",
                    "unknown",
                ),
                _ => (
                    "failed",
                    "failed",
                    stop_reason,
                    "dispatch.failed",
                    if proof.confirmed_exited {
                        "settled"
                    } else {
                        "unknown"
                    },
                ),
            };
        let disp_state = if proof.confirmed_exited {
            "settled"
        } else {
            "fenced"
        };
        let sess_liveness = if proof.confirmed_exited {
            "exited_reclaimed"
        } else {
            "unverifiable"
        };

        let _ = self.service.commit(|s| {
            let _ = s.conn.execute(
                "UPDATE sessions SET liveness = ?2, foreground_state = ?3, updated_at = ?4
                 WHERE dispatch_id = ?1",
                params![dispatch_id, sess_liveness, outcome_kind, now],
            );
            let _ = s.conn.execute(
                "UPDATE approvals SET state = 'expired', version = version + 1
                 WHERE dispatch_id = ?1 AND state IN ('open', 'allowed') AND consumed_at IS NULL",
                [dispatch_id],
            );
            let _ = s.conn.execute(
                "UPDATE dispatches SET state = ?2, outcome = ?3, slot_held = 0,
                 settled_at = CASE WHEN ?2 = 'settled' THEN ?4 ELSE settled_at END,
                 fenced_at = CASE WHEN ?2 = 'fenced' THEN ?4 ELSE fenced_at END
                 WHERE id = ?1 AND state IN ('starting', 'active', 'stopping')",
                params![dispatch_id, disp_state, disp_outcome, now],
            );
            if let Some(ref tid) = task_id {
                let _ = s.conn.execute(
                    "UPDATE tasks SET state = ?2, active_dispatch_id = NULL, failure_reason = ?3,
                     revision = revision + 1, updated_at = ?4
                     WHERE id = ?1 AND state IN ('running', 'waiting_input')",
                    params![tid, task_state, failure_reason, now],
                );
            }
            let _ = s.settle_dispatch_budgets(dispatch_id, budget_outcome, now);
            let _ = s.append_event(
                run_id.as_deref(),
                dispatch_id,
                1,
                event_name,
                &json!({
                    "dispatchId": dispatch_id,
                    "taskId": task_id,
                    "outcome": disp_outcome,
                    "stopReason": stop_reason,
                    "failureReason": failure_reason,
                    "confirmedExited": proof.confirmed_exited,
                    "fullyPreserved": fully_preserved
                }),
                now,
            );
            Ok(())
        });

        if proof.confirmed_exited {
            self.remove_terminal_provider_home(dispatch_id);
        }

        // Clean up worktree ONLY on explicit cancellation when artifacts are 100% preserved;
        // preserve on disk for failure/auth/unexpected-exit recovery!
        if outcome_kind == "cancelled" && fully_preserved && proof.confirmed_exited {
            if let Some(ref wt) = wt_opt {
                let _ = self
                    .worktrees
                    .safe_cleanup(&self.service, &wt.worktree_id, &proof);
            }
        }
        Ok(proof)
    }

    pub async fn stop_and_settle(
        &self,
        dispatch_id: &str,
    ) -> Result<ProcessExitProof, OrchestrationError> {
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let Some(worker) = self.workers.lock().await.remove(dispatch_id) else {
            // R3-07: Duplicate stop on an already settled/fenced dispatch is cleanly idempotent!
            let state = self.dispatch_state(dispatch_id);
            if matches!(state.as_str(), "settled" | "fenced") {
                let confirmed = state == "settled";
                return Ok(ProcessExitProof {
                    pid: None,
                    confirmed_exited: confirmed,
                    exit_code: None,
                    liveness: if confirmed {
                        LivenessState::ExitedReclaimed
                    } else {
                        LivenessState::Unverifiable
                    },
                });
            }
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.dispatchNotFound",
            ));
        };
        if let Some(ref f) = worker.lease_file {
            let _ = std::fs::remove_file(f);
        }
        let proof = worker.actor.stop().await;
        // A fenced attempt remains quarantined and keeps its accounting
        // reservation even if the process is subsequently observed exiting.
        if self.dispatch_state(dispatch_id) == "fenced" {
            if proof.confirmed_exited {
                self.remove_terminal_provider_home(dispatch_id);
            }
            return Ok(proof);
        }
        if proof.confirmed_exited {
            let mut fully_preserved = true;
            if let Some(ref wt) = worker.worktree {
                if wt.worktree_path.exists() {
                    match self.worktrees.preserve_attempt_artifacts(
                        &self.service,
                        wt,
                        &worker.claim.task_id,
                        dispatch_id,
                        now_ms(),
                    ) {
                        Ok(art) => {
                            fully_preserved = art.fully_preserved;
                            if !fully_preserved {
                                let _ = self.service.commit(|s| {
                                    let _ = s.append_event(
                                        Some(&worker.claim.run_id),
                                        &wt.worktree_id,
                                        1,
                                        "worktree.preserved_on_disk",
                                        &json!({
                                            "worktreeId": wt.worktree_id,
                                            "path": wt.worktree_path,
                                            "skippedFiles": art.skipped_files
                                        }),
                                        now_ms(),
                                    );
                                    Ok(())
                                });
                            }
                        }
                        Err(_) => {
                            fully_preserved = false;
                            let _ = self.service.commit(|s| {
                                let _ = s.conn.execute(
                                    "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                                    [&wt.worktree_id],
                                );
                                Ok(())
                            });
                        }
                    }
                }
            }
            // A failed settlement transaction cannot make this exited actor resumable.
            self.remove_terminal_provider_home(dispatch_id);
            let run_id = worker.claim.run_id.clone();
            self.service.commit(|s| {
                s.confirm_stop(dispatch_id, now_ms())?;
                s.settle_terminal_run(&run_id, now_ms())?;
                Ok(())
            })?;
            // R3-02: Only clean up worktree if artifacts are 100% complete & verified!
            if let Some(ref wt) = worker.worktree {
                if fully_preserved {
                    let _ = self
                        .worktrees
                        .safe_cleanup(&self.service, &wt.worktree_id, &proof);
                }
            }
        } else {
            self.service
                .commit(|s| s.abandon_dispatch(dispatch_id, now_ms()).map(|_| ()))?;
        }
        Ok(proof)
    }

    pub(super) fn remove_terminal_provider_home(&self, dispatch_id: &str) {
        #[cfg(target_os = "linux")]
        if self.managed
            && let Some(profile) = self.service.data_dir()
        {
            if let Err(e) = super::provider_home::remove_terminal_home(profile, dispatch_id) {
                tracing::warn!(dispatch_id, key = %e.message_key, "Provider home cleanup requires review");
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = dispatch_id;
    }

    pub async fn shutdown_all(&self) {
        let ids: Vec<String> = self.workers.lock().await.keys().cloned().collect();
        for id in ids {
            if let Some(worker) = self.workers.lock().await.remove(&id) {
                self.service.leases.revoke_for_dispatch(&id);
                if let Some(ref f) = worker.lease_file {
                    let _ = std::fs::remove_file(f);
                }
                let proof = worker.actor.stop().await;
                // Detached hibernations are no longer in workers. On permanent
                // service shutdown the next writer fences all live dispatches.
                if proof.confirmed_exited
                    && (self.service.is_frozen()
                        || matches!(self.dispatch_state(&id).as_str(), "settled" | "fenced"))
                {
                    self.remove_terminal_provider_home(&id);
                }
            }
        }
    }
}
