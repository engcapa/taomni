//! Continuous Rust orchestration supervisor (§4.1–§4.4, §5.1 / TASK-05, TASK-09a, R3-01/02/07).
//!
//! Drives the complete real execution lifecycle:
//! - claim_next (fresh OR resumed) -> isolated named-branch worktree (or adopts pre-provisioned race worktree)
//! - scoped proxy lease (0600 private file, never argv)
//! - strict wake delivery states: `queued` -> `delivering` -> `delivered` (after send succeeds) OR `delivery_unknown`
//! - full cleanup + `record_start_failure` on worktree/dir/lease/spawn failures (never leaking slots)
//! - native permission <-> SQLite Approval ticket -> real ForegroundEnded idle -> artifact integrity verification
//!   (quarantining on Partial/incomplete preservation!) -> stop with exit proof -> `confirm_stop` -> `Run.settled`.

use super::actor_io::{PermissionDecision, PermissionKey, ProcessExitProof};
use super::adapters::LivenessState;
use super::approval::OperationPlan;
use super::contract::{ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::ClaimedDispatch;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor_actors::WorkerActor;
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
    pub(super) agent_id: String,
    pub(super) actor: WorkerActor,
    pub(super) initial_rx:
        Option<tokio::sync::broadcast::Receiver<super::adapters::AdapterEventEnvelope>>,
    pub(super) worktree: Option<ProvisionedWorktree>,
    pub(super) lease_file: Option<PathBuf>,
    pub(super) approval_keys: HashMap<String, PermissionKey>,
    pub(super) pump_spawned: bool,
}

