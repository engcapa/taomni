//! Supervisor dispatch launch & failure-cleanup routines (split from `supervisor.rs`, R3-01/02/07).

use super::actor_io::ProcessExitProof;
use super::adapters::LivenessState;
use super::contract::{ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::ClaimedDispatch;
use super::store::now_ms;
use super::supervisor::{ActiveWorker, OrchestrationSupervisor};
use super::supervisor_actors::{WorkerActor, build_worker_env, spawn_and_submit_actor};
use super::supervisor_context::{
    build_structured_launch_brief, load_upstream_artifacts, materialize_upstream_artifact_tree,
    resolve_launch_repo_and_base, task_requires_git_repo,
};
use super::worktree_mgr::ProvisionedWorktree;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[path = "supervisor_followup.rs"]
mod followup;
#[path = "supervisor_resident.rs"]
mod resident;

fn is_scope_read_only(requested_scope_raw: &str) -> bool {
    let scopes: Vec<String> = serde_json::from_str(requested_scope_raw).unwrap_or_default();
    !scopes.iter().any(|s| s == "worktree:write")
}

impl OrchestrationSupervisor {
    pub(super) async fn launch_resumed_dispatch(
        &self,
        claim: ClaimedDispatch,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        let mut retired_proof: Option<ProcessExitProof> = None;
        // R3-07: Transition queued wakes to `delivering` (NOT `delivered`!) BEFORE sending so
        // failure/crash leaves them reconcilable without duplicate delivery!
        let (wake_ids, answer_prompt, role, agent_id, spec_raw, scope_raw) =
            match self.service.commit(|s| {
                let (agent_id, role, spec_raw, scope_raw): (String, String, String, String) = s
                    .conn
                    .query_row(
                        "SELECT t.agent_id, t.role, t.spec_json, t.requested_scope_json FROM tasks t WHERE t.id = ?1",
                        [&claim.task_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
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
            Ok((ids, prompt, role, agent_id, spec_raw, scope_raw))
        }) {
            Ok(v) => v,
            Err(err) => {
                self.fence_failed_resume(&claim, retired_proof.as_ref()).await?;
                return Err(err);
            }
        };

        let principal_role = if role == "coordinator" {
            PrincipalRole::Coordinator
        } else {
            PrincipalRole::Worker
        };

        self.service.leases.revoke_for_dispatch_epoch(
            &claim.dispatch_id,
            &claim.run_id,
            claim.epoch as u64,
        );
        if let Some(old_epoch) = claim.epoch.checked_sub(1) {
            self.service.leases.revoke_for_dispatch_epoch(
                &claim.dispatch_id,
                &claim.run_id,
                old_epoch as u64,
            );
        }
        let had_resident = match self.guard_resident_before_lease(&claim).await {
            Ok(found) => found,
            Err(error) => {
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                return Err(error);
            }
        };
        let strict = serde_json::from_str::<Value>(&spec_raw)
            .ok()
            .is_some_and(|spec| spec["turnMode"] == "strict");
        #[cfg(any(windows, target_os = "macos"))]
        if self.managed && agent_id == "acp-v2" && (!had_resident || strict) {
            self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
            self.fence_failed_resume(&claim, None).await?;
            return Err(super::provider_private::unavailable());
        }
        // A stdio peer is bound to one issuance. Reopen a resumable
        // coordinator only after a verified stop and a new lease. V1
        // resident-only peers may lack session/load and cannot be replaced.
        let reopen = strict
            || (agent_id != "ACP · Gemini"
                && super::delegate_authority::enabled(self.managed, &role, &agent_id, &scope_raw));
        if reopen {
            let checked = {
                let mut workers = self.workers.lock().await;
                (|| {
                    if let Some(w) = workers.get(&claim.dispatch_id) {
                        self.service
                            .commit(|s| s.verify_stopped_handoff(&w.claim, &claim))?;
                        if w.pending_resume.as_ref() != Some(&claim) {
                            return Err(OrchestrationError::new(
                                ErrorCode::Conflict,
                                false,
                                "orch.error.resumeContextMissing",
                            ));
                        }
                    }
                    Ok(workers.remove(&claim.dispatch_id))
                })()
            };
            let resident = match checked {
                Ok(worker) => worker,
                Err(error) => {
                    self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                    self.fence_failed_resume(&claim, None).await?;
                    return Err(error);
                }
            };
            if let Some(worker) = resident {
                if let Some(file) = worker.lease_file.as_ref() {
                    let _ = file.retire();
                }
                let proof = worker.actor.stop().await;
                let clean_exit = proof.confirmed_exited
                    && proof.liveness == LivenessState::ExitedReclaimed
                    && proof.exit_code == Some(0);
                retired_proof = Some(proof);
                if !clean_exit {
                    self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                    self.fence_failed_resume(&claim, retired_proof.as_ref())
                        .await?;
                    return Err(OrchestrationError::new(
                        ErrorCode::EffectUnknown,
                        false,
                        "orch.error.resumeContextMissing",
                    ));
                }
            }
        }
        let lease = match super::launch_admission::issue(|| {
            self.service.leases.issue(
                format!("{role}:{}", claim.task_id),
                principal_role,
                self.service.generation(),
                self.service.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now_ms(),
            )
        }) {
            Ok(l) => l,
            Err(err) => {
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                self.fence_failed_resume(&claim, retired_proof.as_ref())
                    .await?;
                return Err(err);
            }
        };
        let lease_file =
            match super::lease_renewal::publish(self, &claim, &lease, &agent_id, &scope_raw) {
                Ok(f) => f,
                Err(err) => {
                    self.service.leases.revoke_for_dispatch_epoch(
                        &claim.dispatch_id,
                        &claim.run_id,
                        claim.epoch as u64,
                    );
                    self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                    self.fence_failed_resume(&claim, retired_proof.as_ref())
                        .await?;
                    return Err(err);
                }
            };

        // Path A: Resident actor still alive -> subscribe BEFORE follow-up so fast turn events
        // (`PromptAccepted`, `UsageObserved`, `ForegroundEnded`) are NEVER missed, then confirm `delivered`!
        let resident = match self
            .prepare_resident_followup(&claim, &lease_file, &lease.token, had_resident && !reopen)
            .await
        {
            Ok(found) => found,
            Err(error) => {
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                if let Some(proof) = retired_proof.as_ref() {
                    self.fence_failed_resume(&claim, Some(proof)).await?;
                }
                return Err(error);
            }
        };
        if let Some((actor, pre_rx)) = resident {
            match actor
                .submit_followup(self, &claim, &lease_file, &answer_prompt)
                .await
            {
                Ok(()) => {
                    if let Some(rx) = pre_rx {
                        let mut workers = self.workers.lock().await;
                        if let Some(w) = workers.get_mut(&claim.dispatch_id) {
                            if !w.pump_spawned {
                                w.initial_rx = Some(rx);
                            }
                        }
                    }
                    // Await native PromptAccepted before confirming wakes.
                    return Ok(Some(claim));
                }
                Err(_) => {
                    // The owned current actor is stopped by the shared fence path.
                    self.service.leases.revoke_for_dispatch_epoch(
                        &claim.dispatch_id,
                        &claim.run_id,
                        claim.epoch as u64,
                    );
                    let _ = lease_file.retire();
                    self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                    self.fence_failed_resume(&claim, retired_proof.as_ref())
                        .await?;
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
                self.service.leases.revoke_for_dispatch_epoch(
                    &claim.dispatch_id,
                    &claim.run_id,
                    claim.epoch as u64,
                );
                let _ = lease_file.retire();
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                self.fence_failed_resume(&claim, retired_proof.as_ref())
                    .await?;
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.resumeContextMissing",
                ));
            }
        };

        let Some(resume_sid) = native_sid else {
            self.service.leases.revoke_for_dispatch_epoch(
                &claim.dispatch_id,
                &claim.run_id,
                claim.epoch as u64,
            );
            let _ = lease_file.retire();
            self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
            self.fence_failed_resume(&claim, retired_proof.as_ref())
                .await?;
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
                self.service.leases.revoke_for_dispatch_epoch(
                    &claim.dispatch_id,
                    &claim.run_id,
                    claim.epoch as u64,
                );
                let _ = lease_file.retire();
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                self.fence_failed_resume(&claim, retired_proof.as_ref())
                    .await?;
                return Err(OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.worktreeDirCreate",
                ));
            }
            (dir, None)
        };

        let mut extra_env =
            build_worker_env(&self.service, &self.config, &claim, &agent_id, &lease_file);
        if self.managed {
            extra_env.push(("TAOMNI_MANAGED_PROVIDER".into(), "1".into()));
        }
        let resume_spec: Value =
            serde_json::from_str(&spec_raw).unwrap_or_else(|_| serde_json::json!({}));
        let explicit_model = resume_spec
            .get("modelId")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let read_only = is_scope_read_only(&scope_raw);
        match spawn_and_submit_actor(
            &self.config,
            self.codex_binary.as_deref(),
            self.acp_binary.as_deref(),
            &claim,
            &agent_id,
            explicit_model.as_deref(),
            super::run_budget::launch_limit(&resume_spec),
            read_only,
            cwd,
            Some(resume_sid.clone()),
            &answer_prompt,
            super::delegate_server::Server::for_launch(self.managed, &role, &scope_raw, &extra_env),
            extra_env,
        )
        .await
        {
            Ok((actor, rx, _resolved)) => {
                // Await native PromptAccepted before confirming wakes.
                self.workers.lock().await.insert(
                    claim.dispatch_id.clone(),
                    ActiveWorker {
                        claim: claim.clone(),
                        pending_resume: None,
                        event_cursor: super::actor_event_cursor::ActorEventCursor::new(
                            claim.epoch as u64,
                            claim.epoch as u64,
                            Some(resume_sid),
                        ),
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
            Err(failure) => {
                self.service.leases.revoke_for_dispatch_epoch(
                    &claim.dispatch_id,
                    &claim.run_id,
                    claim.epoch as u64,
                );
                let _ = lease_file.retire();
                self.finalize_wake_delivery(&wake_ids, "delivery_unknown");
                // Never use the old actor's proof after new spawn admission.
                self.fence_failed_resume(&claim, failure.exit.as_ref())
                    .await?;
                Err(failure.error)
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
                    "SELECT r.project_id, r.base_ref, r.objective, t.title, t.agent_id, t.branch, t.role, t.parent_task_id, t.spec_json, t.requested_scope_json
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
                            r.get::<_, String>(6)?,
                            r.get::<_, Option<String>>(7)?,
                            r.get::<_, String>(8)?,
                            r.get::<_, String>(9)?,
                        ))
                    },
                )
                .map_err(|e| e.to_string())
        });
        let (
            project_id,
            base_ref,
            objective,
            title,
            agent_id,
            branch,
            role,
            _parent_task_id,
            spec_raw,
            scope_raw,
        ) = match lookup {
            Ok(v) => v,
            Err(_) => {
                let err =
                    OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.taskNotFound");
                self.cleanup_failed_start(&claim, None, None, None, &err)
                    .await;
                return Err(err);
            }
        };
        let spec_val: Value =
            serde_json::from_str(&spec_raw).unwrap_or_else(|_| serde_json::json!({}));
        let explicit_model = spec_val
            .get("modelId")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let read_only = is_scope_read_only(&scope_raw);
        let is_code_task = task_requires_git_repo(&spec_val, &scope_raw);

        let principal_role = if role == "coordinator" {
            PrincipalRole::Coordinator
        } else {
            PrincipalRole::Worker
        };

        // R3-01: Adopt any pre-provisioned unowned worktree (e.g. from `race.create`) first!
        let offline_text = cfg!(any(windows, target_os = "macos"))
            && self.managed
            && super::acp_peer::requested(&agent_id);
        let pre_provisioned: Option<ProvisionedWorktree> = self
            .service
            .commit(|s| {
                if offline_text { return Ok(None); }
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

        // R4-07: Resolve pinned/authorized Git repo & base commit; NEVER silently fall back to an
        // empty directory when a code task's repository or pinned OID is missing!
        let mut provisioned = if offline_text {
            None
        } else if let Some(adopted) = pre_provisioned {
            Some(adopted)
        } else {
            let resolved_repo = match resolve_launch_repo_and_base(
                &self.service,
                &self.config,
                &claim.run_id,
                &project_id,
                &base_ref,
                is_code_task,
            ) {
                Ok(v) => v,
                Err(err) => {
                    self.cleanup_failed_start(&claim, None, None, None, &err)
                        .await;
                    return Err(err);
                }
            };
            match resolved_repo {
                Some((repo_root, resolved_commit)) => match self.worktrees.provision_attempt(
                    &self.service,
                    &self.config.worktree_base_dir,
                    &repo_root,
                    &resolved_commit,
                    &claim.run_id,
                    &claim.task_id,
                    &claim.dispatch_id,
                    &branch,
                    None,
                ) {
                    Ok(wt) => Some(wt),
                    Err(err) => {
                        self.cleanup_failed_start(&claim, None, None, None, &err)
                            .await;
                        return Err(err);
                    }
                },
                None => None,
            }
        };

        #[cfg(target_os = "linux")]
        if let Err(err) = super::worktree_mgr::inputs::prepare(
            &self.worktrees,
            &self.service,
            &claim,
            self.managed,
            provisioned.as_mut(),
        ) {
            self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                .await;
            return Err(err);
        }

        // R4-07: Load upstream completed DAG / revision artifacts and materialize the latest
        // preserved upstream tree into this worktree so verify/revision sees upstream edits!
        let upstreams = match self
            .service
            .with_store(|s| load_upstream_artifacts(s, &claim.task_id))
        {
            Ok(rows) => rows,
            Err(_) => {
                let err = OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.upstreamArtifactMissing",
                );
                self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                    .await;
                return Err(err);
            }
        };
        let materialized_tree = if let Some(ref p) = provisioned {
            match materialize_upstream_artifact_tree(&p.worktree_path, &spec_val, &upstreams) {
                Ok(oid) => oid,
                Err(err) => {
                    self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                        .await;
                    return Err(err);
                }
            }
        } else {
            None
        };

        let cwd = if offline_text {
            self.config.worktree_base_dir.clone()
        } else if let Some(ref p) = provisioned {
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
        let lease = match super::launch_admission::issue(|| {
            self.service.leases.issue(
                format!("{role}:{}", claim.task_id),
                principal_role,
                self.service.generation(),
                self.service.instance_id(),
                Some(claim.run_id.clone()),
                Some(claim.dispatch_id.clone()),
                claim.epoch as u64,
                "cli",
                now_ms(),
            )
        }) {
            Ok(l) => l,
            Err(err) => {
                self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                    .await;
                return Err(err);
            }
        };
        let lease_file =
            match super::lease_renewal::publish(self, &claim, &lease, &agent_id, &scope_raw) {
                Ok(f) => f,
                Err(err) => {
                    self.cleanup_failed_start(&claim, None, provisioned.as_ref(), None, &err)
                        .await;
                    return Err(err);
                }
            };
        let mut extra_env =
            build_worker_env(&self.service, &self.config, &claim, &agent_id, &lease_file);
        if self.managed {
            extra_env.push(("TAOMNI_MANAGED_PROVIDER".into(), "1".into()));
        }
        let direct_gemini = agent_id == "ACP · Gemini"
            && serde_json::from_str::<Vec<String>>(&scope_raw)
                .is_ok_and(|v| v.iter().any(|s| s == "model.request"));
        let brief = if offline_text || direct_gemini {
            objective.clone()
        } else {
            self.service
                .with_store(|s| {
                    Ok(build_structured_launch_brief(
                        s,
                        &claim.task_id,
                        &claim.dispatch_id,
                        &title,
                        &objective,
                        &spec_raw,
                        &spec_val,
                        &upstreams,
                        materialized_tree.as_deref(),
                    ))
                })
                .unwrap_or_else(|_| {
                    format!(
                        "TASK:{}:{}:{}\nRUN_OBJECTIVE: {}",
                        claim.task_id, claim.dispatch_id, title, objective
                    )
                })
        };

        let (actor, rx, resolved_model) = match spawn_and_submit_actor(
            &self.config,
            self.codex_binary.as_deref(),
            self.acp_binary.as_deref(),
            &claim,
            &agent_id,
            explicit_model.as_deref(),
            super::run_budget::launch_limit(&spec_val),
            read_only,
            cwd,
            None,
            &brief,
            super::delegate_server::Server::for_launch(self.managed, &role, &scope_raw, &extra_env),
            extra_env,
        )
        .await
        {
            Ok(triple) => triple,
            Err(failure) => {
                self.cleanup_failed_start_with_proof(
                    &claim,
                    Some(&lease_file),
                    provisioned.as_ref(),
                    None,
                    failure.exit,
                    &failure.error,
                )
                .await;
                return Err(failure.error);
            }
        };
        if let Some(ref actual_model) = resolved_model.model {
            let _ = self.service.commit(|s| {
                let _ = s.conn.execute(
                    "UPDATE tasks SET spec_json = json_set(spec_json, '$.resolvedProvider', ?2, '$.resolvedModel', ?3)
                     WHERE id = ?1",
                    params![claim.task_id, resolved_model.provider_instance, actual_model],
                );
                Ok(())
            });
        }

        if let Err(err) = self.service.commit(|s| {
            s.mark_dispatch_active(&claim.dispatch_id, now_ms())
                .map(|_| ())
        }) {
            self.cleanup_failed_start(
                &claim,
                Some(&lease_file),
                provisioned.as_ref(),
                Some(&actor),
                &OrchestrationError::new(ErrorCode::EffectUnknown, false, &err.message_key),
            )
            .await;
            return Err(err);
        }

        self.workers.lock().await.insert(
            claim.dispatch_id.clone(),
            ActiveWorker {
                claim: claim.clone(),
                pending_resume: None,
                event_cursor: super::actor_event_cursor::ActorEventCursor::new(
                    claim.epoch as u64,
                    claim.epoch as u64,
                    None,
                ),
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
}
