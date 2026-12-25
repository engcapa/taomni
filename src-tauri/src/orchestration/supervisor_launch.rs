//! Supervisor dispatch launch & failure-cleanup routines (split from `supervisor.rs`, R3-01/02/07).

use super::actor_io::ProcessExitProof;
use super::adapters::LivenessState;
use super::contract::{ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::ClaimedDispatch;
use super::store::now_ms;
use super::supervisor::{ActiveWorker, OrchestrationSupervisor};
use super::supervisor_actors::{
    WorkerActor, build_worker_env, spawn_and_submit_actor, write_private_lease_file,
};
use super::worktree_mgr::ProvisionedWorktree;
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

impl OrchestrationSupervisor {
    /// Transition wake rows `delivering` -> `delivered` (confirmed) OR `delivery_unknown` (R3-07).
    pub(super) fn finalize_wake_delivery(&self, wake_ids: &[String], final_status: &str) {
        if wake_ids.is_empty() {
            return;
        }
        let _ = self.service.commit(|s| {
            for wid in wake_ids {
                s.conn
                    .execute(
                        "UPDATE question_wakes SET status = ?2 WHERE id = ?1 AND status = 'delivering'",
                        params![wid, final_status],
                    )
                    .map_err(|e| super::scheduler::store_err("finalize wake delivery", e))?;
            }
            Ok(())
        });
    }

    pub(super) async fn launch_resumed_dispatch(
        &self,
        claim: ClaimedDispatch,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        // R3-07: Transition queued wakes to `delivering` (NOT `delivered`!) BEFORE sending so
        // failure/crash leaves them reconcilable without duplicate delivery!
        let (wake_ids, answer_prompt, role, agent_id) = match self.service.commit(|s| {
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
            let mut ids = Vec::new();
            let mut parts = Vec::new();
            for (wake_id, qid, body) in wakes {
                s.conn
                    .execute(
                        "UPDATE question_wakes SET status = 'delivering' WHERE id = ?1 AND status = 'queued'",
                        [&wake_id],
                    )
                    .map_err(|e| super::scheduler::store_err("mark wake delivering", e))?;
                ids.push(wake_id);
                if !body.trim().is_empty() {
                    parts.push(format!("ANSWER:{qid}:{body}"));
                }
            }
            let prompt = if parts.is_empty() {
                format!("RESUME:{}:{}", claim.task_id, claim.dispatch_id)
            } else {
                parts.join("\n")
            };
            Ok((ids, prompt, role, agent_id))
        }) {
            Ok(v) => v,
            Err(err) => {
                let _ = self
                    .service
                    .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                return Err(err);
            }
        };

        let principal_role = if role == "coordinator" {
            PrincipalRole::Coordinator
        } else {
            PrincipalRole::Worker
        };

        self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
        let lease = match self.service.leases.issue(
            format!("{role}:{}", claim.task_id),
            principal_role,
            self.service.generation(),
            self.service.instance_id(),
            Some(claim.run_id.clone()),
            Some(claim.dispatch_id.clone()),
            claim.epoch as u64,
            "cli",
            now_ms(),
        ) {
            Ok(l) => l,
            Err(err) => {
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                let _ = self
                    .service
                    .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                return Err(err);
            }
        };
        let lease_file = match write_private_lease_file(
            &self.config.worktree_base_dir,
            &claim.dispatch_id,
            &lease.token,
        ) {
            Ok(f) => f,
            Err(err) => {
                self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                let _ = self
                    .service
                    .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                return Err(err);
            }
        };

        // Path A: Resident actor still alive -> deliver follow-up ONCE and confirm `delivered` ONLY after success!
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
            match actor.submit_followup(&answer_prompt).await {
                Ok(()) => {
                    self.finalize_wake_delivery(&wake_ids, "delivered");
                    return Ok(Some(claim));
                }
                Err(_) => {
                    let _ = actor.stop().await;
                    self.workers.lock().await.remove(&claim.dispatch_id);
                    self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
                    let _ = std::fs::remove_file(&lease_file);
                    self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                    let _ = self
                        .service
                        .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.wakeDeliveryUnknown",
                    ));
                }
            }
        }

        // Path B: Hibernated resume -> load persisted worktree & session_ref (never open a blank session).
        let (wt_row, native_sid) = match self.service.with_store(|s| {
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
        }) {
            Ok(pair) => pair,
            Err(_) => {
                self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
                let _ = std::fs::remove_file(&lease_file);
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                let _ = self
                    .service
                    .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.resumeContextMissing",
                ));
            }
        };

        let Some(resume_sid) = native_sid else {
            self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
            let _ = std::fs::remove_file(&lease_file);
            self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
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
            if std::fs::create_dir_all(&dir).is_err() {
                self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
                let _ = std::fs::remove_file(&lease_file);
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                let _ = self
                    .service
                    .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                return Err(OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.worktreeDirCreate",
                ));
            }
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
                self.finalize_wake_delivery(&wake_ids, "delivered");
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
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                let _ = self
                    .service
                    .commit(|s| s.abandon_dispatch(&claim.dispatch_id, now_ms()).map(|_| ()));
                Err(err)
            }
        }
    }

    pub(super) async fn launch_fresh_dispatch(
        &self,
        claim: ClaimedDispatch,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        let lookup = self.service.with_store(|s| {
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
        });
        let (project_id, base_ref, title, agent_id, branch, role) = match lookup {
            Ok(v) => v,
            Err(_) => {
                let err =
                    OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.taskNotFound");
                self.cleanup_failed_start(&claim, None, None, None, &err)
                    .await;
                return Err(err);
            }
        };

        let principal_role = if role == "coordinator" {
            PrincipalRole::Coordinator
        } else {
            PrincipalRole::Worker
        };

        // R3-01: Adopt any pre-provisioned unowned worktree (e.g. from `race.create`) first!
        let pre_provisioned: Option<ProvisionedWorktree> = self
            .service
            .commit(|s| {
                let row: Option<(String, String, String, String, String)> = s
                    .conn
                    .query_row(
                        "SELECT id, repo_root, worktree_path, base_commit, branch
                         FROM worktrees WHERE task_id = ?1 AND owner_dispatch_id IS NULL AND quarantined = 0
                         ORDER BY created_at DESC LIMIT 1",
                        [&claim.task_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()
                    .map_err(|e| super::scheduler::store_err("lookup pre-provisioned wt", e))?;
                if let Some((id, repo, path, base_commit, wt_branch)) = row {
                    let claimed = s
                        .conn
                        .execute(
                            "UPDATE worktrees SET owner_dispatch_id = ?2
                             WHERE id = ?1 AND owner_dispatch_id IS NULL",
                            params![id, claim.dispatch_id],
                        )
                        .map_err(|e| super::scheduler::store_err("adopt race worktree", e))?;
                    if claimed == 1 {
                        return Ok(Some(ProvisionedWorktree {
                            worktree_id: id,
                            repo_root: PathBuf::from(repo),
                            worktree_path: PathBuf::from(path),
                            base_commit,
                            branch: wt_branch,
                            setup_config: None,
                            copied_ignored: vec![],
                        }));
                    }
                }
                Ok(None)
            })
            .ok()
            .flatten();

        // R3-07: ANY worktree, directory, or lease creation failure MUST clean up & record_start_failure!
        let provisioned = if let Some(adopted) = pre_provisioned {
            Some(adopted)
        } else {
            let repo_candidate = PathBuf::from(&project_id);
            let prov_res = if repo_candidate.join(".git").exists() {
                self.worktrees
                    .provision_attempt(
                        &self.service,
                        &self.config.worktree_base_dir,
                        &repo_candidate,
                        &base_ref,
                        &claim.run_id,
                        &claim.task_id,
                        &claim.dispatch_id,
                        &branch,
                        None,
                    )
                    .map(Some)
            } else if let Some(ref fallback_repo) = self.config.default_repo_root {
                if fallback_repo.join(".git").exists() {
                    self.worktrees
                        .provision_attempt(
                            &self.service,
                            &self.config.worktree_base_dir,
                            fallback_repo,
                            &base_ref,
                            &claim.run_id,
                            &claim.task_id,
                            &claim.dispatch_id,
                            &branch,
                            None,
                        )
                        .map(Some)
                } else {
                    Ok(None)
                }
            } else {
                Ok(None)
            };
            match prov_res {
                Ok(wt) => wt,
                Err(err) => {
                    self.cleanup_failed_start(&claim, None, None, None, &err)
                        .await;
                    return Err(err);
                }
            }
        };

        let cwd = if let Some(ref p) = provisioned {
            p.worktree_path.clone()
        } else {
            let dir = self
                .config
                .worktree_base_dir
                .join(&claim.run_id)
                .join(&claim.dispatch_id);
            if std::fs::create_dir_all(&dir).is_err() {
                let err = OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.worktreeDirCreate",
                );
                self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                    .await;
                return Err(err);
            }
            dir
        };

        self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
        let lease = match self.service.leases.issue(
            format!("{role}:{}", claim.task_id),
            principal_role,
            self.service.generation(),
            self.service.instance_id(),
            Some(claim.run_id.clone()),
            Some(claim.dispatch_id.clone()),
            claim.epoch as u64,
            "cli",
            now_ms(),
        ) {
            Ok(l) => l,
            Err(err) => {
                self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                    .await;
                return Err(err);
            }
        };
        let lease_file = match write_private_lease_file(
            &self.config.worktree_base_dir,
            &claim.dispatch_id,
            &lease.token,
        ) {
            Ok(f) => f,
            Err(err) => {
                self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                    .await;
                return Err(err);
            }
        };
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
                self.cleanup_failed_start(
                    &claim,
                    Some(&lease_file),
                    provisioned.as_ref(),
                    None,
                    &err,
                )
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
                Some(&lease_file),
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

    pub(super) async fn cleanup_failed_start(
        &self,
        claim: &ClaimedDispatch,
        lease_file: Option<&Path>,
        provisioned: Option<&ProvisionedWorktree>,
        actor: Option<&WorkerActor>,
        err: &OrchestrationError,
    ) {
        self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
        if let Some(lf) = lease_file {
            let _ = std::fs::remove_file(lf);
        }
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
}
