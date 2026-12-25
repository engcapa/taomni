//! Continuous Rust orchestration supervisor (§4.1–§4.4, §5.1 / TASK-05, TASK-09a, CR-02/05/06/17).
//!
//! Drives the complete real execution lifecycle without any WebView or hardcoded 3-step template:
//! claim_next (fresh OR resumed) -> isolated named-branch worktree -> scoped proxy lease (0600
//! private file, never argv) -> provider actor (`CcActor`/`CodexActor`/`AcpActor`) -> native
//! permission <-> SQLite Approval ticket -> real ForegroundEnded idle / once-only answer resume ->
//! durable artifact & diff preservation -> stop with exit proof -> `confirm_stop` -> `Run.settled`.

use super::actor_io::{PermissionDecision, PermissionKey, ProcessExitProof};
use super::adapters::LivenessState;
use super::approval::OperationPlan;
use super::contract::{ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::ClaimedDispatch;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::supervisor_actors::{
    WorkerActor, build_worker_env, spawn_and_submit_actor, write_private_lease_file,
};
use super::worktree_mgr::{ProvisionedWorktree, WorktreeManager};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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

struct ActiveWorker {
    claim: ClaimedDispatch,
    agent_id: String,
    actor: WorkerActor,
    initial_rx: Option<tokio::sync::broadcast::Receiver<super::adapters::AdapterEventEnvelope>>,
    worktree: Option<ProvisionedWorktree>,
    lease_file: Option<PathBuf>,
    approval_keys: HashMap<String, PermissionKey>,
    pump_spawned: bool,
}

/// Manages active provider actors (Claude Code, Codex, ACP), scoped leases, worktrees, and scheduling ticks.
pub struct OrchestrationSupervisor {
    service: Arc<OrchestrationService>,
    worktrees: Arc<WorktreeManager>,
    config: SupervisorConfig,
    codex_binary: Option<String>,
    acp_binary: Option<String>,
    workers: Mutex<HashMap<String, ActiveWorker>>,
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

    /// Execute one scheduling step: claim an eligible ready or resumed task (CR-05).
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

    async fn launch_resumed_dispatch(
        &self,
        claim: ClaimedDispatch,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        // Atomically consume pending answered question(s) ONCE so no answer is ever delivered twice.
        let (answer_prompt, role, agent_id) = self.service.commit(|s| {
            let (agent_id, role): (String, String) = s
                .conn
                .query_row(
                    "SELECT t.agent_id,
                            CASE WHEN t.parent_task_id IS NULL AND json_extract(t.spec_json, '$.role') = 'coordinator'
                                 THEN 'coordinator' ELSE 'worker' END
                     FROM tasks t WHERE t.id = ?1",
                    [&claim.task_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| super::scheduler::store_err("resume lookup task", e))?;
            let mut stmt = s
                .conn
                .prepare(
                    "SELECT qw.id, q.id, COALESCE(q.answer_body, '')
                     FROM question_wakes qw
                     JOIN questions q ON q.id = qw.question_id
                     WHERE qw.dispatch_id = ?1 AND qw.status = 'queued' AND q.status = 'answered'
                     ORDER BY qw.wake_generation ASC",
                )
                .map_err(|e| super::scheduler::store_err("query queued wakes", e))?;
            let wakes: Vec<(String, String, String)> = stmt
                .query_map([&claim.dispatch_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .map_err(|e| super::scheduler::store_err("map queued wakes", e))?
                .filter_map(Result::ok)
                .collect();
            drop(stmt);
            let mut parts = Vec::new();
            for (wake_id, qid, body) in wakes {
                s.conn
                    .execute(
                        "UPDATE question_wakes SET status = 'delivered' WHERE id = ?1",
                        [&wake_id],
                    )
                    .map_err(|e| super::scheduler::store_err("mark wake delivered", e))?;
                if !body.trim().is_empty() {
                    parts.push(format!("ANSWER:{qid}:{body}"));
                }
            }
            let prompt = if parts.is_empty() {
                format!("RESUME:{}:{}", claim.task_id, claim.dispatch_id)
            } else {
                parts.join("\n")
            };
            Ok((prompt, role, agent_id))
        })?;

        let principal_role = if role == "coordinator" {
            PrincipalRole::Coordinator
        } else {
            PrincipalRole::Worker
        };

        self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
        let lease = self.service.leases.issue(
            format!("{role}:{}", claim.task_id),
            principal_role,
            self.service.generation(),
            self.service.instance_id(),
            Some(claim.run_id.clone()),
            Some(claim.dispatch_id.clone()),
            claim.epoch as u64,
            "cli",
            now_ms(),
        )?;
        let lease_file = write_private_lease_file(
            &self.config.worktree_base_dir,
            &claim.dispatch_id,
            &lease.token,
        )?;

        // Path A: Resident actor still alive -> deliver follow-up ONCE on the exact same session/PID.
        let resident = {
            let mut workers = self.workers.lock().await;
            if let Some(w) = workers.get_mut(&claim.dispatch_id) {
                w.claim = claim.clone();
                w.lease_file = Some(lease_file.clone());
                Some(w.actor.clone())
            } else {
                None
            }
        };
        if let Some(actor) = resident {
            if actor.submit_followup(&answer_prompt).await.is_ok() {
                return Ok(Some(claim));
            }
            let _ = actor.stop().await;
            self.workers.lock().await.remove(&claim.dispatch_id);
        }

        // Path B: Hibernated resume -> load persisted worktree & session_ref (never open a blank session).
        let (wt_row, native_sid) = self
            .service
            .with_store(|s| {
                let wt: Option<(String, String, String, String, String)> = s
                    .conn
                    .query_row(
                        "SELECT id, repo_root, worktree_path, base_commit, branch
                         FROM worktrees WHERE owner_dispatch_id = ?1 LIMIT 1",
                        [&claim.dispatch_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let sid: Option<String> = s
                    .conn
                    .query_row(
                        "SELECT native_session_ref FROM sessions
                         WHERE dispatch_id = ?1 AND native_session_ref IS NOT NULL
                         ORDER BY updated_at DESC LIMIT 1",
                        [&claim.dispatch_id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .flatten();
                Ok((wt, sid))
            })
            .map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.resumeContextMissing",
                )
            })?;

        let Some(resume_sid) = native_sid else {
            self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
            let _ = std::fs::remove_file(&lease_file);
            let _ = self
                .service
                .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.resumeSessionMissing",
            ));
        };
        let (cwd, provisioned) = if let Some((id, repo, path, base, branch)) = wt_row {
            let wt = ProvisionedWorktree {
                worktree_id: id,
                repo_root: PathBuf::from(repo),
                worktree_path: PathBuf::from(&path),
                base_commit: base,
                branch,
                setup_config: None,
                copied_ignored: vec![],
            };
            (PathBuf::from(path), Some(wt))
        } else {
            let dir = self
                .config
                .worktree_base_dir
                .join(&claim.run_id)
                .join(&claim.dispatch_id);
            std::fs::create_dir_all(&dir).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.worktreeDirCreate",
                )
            })?;
            (dir, None)
        };

        let extra_env =
            build_worker_env(&self.service, &self.config, &claim, &agent_id, &lease_file);
        match spawn_and_submit_actor(
            &self.config,
            self.codex_binary.as_deref(),
            self.acp_binary.as_deref(),
            &claim,
            &agent_id,
            cwd,
            Some(resume_sid),
            &answer_prompt,
            extra_env,
        )
        .await
        {
            Ok((actor, rx)) => {
                self.workers.lock().await.insert(
                    claim.dispatch_id.clone(),
                    ActiveWorker {
                        claim: claim.clone(),
                        agent_id,
                        actor,
                        initial_rx: Some(rx),
                        worktree: provisioned,
                        lease_file: Some(lease_file),
                        approval_keys: HashMap::new(),
                        pump_spawned: false,
                    },
                );
                Ok(Some(claim))
            }
            Err(err) => {
                self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
                let _ = std::fs::remove_file(&lease_file);
                let _ = self
                    .service
                    .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                Err(err)
            }
        }
    }

    async fn launch_fresh_dispatch(
        &self,
        claim: ClaimedDispatch,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        let (project_id, base_ref, title, agent_id, branch, role) = self
            .service
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT r.project_id, r.base_ref, t.title, t.agent_id, t.branch,
                                CASE WHEN t.parent_task_id IS NULL AND json_extract(t.spec_json, '$.role') = 'coordinator'
                                     THEN 'coordinator' ELSE 'worker' END
                         FROM tasks t JOIN runs r ON r.id = t.run_id WHERE t.id = ?1",
                        [&claim.task_id],
                        |r| {
                            Ok((
                                r.get::<_, String>(0)?,
                                r.get::<_, String>(1)?,
                                r.get::<_, String>(2)?,
                                r.get::<_, String>(3)?,
                                r.get::<_, String>(4)?,
                                r.get::<_, String>(5)?,
                            ))
                        },
                    )
                    .map_err(|e| e.to_string())
            })
            .map_err(|_| {
                OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.taskNotFound")
            })?;

        let principal_role = if role == "coordinator" {
            PrincipalRole::Coordinator
        } else {
            PrincipalRole::Worker
        };

        let repo_candidate = PathBuf::from(&project_id);
        let provisioned = if repo_candidate.join(".git").exists() {
            Some(self.worktrees.provision_attempt(
                &self.service,
                &self.config.worktree_base_dir,
                &repo_candidate,
                &base_ref,
                &claim.run_id,
                &claim.task_id,
                &claim.dispatch_id,
                &branch,
                None,
            )?)
        } else if let Some(ref fallback_repo) = self.config.default_repo_root {
            if fallback_repo.join(".git").exists() {
                Some(self.worktrees.provision_attempt(
                    &self.service,
                    &self.config.worktree_base_dir,
                    fallback_repo,
                    &base_ref,
                    &claim.run_id,
                    &claim.task_id,
                    &claim.dispatch_id,
                    &branch,
                    None,
                )?)
            } else {
                None
            }
        } else {
            None
        };

        let cwd = if let Some(ref p) = provisioned {
            p.worktree_path.clone()
        } else {
            let dir = self
                .config
                .worktree_base_dir
                .join(&claim.run_id)
                .join(&claim.dispatch_id);
            std::fs::create_dir_all(&dir).map_err(|_| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.worktreeDirCreate",
                )
            })?;
            dir
        };

        self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
        let lease = self.service.leases.issue(
            format!("{role}:{}", claim.task_id),
            principal_role,
            self.service.generation(),
            self.service.instance_id(),
            Some(claim.run_id.clone()),
            Some(claim.dispatch_id.clone()),
            claim.epoch as u64,
            "cli",
            now_ms(),
        )?;
        let lease_file = write_private_lease_file(
            &self.config.worktree_base_dir,
            &claim.dispatch_id,
            &lease.token,
        )?;
        let extra_env =
            build_worker_env(&self.service, &self.config, &claim, &agent_id, &lease_file);
        let brief = format!("TASK:{}:{}:{}", claim.task_id, claim.dispatch_id, title);

        let (actor, rx) = match spawn_and_submit_actor(
            &self.config,
            self.codex_binary.as_deref(),
            self.acp_binary.as_deref(),
            &claim,
            &agent_id,
            cwd,
            None,
            &brief,
            extra_env,
        )
        .await
        {
            Ok(pair) => pair,
            Err(err) => {
                self.cleanup_failed_start(&claim, &lease_file, provisioned.as_ref(), None, &err)
                    .await;
                return Err(err);
            }
        };

        if let Err(err) = self.service.commit(|s| {
            s.mark_dispatch_active(&claim.dispatch_id, now_ms())
                .map(|_| ())
        }) {
            self.cleanup_failed_start(
                &claim,
                &lease_file,
                provisioned.as_ref(),
                Some(&actor),
                &err,
            )
            .await;
            return Err(err);
        }

        self.workers.lock().await.insert(
            claim.dispatch_id.clone(),
            ActiveWorker {
                claim: claim.clone(),
                agent_id,
                actor,
                initial_rx: Some(rx),
                worktree: provisioned,
                lease_file: Some(lease_file),
                approval_keys: HashMap::new(),
                pump_spawned: false,
            },
        );
        Ok(Some(claim))
    }

    async fn cleanup_failed_start(
        &self,
        claim: &ClaimedDispatch,
        lease_file: &Path,
        provisioned: Option<&ProvisionedWorktree>,
        actor: Option<&WorkerActor>,
        err: &OrchestrationError,
    ) {
        self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
        let _ = std::fs::remove_file(lease_file);
        let proof = match actor {
            Some(a) => a.stop().await,
            None => ProcessExitProof {
                pid: None,
                confirmed_exited: true,
                exit_code: None,
                liveness: LivenessState::ExitedReclaimed,
            },
        };
        let _ = self.service.commit(|s| {
            s.record_start_failure(&claim.dispatch_id, &err.message_key, now_ms())
                .map(|_| ())
        });
        if let Some(wt) = provisioned {
            if proof.confirmed_exited {
                let _ = self
                    .worktrees
                    .safe_cleanup(&self.service, &wt.worktree_id, &proof);
            } else {
                let _ = self.service.commit(|s| {
                    s.conn
                        .execute(
                            "UPDATE worktrees SET quarantined = 1 WHERE id = ?1",
                            [&wt.worktree_id],
                        )
                        .map_err(|e| {
                            super::scheduler::store_err("quarantine failed start wt", e)
                        })?;
                    Ok(())
                });
            }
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

    pub async fn stop_and_settle(
        &self,
        dispatch_id: &str,
    ) -> Result<ProcessExitProof, OrchestrationError> {
        self.service.leases.revoke_for_dispatch(dispatch_id);
        let worker = self
            .workers
            .lock()
            .await
            .remove(dispatch_id)
            .ok_or_else(|| {
                OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.dispatchNotFound")
            })?;
        if let Some(ref f) = worker.lease_file {
            let _ = std::fs::remove_file(f);
        }
        let proof = worker.actor.stop().await;
        if proof.confirmed_exited {
            let mut preserved_ok = true;
            if let Some(ref wt) = worker.worktree {
                if wt.worktree_path.exists() {
                    preserved_ok = self
                        .worktrees
                        .preserve_attempt_artifacts(
                            &self.service,
                            wt,
                            &worker.claim.task_id,
                            dispatch_id,
                            now_ms(),
                        )
                        .is_ok();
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
                        rusqlite::params![run_id, now_ms()],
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
            if let Some(ref wt) = worker.worktree {
                if preserved_ok {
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
