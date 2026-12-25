//! Continuous Rust orchestration supervisor loop (§4.1–§4.4, §5.1 / TASK-05, TASK-09a).
//!
//! Drives the complete real execution lifecycle without any WebView or hardcoded 3-step template:
//! claim_next -> isolated worktree -> scoped proxy lease (0600 private file / pipe, never argv) ->
//! provider actor (`CcActor`) -> native permission -> Approval ticket -> decision replay ->
//! `on_provider_idle` / `worker.done` -> stop with exit proof -> `confirm_stop` -> dep promotion -> `Run.settled`.

use super::acp_actor::{AcpActor, AcpLaunchPlan};
use super::actor_io::{PendingPermission, PermissionDecision, PermissionKey, ProcessExitProof};
use super::adapters::{AcpProtocolVersion, AdapterEvent, AdapterEventEnvelope};
use super::approval::OperationPlan;
use super::cc_actor::{CcActor, CcLaunchPlan};
use super::cli_install::resolve_managed_cli_binary;
use super::codex_actor::{CodexActor, CodexLaunchPlan};
use super::contract::{ErrorCode, OrchestrationError, PrincipalRole};
use super::scheduler::ClaimedDispatch;
use super::service::OrchestrationService;
use super::store::now_ms;
use super::usage_ledger::CanonicalUsageInput;
use super::worktree_mgr::{ProvisionedWorktree, WorktreeManager};
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::{Mutex, broadcast};

#[derive(Debug, Clone)]
pub struct SupervisorConfig {
    pub claude_binary: String,
    pub cli_binary: Option<PathBuf>,
    pub worktree_base_dir: PathBuf,
    pub default_repo_root: Option<PathBuf>,
    pub proxy_url: Option<String>,
}

#[derive(Clone)]
enum WorkerActor {
    Claude(Arc<CcActor>),
    Codex(Arc<CodexActor>),
    Acp(Arc<AcpActor>),
}

impl WorkerActor {
    fn pending_permissions(&self) -> Vec<PendingPermission> {
        match self {
            Self::Claude(a) => a.pending_permissions(),
            Self::Codex(a) => a.pending_permissions(),
            Self::Acp(a) => a.pending_permissions(),
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<AdapterEventEnvelope> {
        match self {
            Self::Claude(a) => a.subscribe(),
            Self::Codex(a) => a.subscribe(),
            Self::Acp(a) => a.subscribe(),
        }
    }

    async fn answer_permission(
        &self,
        key: &PermissionKey,
        decision: PermissionDecision,
    ) -> Result<(), OrchestrationError> {
        match self {
            Self::Claude(a) => a.answer_permission(key, decision).await,
            Self::Codex(a) => a.answer_permission(key, decision).await,
            Self::Acp(a) => {
                let opt = match decision {
                    PermissionDecision::AllowOnce { .. } => "allow_once",
                    PermissionDecision::DenyOnce { .. } => "reject_once",
                };
                a.answer_permission(key, opt, false).await
            }
        }
    }

    async fn stop(&self) -> ProcessExitProof {
        match self {
            Self::Claude(a) => a.stop().await,
            Self::Codex(a) => a.stop().await,
            Self::Acp(a) => a.stop().await,
        }
    }
}

struct ActiveWorker {
    claim: ClaimedDispatch,
    agent_id: String,
    actor: WorkerActor,
    worktree: Option<ProvisionedWorktree>,
    lease_file: Option<PathBuf>,
    approval_keys: HashMap<String, PermissionKey>,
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

    /// Execute one scheduling step: claim an eligible ready or resumed task, provision its
    /// isolated worktree (if a Git repo is configured), mint a scoped proxy lease (stored in a
    /// `0600` private file — never in argv), spawn the windowless `CcActor`, and submit the task brief.
    pub async fn tick_claim_and_launch(
        &self,
    ) -> Result<Option<ClaimedDispatch>, OrchestrationError> {
        if self.service.is_frozen() || self.service.is_read_only() {
            return Ok(None);
        }
        let Some(claim) = self.service.commit(|s| s.claim_next(now_ms()))? else {
            return Ok(None);
        };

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

        // Resolve working directory: real isolated Git worktree if `project_id` is a Git repo,
        // otherwise an isolated per-dispatch workspace dir under `worktree_base_dir`.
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

        // Mint fresh scoped lease bound to `(run_id, dispatch_id, epoch, audience="cli")` and write
        // to a private 0600 file inside runtime dir (never argv!).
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

        let mut extra_env = vec![
            ("TAOMNI_RUN_ID".into(), claim.run_id.clone()),
            ("TAOMNI_TASK_ID".into(), claim.task_id.clone()),
            ("TAOMNI_DISPATCH_ID".into(), claim.dispatch_id.clone()),
            (
                "TAOMNI_LEASE_FILE".into(),
                lease_file.to_string_lossy().into_owned(),
            ),
            ("TAOMNI_AGENT_ID".into(), agent_id.clone()),
        ];
        if let Some(dir) = self.service.data_dir() {
            extra_env.push((
                "TAOMNI_PROFILE_DIR".into(),
                dir.to_string_lossy().into_owned(),
            ));
        }
        let resolved_cli = self.config.cli_binary.clone().or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| resolve_managed_cli_binary(&exe).ok())
                .map(|r| r.path)
        });
        if let Some(ref cli) = resolved_cli {
            extra_env.push(("TAOMNI_CLI_BIN".into(), cli.to_string_lossy().into_owned()));
        }