/// Manages active provider actors (Claude Code, Codex, ACP), scoped leases, worktrees, and scheduling ticks.
pub struct OrchestrationSupervisor {
    pub(super) service: Arc<OrchestrationService>,
    pub(super) worktrees: Arc<WorktreeManager>,
    pub(super) config: SupervisorConfig,
    pub(super) codex_binary: Option<String>,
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
            workers: Mutex::new(HashMap::new()),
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
                canonical_args: perm.tool_input.clone(),
                person_only: false,
                owner_label: owner_label.to_string(),
                preview: json!({
                    "summary": format!("Allow provider tool {}", perm.tool_name),
                    "target": perm.tool_name,
                    "branch": worker.worktree.as_ref().map(|w| w.branch.as_str()).unwrap_or("main")
                }),
                expires_at_ms: Some(now_ms() + 300_000),
            };
            let (appr_id, hash, _) = self
                .service
                .commit(|s| s.create_approval(&plan, now_ms()))?;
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
        let (actor, key) = {
            let mut workers = self.workers.lock().await;
            let Some(worker) = workers.get_mut(dispatch_id) else {
                return Err(OrchestrationError::new(
                    ErrorCode::NotFound,
                    false,
                    "orch.error.dispatchNotFound",
                ));
            };
            let Some(key) = worker.approval_keys.remove(approval_id) else {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.permissionNotPending",
                ));
            };
            (worker.actor.clone(), key)
        };
        let decision = if allow {
            self.service
                .commit(|s| s.consume_approval(approval_id, now_ms()).map(|_| ()))?;
            PermissionDecision::AllowOnce {
                updated_input: None,
            }
        } else {
            PermissionDecision::DenyOnce {
                message: "denied by supervisor approval".into(),
            }
        };
        actor.answer_permission(&key, decision).await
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
        let (proof, run_id, wt_opt) = if let Some(w) = worker {
            if let Some(ref f) = w.lease_file {
                let _ = std::fs::remove_file(f);
            }
            let p = w.actor.stop().await;
            (p, Some(w.claim.run_id), w.worktree)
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
            )
        };
        let _ = self.service.commit(|s| {
            let _ = s.conn.execute(
                "UPDATE sessions SET liveness = 'unverifiable', foreground_state = 'disconnected', updated_at = ?2
                 WHERE dispatch_id = ?1",
                params![dispatch_id, now_ms()],
            );
            let _ = s.conn.execute(
                "UPDATE approvals SET state = 'expired', version = version + 1
                 WHERE dispatch_id = ?1 AND state IN ('open', 'allowed') AND consumed_at IS NULL",
                [dispatch_id],
            );
            if let Some(ref wt) = wt_opt {
                let _ = s.conn.execute(
                    "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                    [&wt.worktree_id],
                );
            }
            let _ = s.settle_dispatch_budgets(dispatch_id, "unknown", now_ms());
            let _ = s.abandon_dispatch(dispatch_id, now_ms());
            let _ = s.append_event(
                run_id.as_deref(),
                dispatch_id,
                1,
                "dispatch.disconnected_unverifiable",
                &json!({
                    "dispatchId": dispatch_id,
                    "reason": reason,
                    "confirmedExited": proof.confirmed_exited
                }),
                now_ms(),
            );
            Ok(())
        });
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
        self.preserve_resident_checkpoint(dispatch_id).await;
        if let Some(w) = self.workers.lock().await.remove(dispatch_id) {
            if let Some(ref f) = w.lease_file {
                let _ = std::fs::remove_file(f);
            }
            let _ = w.actor.stop().await;
        }
        let liveness = if exit_code.unwrap_or(0) == 0 {
            "exited_recoverable"
        } else {
            "unverifiable"
        };
        let _ = self.service.commit(|s| {
            let _ = s.conn.execute(
                "UPDATE sessions SET liveness = ?2, foreground_state = 'hibernated', updated_at = ?3
                 WHERE dispatch_id = ?1",
                params![dispatch_id, liveness, now_ms()],
            );
            // R5-05: Invalidate hibernated process's mailbox consumer generation on detach.
            let _ = s.rotate_mailbox_consumer(dispatch_id);
            if let Ok(tid) = s.conn.query_row(
                "SELECT task_id FROM dispatches WHERE id = ?1",
                [dispatch_id],
                |r| r.get::<_, String>(0),
            ) {
                let _ = s.rotate_mailbox_consumer(&tid);
            }
            Ok(())
        });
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
                    confirmed_exited: true,
                    exit_code: None,
                    liveness: LivenessState::ExitedReclaimed,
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
                return Ok(ProcessExitProof {
                    pid: None,
                    confirmed_exited: true,
                    exit_code: None,
                    liveness: LivenessState::ExitedReclaimed,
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
            let run_id = worker.claim.run_id.clone();
            self.service.commit(|s| {
                s.confirm_stop(dispatch_id, now_ms())?;
                let closed = s
                    .conn
                    .execute(
                        "UPDATE runs SET state = 'settled', settled_at = ?2
                         WHERE id = ?1 AND state = 'active'
                           AND NOT EXISTS(SELECT 1 FROM tasks WHERE run_id = ?1 AND state NOT IN ('completed','failed','cancelled','circuit_broken'))
                           AND NOT EXISTS(SELECT 1 FROM effects WHERE run_id = ?1 AND state IN ('prepared','dispatched','unknown'))
                           AND NOT EXISTS(SELECT 1 FROM approvals WHERE run_id = ?1 AND state = 'open')",
                        params![run_id, now_ms()],
                    )
                    .map_err(|e| super::scheduler::store_err("settle run", e))?;
                if closed == 1 {
                    s.append_event(
                        Some(&run_id),
                        &run_id,
                        2,
                        "run.settled",
                        &json!({ "runId": run_id }),
                        now_ms(),
                    )
                    .map_err(|e| super::scheduler::store_msg_err(&e))?;
                }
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
        }
        Ok(proof)
    }

    pub async fn shutdown_all(&self) {
        let ids: Vec<String> = self.workers.lock().await.keys().cloned().collect();
        for id in ids {
            if let Some(worker) = self.workers.lock().await.remove(&id) {
                self.service.leases.revoke_for_dispatch(&id);
                if let Some(ref f) = worker.lease_file {
                    let _ = std::fs::remove_file(f);
                }
                let _ = worker.actor.stop().await;
            }
        }
    }
}
