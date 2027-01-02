//! Continuous Rust orchestration supervisor (§4.1–§4.4, §5.1 / TASK-05, TASK-09a, R3-01/02/07).
//!
//! Drives the complete real execution lifecycle:
//! - claim_next (fresh OR resumed) -> isolated named-branch worktree (or adopts pre-provisioned race worktree)
//! - scoped proxy lease (0600 private file, never argv)
//! - strict wake delivery states: `queued` -> `delivering` -> `delivered` (after send succeeds) OR `delivery_unknown`
//! - full cleanup + `record_start_failure` on worktree/dir/lease/spawn failures (never leaking slots)
//! - native permission <-> SQLite Approval ticket -> real ForegroundEnded idle -> artifact integrity verification
//!   (quarantining on Partial/incomplete preservation!) -> stop with exit proof -> `confirm_stop` -> `Run.settled`.

#[path = "supervisor_exit.rs"]
mod exit;

#[cfg(target_os = "linux")]
#[path = "resident_permission.rs"]
pub(super) mod resident;

#[path = "supervisor_shutdown.rs"]
mod shutdown;

#[path = "supervisor_terminal.rs"]
mod terminal;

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
    pub(super) pending_resume: Option<ClaimedDispatch>,
    pub(super) event_cursor: super::actor_event_cursor::ActorEventCursor,
    pub(super) agent_id: String,
    pub(super) actor: WorkerActor,
    pub(super) initial_rx:
        Option<tokio::sync::broadcast::Receiver<super::adapters::AdapterEventEnvelope>>,
    pub(super) worktree: Option<ProvisionedWorktree>,
    pub(super) lease_file: Option<super::supervisor_lease::PublishedLease>,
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
        use super::launch_admission::{COMMAND, claimed_scope};
        let epoch = match self.service.capture_request_epoch(COMMAND) {
            Err(e) if e.code == ErrorCode::VaultLocked => return Ok(None),
            result => result?,
        };
        let (claim, pin, resume) = {
            // Bind the actual resident actor while the writer advances its dispatch.
            // No disconnect can remove that actor between the claim and its handoff.
            let mut workers = self.workers.lock().await;
            let Some((claim, pin, resume)) = self.service.commit_admitted(COMMAND, epoch, |s| {
                let now = now_ms();
                let Some((claim, pin)) = super::billing_admission::claim(s, self.managed, now)?
                else {
                    return Ok(None);
                };
                let resume = super::resume_enqueue::ResumeEnqueue::capture(s, &claim, now);
                Ok(Some((claim, pin, resume)))
            })?
            else {
                return Ok(None);
            };
            if let Some(worker) = workers.get_mut(&claim.dispatch_id) {
                if super::budget_actor_recovery::is_resume_handoff(&worker.claim, &claim) {
                    worker.pending_resume = Some(claim.clone());
                }
            }
            (claim, pin, resume)
        };
        super::billing_admission::launch(
            pin,
            claimed_scope(self.service.clone(), epoch, resume, async {
                if claim.resumed {
                    self.launch_resumed_dispatch(claim).await
                } else {
                    self.launch_fresh_dispatch(claim).await
                }
            }),
        )
        .await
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
                let issued = s.create_approval(&plan, now_ms())?;
                #[cfg(target_os = "linux")]
                resident::bind(self, s, worker, &perm, &plan, &issued.0)?;
                Ok(issued)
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
        #[cfg(target_os = "linux")]
        if resident::supported(self, worker) {
            let actor = worker.actor.clone();
            drop(workers);
            return resident::deliver(
                self,
                dispatch_id,
                approval_id,
                Some(actor),
                resident::Source::Live(allow),
            )
            .await;
        }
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
                .handle_abnormal_disconnect(
                    dispatch_id,
                    "provider_approval_delivery_unknown",
                    Some(&actor),
                )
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

    pub async fn stop_and_settle(
        &self,
        dispatch_id: &str,
    ) -> Result<ProcessExitProof, OrchestrationError> {
        self.stop_and_settle_inner(dispatch_id, None)
            .await
            .map(|p| p.unwrap_or_else(exit::unavailable))
    }

    pub(super) async fn stop_owned_event(
        &self,
        dispatch_id: &str,
        actor: &WorkerActor,
        epoch: Option<i64>,
    ) -> Result<Option<ProcessExitProof>, OrchestrationError> {
        self.stop_and_settle_inner(dispatch_id, Some((actor, epoch)))
            .await
    }

    async fn stop_and_settle_inner(
        &self,
        dispatch_id: &str,
        expected: Option<(&WorkerActor, Option<i64>)>,
    ) -> Result<Option<ProcessExitProof>, OrchestrationError> {
        let mut workers = self.workers.lock().await;
        if let Some((actor, epoch)) = expected {
            let Some(w) = workers
                .get(dispatch_id)
                .filter(|w| w.actor.same_actor(actor))
            else {
                return Ok(None);
            };
            if epoch.is_some_and(|e| e != w.claim.epoch || w.pending_resume.is_some()) {
                return Ok(None);
            }
        }
        if let Some(w) = workers
            .get(dispatch_id)
            .filter(|w| w.pending_resume.is_some())
        {
            let actor = w.actor.clone();
            drop(workers);
            return self
                .handle_abnormal_disconnect(
                    dispatch_id,
                    "stop_during_resident_handoff",
                    Some(&actor),
                )
                .await
                .map(Some);
        }
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let Some(worker) = workers.remove(dispatch_id) else {
            // R3-07: Duplicate stop on an already settled/fenced dispatch is cleanly idempotent!
            let state = self.dispatch_state(dispatch_id);
            if matches!(state.as_str(), "settled" | "fenced") {
                let confirmed = state == "settled";
                return Ok(Some(ProcessExitProof {
                    pid: None,
                    confirmed_exited: confirmed,
                    exit_code: None,
                    liveness: if confirmed {
                        LivenessState::ExitedReclaimed
                    } else {
                        LivenessState::Unverifiable
                    },
                }));
            }
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.dispatchNotFound",
            ));
        };
        if let Some(ref f) = worker.lease_file {
            let _ = f.retire();
        }
        let proof = worker.actor.stop().await;
        let epoch = Some(worker.claim.epoch);
        let live = self.service.commit(|s| {
            if matches!(
                s.stopped_actor_state(dispatch_id, epoch)?.as_str(),
                "fenced" | "settled"
            ) {
                s.fence_stopped_actor(dispatch_id, epoch, &proof, now_ms())?;
                return Ok(false);
            }
            Ok(true)
        })?;
        if !live {
            if proof.confirmed_exited {
                self.remove_terminal_provider_home(dispatch_id);
            }
            return Ok(Some(proof));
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
            let run_id = worker.claim.run_id.clone();
            let settled = self.service.commit(|s| {
                if matches!(
                    s.stopped_actor_state(dispatch_id, epoch)?.as_str(),
                    "fenced" | "settled"
                ) {
                    s.fence_stopped_actor(dispatch_id, epoch, &proof, now_ms())?;
                    return Ok(false);
                }
                let now = now_ms();
                let (_, settled) = s.confirm_stop(dispatch_id, now)?;
                if fully_preserved {
                    super::delegate_plan::subplan::unused::retire(
                        s,
                        &worker.claim,
                        &proof,
                        settled,
                        now,
                    )?;
                }
                s.settle_terminal_run(&run_id, now_ms())?;
                Ok(true)
            })?;
            self.remove_terminal_provider_home(dispatch_id);
            // R3-02: Only clean up worktree if artifacts are 100% complete & verified!
            if let Some(ref wt) = worker.worktree {
                if fully_preserved && settled {
                    let _ = self
                        .worktrees
                        .safe_cleanup(&self.service, &wt.worktree_id, &proof);
                }
            }
        } else {
            self.service
                .commit(|s| s.fence_stopped_actor(dispatch_id, epoch, &proof, now_ms()))?;
        }
        Ok(Some(proof))
    }

    pub(super) fn remove_terminal_provider_home(&self, dispatch_id: &str) {
        #[cfg(target_os = "linux")]
        if self.managed
            && let Some(profile) = self.service.data_dir()
        {
            if let Err(e) = super::provider_home::remove_terminal_home(profile, dispatch_id)
                .and_then(|moved| {
                    super::retention::index_archived(&self.service, profile, dispatch_id, &moved)
                })
            {
                tracing::warn!(dispatch_id, key = %e.message_key, "Provider home cleanup requires review");
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = dispatch_id;
    }
}