        let brief = format!("TASK:{}:{}:{}", claim.task_id, claim.dispatch_id, title);
        let lower_agent = agent_id.to_lowercase();
        let actor_res: Result<WorkerActor, OrchestrationError> = if lower_agent.contains("codex") {
            let bin = self
                .codex_binary
                .clone()
                .unwrap_or_else(|| "codex".to_string());
            let cwd_str = cwd.to_string_lossy().into_owned();
            match CodexActor::spawn(CodexLaunchPlan {
                binary: bin,
                worktree_cwd: cwd,
                attempt_epoch: claim.epoch as u64,
                context_generation: claim.attempt_seq as u64,
                resume_thread_id: None,
                model: None,
                approval_policy: "on-request".into(),
                sandbox: "workspace-write".into(),
                proxy_url: self.config.proxy_url.clone(),
                extra_args: vec![],
                extra_env,
            })
            .await
            {
                Ok(a) => {
                    let a = Arc::new(a);
                    a.start_or_resume_thread(None, &cwd_str, "on-request", "workspace-write")
                        .await?;
                    a.start_turn(&brief).await?;
                    Ok(WorkerActor::Codex(a))
                }
                Err(e) => Err(e),
            }
        } else if lower_agent.starts_with("acp") || lower_agent.contains("gemini") {
            let bin = self
                .acp_binary
                .clone()
                .unwrap_or_else(|| "gemini".to_string());
            let cwd_str = cwd.to_string_lossy().into_owned();
            match AcpActor::spawn(AcpLaunchPlan {
                binary: bin,
                args: vec!["--acp".into()],
                worktree_cwd: cwd,
                requested_version: AcpProtocolVersion::V1,
                attempt_epoch: claim.epoch as u64,
                context_generation: claim.attempt_seq as u64,
                proxy_url: self.config.proxy_url.clone(),
                extra_env,
            })
            .await
            {
                Ok(a) => {
                    let a = Arc::new(a);
                    a.ensure_session(None, &cwd_str).await?;
                    let a_bg = a.clone();
                    let brief_bg = brief.clone();
                    tokio::spawn(async move {
                        let _ = a_bg.prompt(&brief_bg).await;
                    });
                    Ok(WorkerActor::Acp(a))
                }
                Err(e) => Err(e),
            }
        } else {
            match CcActor::spawn(CcLaunchPlan {
                binary: self.config.claude_binary.clone(),
                worktree_cwd: cwd,
                attempt_epoch: claim.epoch as u64,
                context_generation: claim.attempt_seq as u64,
                resume_session_id: None,
                permission_prompts_host: true,
                restricted: true,
                extra_args: vec![],
                proxy_url: self.config.proxy_url.clone(),
                extra_env,
            })
            .await
            {
                Ok(a) => {
                    let a = Arc::new(a);
                    a.submit_prompt(&brief).await?;
                    Ok(WorkerActor::Claude(a))
                }
                Err(e) => Err(e),
            }
        };

        let actor = match actor_res {
            Ok(a) => a,
            Err(err) => {
                self.service.leases.revoke_for_dispatch(&claim.dispatch_id);
                let _ = std::fs::remove_file(&lease_file);
                let _ = self.service.commit(|s| {
                    s.record_start_failure(&claim.dispatch_id, &err.message_key, now_ms())
                        .map(|_| ())
                });
                return Err(err);
            }
        };

        self.service.commit(|s| {
            s.mark_dispatch_active(&claim.dispatch_id, now_ms())
                .map(|_| ())
        })?;

        self.workers.lock().await.insert(
            claim.dispatch_id.clone(),
            ActiveWorker {
                claim: claim.clone(),
                agent_id,
                actor,
                worktree: provisioned,
                lease_file: Some(lease_file),
                approval_keys: HashMap::new(),
            },
        );
        Ok(Some(claim))
    }

    /// Bridge a pending native provider permission into a durable SQLite `Approval` ticket.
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

    /// Forward an already-decided SQLite approval back to the original provider permission request.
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

    /// Wait for the active worker's current turn to hit `ForegroundEnded` or `Disconnected`,
    /// persisting any real-time `UsageObserved` into `usage_records`, then settling or releasing slot.
    pub async fn finish_or_idle_dispatch(
        &self,
        dispatch_id: &str,
    ) -> Result<Option<ProcessExitProof>, OrchestrationError> {
        let (actor, agent_id) = {
            let workers = self.workers.lock().await;
            workers
                .get(dispatch_id)
                .map(|w| (w.actor.clone(), w.agent_id.clone()))
        }
        .ok_or_else(|| {
            OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.dispatchNotFound")
        })?;
        let mut rx = actor.subscribe();
        let service = self.service.clone();
        let disp_owned = dispatch_id.to_string();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                match rx.recv().await {
                    Ok(env) => match env.event {
                        AdapterEvent::UsageObserved {
                            input,
                            cache_read,
                            cache_write,
                            output,
                        } => {
                            let rec = CanonicalUsageInput {
                                record_key: format!(
                                    "rt:{}:{}:{}",
                                    disp_owned, env.session_ref, env.source_seq
                                ),
                                source_kind: "realtime_provisional".into(),
                                provider_instance: agent_id.clone(),
                                account_scope: "default".into(),
                                model: agent_id.clone(),
                                session_id: env.session_ref.clone(),
                                turn_id: env.turn_ref.clone(),
                                request_id: None,
                                dispatch_id: Some(disp_owned.clone()),
                                category: "primary".into(),
                                non_cached_input: input,
                                cache_read,
                                cache_write_5m: cache_write,
                                cache_write_1h: 0,
                                output,
                                reasoning: 0,
                                usage_quality: "provisional".into(),
                                reported_cost_nano: None,
                                observed_at_ms: now_ms(),
                                correction_reason: None,
                            };
                            let _ = service
                                .commit(|s| s.upsert_canonical_usage(&rec, now_ms()).map(|_| ()));
                        }
                        AdapterEvent::ForegroundEnded { .. }
                        | AdapterEvent::Disconnected { .. } => {
                            break;
                        }
                        _ => {}
                    },
                    Err(_) => break,
                }
            }
        })
        .await;

        let state: String = self
            .service
            .with_store(|s| {
                s.conn
                    .query_row(
                        "SELECT state FROM dispatches WHERE id = ?1",
                        [dispatch_id],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())
            })
            .unwrap_or_default();

        if state == "stopping" {
            let proof = self.stop_and_settle(dispatch_id).await?;
            return Ok(Some(proof));
        }
        if state == "active" {
            let _ = self
                .service
                .commit(|s| s.on_provider_idle(dispatch_id, now_ms()).map(|_| ()));
        }
        Ok(None)
    }

    /// Stop a worker's process group, revoke its lease, remove its private lease file,
    /// confirm stop in SQLite, settle Run if complete, and safely clean up its worktree.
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
                let _ = self
                    .worktrees
                    .safe_cleanup(&self.service, &wt.worktree_id, &proof);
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

fn write_private_lease_file(
    base_dir: &Path,
    dispatch_id: &str,
    token: &str,
) -> Result<PathBuf, OrchestrationError> {
    let dir = base_dir.join(".leases");
    std::fs::create_dir_all(&dir).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.leaseDirCreate",
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let path = dir.join(format!("{dispatch_id}.lease"));
    std::fs::write(&path, format!("{token}\n")).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.leaseWriteFailed",
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(path)
}
