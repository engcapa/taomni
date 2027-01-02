//! Revalidate the Core's resident provider identity before lease rotation and
//! before a new prompt. A failed check is a terminal fence, never a fresh
//! session or a silent fallback to a different provider.
use super::super::supervisor_lease::PublishedLease;
use super::super::{
    adapters::AdapterEventEnvelope,
    contract::{ErrorCode, OrchestrationError, PrincipalRole},
    grant_lineage,
    scheduler::{ClaimedDispatch, store_err, store_msg_err},
    store::now_ms,
    supervisor::{ActiveWorker, OrchestrationSupervisor},
    supervisor_actors::{WorkerActor, build_worker_env, resolve_provider_model},
};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::sync::broadcast;

type ResidentActor = (
    WorkerActor,
    Option<broadcast::Receiver<AdapterEventEnvelope>>,
);

struct LiveContext {
    agent: String,
    role: String,
    model: Option<String>,
    read_only: bool,
    worktree: Option<(String, PathBuf, bool)>,
}

fn missing() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.resumeContextMissing",
    )
}

impl OrchestrationSupervisor {
    fn live_resident_context(
        &self,
        claim: &ClaimedDispatch,
    ) -> Result<LiveContext, OrchestrationError> {
        if self.service.is_frozen() || self.service.is_read_only() {
            return Err(missing());
        }
        self.service.with_store(|s| {
            let (agent, role, spec, scope): (String, String, String, String) = s.conn.query_row(
                "SELECT t.agent_id,t.role,t.spec_json,t.requested_scope_json
                 FROM tasks t JOIN runs r ON r.id=t.run_id JOIN dispatches d ON d.task_id=t.id
                 WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND r.state='active'
                   AND d.epoch=?4 AND d.attempt_seq=?5 AND d.state='active' AND d.slot_held=1
                   AND d.fenced_at IS NULL AND t.active_dispatch_id=d.id
                   AND d.agent_id=t.agent_id AND t.state IN ('running','waiting_input')",
                params![claim.dispatch_id,claim.task_id,claim.run_id,claim.epoch,claim.attempt_seq],
                |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
            ).map_err(|e|e.to_string())?;
            let spec: Value = serde_json::from_str(&spec).map_err(|e|e.to_string())?;
            let scope: Vec<String> = serde_json::from_str(&scope).map_err(|e|e.to_string())?;
            grant_lineage::dispatch_binding(s, &claim.run_id, &claim.dispatch_id, now_ms())
                .map_err(|e|e.message_key)?;
            let worktree = s.conn.query_row(
                "SELECT id,worktree_path,quarantined FROM worktrees WHERE owner_dispatch_id=?1",
                [&claim.dispatch_id],
                |r| Ok((r.get::<_,String>(0)?,PathBuf::from(r.get::<_,String>(1)?),r.get::<_,bool>(2)?)),
            ).optional().map_err(|e|e.to_string())?;
            Ok(LiveContext {
                agent, role, model:spec["modelId"].as_str().map(str::to_owned),
                read_only:!scope.iter().any(|s|s=="worktree:write"), worktree,
            })
        }).map_err(|_|missing())
    }

    fn verify_resident(
        &self,
        worker: &ActiveWorker,
        claim: &ClaimedDispatch,
        context: &LiveContext,
        rotation: Option<(&Path, &str)>,
    ) -> Result<(), OrchestrationError> {
        let old = &worker.claim;
        if worker.pending_resume.as_ref() != Some(claim)
            || old.dispatch_id != claim.dispatch_id
            || old.run_id != claim.run_id
            || old.task_id != claim.task_id
            || old.attempt_seq != claim.attempt_seq
            || old.epoch.checked_add(1) != Some(claim.epoch)
            || worker.agent_id != context.agent
        {
            return Err(missing());
        }
        self.verify_provider(
            &worker.actor,
            worker.worktree.as_ref(),
            worker.lease_file.as_deref().ok_or_else(missing)?,
            claim,
            context,
            rotation,
        )
    }

    pub(in crate::orchestration) fn check_renewal_context(
        &self,
        actor: &WorkerActor,
        worktree: Option<&crate::orchestration::worktree_mgr::ProvisionedWorktree>,
        lease_file: &Path,
        claim: &ClaimedDispatch,
        agent: &str,
    ) -> Result<(), OrchestrationError> {
        let ctx = self.live_resident_context(claim)?;
        if agent != ctx.agent {
            return Err(missing());
        }
        #[cfg(target_os = "linux")]
        if let WorkerActor::Pty(pty) = actor {
            return pty.authority_live().then_some(()).ok_or_else(missing);
        }
        self.verify_provider(actor, worktree, lease_file, claim, &ctx, None)
    }

    fn verify_provider(
        &self,
        actor: &WorkerActor,
        worktree: Option<&crate::orchestration::worktree_mgr::ProvisionedWorktree>,
        lease_file: &Path,
        claim: &ClaimedDispatch,
        context: &LiveContext,
        rotation: Option<(&Path, &str)>,
    ) -> Result<(), OrchestrationError> {
        let resolved = resolve_provider_model(&context.agent, context.model.as_deref())?;
        if resolved.adapter != actor.adapter() {
            return Err(missing());
        }
        if let super::super::supervisor_actors::WorkerActor::Acp(actor) = actor {
            if resolved.adapter == super::super::supervisor_actors::ResolvedAdapter::AcpV2
                && actor.peer_pin.as_ref() != Some(&super::super::acp_peer::Pin::configured()?)
            {
                return Err(missing());
            }
        }
        let cwd = match (worktree, &context.worktree) {
            (Some(wt), Some((id, path, false)))
                if &wt.worktree_id == id && &wt.worktree_path == path =>
            {
                path.clone()
            }
            (None, None) => self
                .config
                .worktree_base_dir
                .join(&claim.run_id)
                .join(&claim.dispatch_id),
            _ => return Err(missing()),
        };
        let rotated_token = if let Some((path, token)) = rotation {
            if path != lease_file {
                return Err(missing());
            }
            let principal = self.service.leases.verify(
                token,
                self.service.generation(),
                self.service.instance_id(),
                "cli",
                Some(claim.epoch as u64),
                now_ms(),
            )?;
            let role = if context.role == "coordinator" {
                PrincipalRole::Coordinator
            } else {
                PrincipalRole::Worker
            };
            if principal.run_id.as_deref() != Some(claim.run_id.as_str())
                || principal.dispatch_id.as_deref() != Some(claim.dispatch_id.as_str())
                || principal.epoch != Some(claim.epoch as u64)
                || principal.subject != format!("{}:{}", context.role, claim.task_id)
                || principal.role != role
            {
                return Err(missing());
            }
            Some(token)
        } else {
            None
        };

        let mut env = build_worker_env(
            &self.service,
            &self.config,
            claim,
            &context.agent,
            lease_file,
        );
        env.extend([
            ("TAOMNI_MANAGED_PROVIDER".into(), "1".into()),
            (
                "TAOMNI_PROVIDER_INSTANCE".into(),
                resolved.provider_instance.into(),
            ),
            ("TAOMNI_PROVIDER_RESUME".into(), "1".into()),
        ]);
        if context.read_only {
            env.push(("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()));
        }
        let binary = resolved.adapter.binary(
            &self.config,
            self.codex_binary.as_deref(),
            self.acp_binary.as_deref(),
        )?;
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if resolved.adapter == super::super::supervisor_actors::ResolvedAdapter::AcpV2
            && super::super::acp_peer::Pin::configured()?.text_only()
        {
            let super::super::supervisor_actors::WorkerActor::Acp(actor) = actor else {
                return Err(missing());
            };
            if !context.read_only
                || context.role != "worker"
                || context.worktree.is_some()
                || context.model.is_some()
            {
                return Err(missing());
            }
            return actor.verify_text(&self.service, claim, lease_file, rotated_token, binary);
        }
        let current_images = || -> Result<(), OrchestrationError> {
            #[cfg(target_os = "linux")]
            if resolved.adapter == super::super::supervisor_actors::ResolvedAdapter::AcpV2 {
                let WorkerActor::Acp(actor) = actor else {
                    return Err(missing());
                };
                let cli = env
                    .iter()
                    .find(|(key, _)| key == "TAOMNI_CLI_BIN")
                    .map(|(_, value)| Path::new(value))
                    .ok_or_else(missing)?;
                if !actor.managed_images_match_paths(Path::new(binary), cli) {
                    return Err(missing());
                }
            }
            Ok(())
        };
        current_images()?;
        super::super::provider_guard::verify_resident_binding(
            binary,
            &cwd,
            &env,
            self.service.generation(),
            self.service.instance_id(),
            rotated_token,
        )?;
        current_images()
    }

    /// Stop the owned actor and persist the same grant/dispatch/session fence
    /// used for abnormal disconnects. If exit cannot be proved, its private
    /// provider context remains quarantined; do not replay the current wake.
    async fn reject_resident(
        &self,
        claim: &ClaimedDispatch,
        rotation: Option<&PublishedLease>,
        error: OrchestrationError,
    ) -> OrchestrationError {
        self.service.leases.revoke_for_dispatch_epoch(
            &claim.dispatch_id,
            &claim.run_id,
            claim.epoch as u64,
        );
        // Do not remove a path reused by a newer lease before validating
        // the persisted claim. The owned worker cleanup removes its own file.
        // Fence the full Grant lineage before waiting for OS exit, so other
        // already-running descendants cannot use the invalid parent's grant
        // while its process tree is being stopped.
        let fenced = self.service.commit(|s| {
            s.verify_stopped_claim(claim)?;
            let state: String = s
                .conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id=?1",
                    [&claim.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("read rejected provider dispatch", e))?;
            if !matches!(state.as_str(), "fenced" | "settled") {
                s.release_unsubmitted_resume(claim, now_ms())?;
                s.abandon_dispatch(&claim.dispatch_id, now_ms())?;
            }
            s.append_event(
                Some(claim.run_id.as_str()),
                &claim.dispatch_id,
                claim.epoch,
                "dispatch.provider_binding_rejected",
                &serde_json::json!({"dispatchId":claim.dispatch_id}),
                now_ms(),
            )
            .map_err(|e| store_msg_err(&e))?;
            Ok(())
        });
        if let Err(failure) = &fenced {
            // A delayed rejection of a superseded claim is not a store
            // failure. Leave newer dispatch authority and the service intact.
            if failure.message_key == "orch.error.dispatchNotLive" {
                return failure.clone();
            }
            self.service.shutdown();
        } else if let Some(lease) = rotation {
            let _ = lease.retire();
        }
        // Even if persisting the fence failed, stop and drop the actual
        // owned actor. The existing disconnect path performs exit-proof-
        // gated cleanup, and never erases an unverified provider HOME.
        let stopped = self.fence_failed_resume(claim, None).await;
        if let Err(failure) = fenced {
            return failure;
        }
        let proof = match stopped {
            Ok(proof) => proof,
            Err(failure) => return failure,
        };
        let recorded = self.service.commit(|s| {
            s.append_event(Some(claim.run_id.as_str()),&claim.dispatch_id,claim.epoch,
                "dispatch.provider_binding_stopped",
                &serde_json::json!({"dispatchId":claim.dispatch_id,"confirmedExited":proof.confirmed_exited}),
                now_ms()).map_err(|e|store_msg_err(&e))?;
            Ok(())
        });
        if let Err(failure) = recorded {
            self.service.shutdown();
            return failure;
        }
        error
    }

    /// Reject a changed identity before issuing a new lease. No resident
    /// means hibernated resume, which has its own guarded process admission.
    pub(super) async fn guard_resident_before_lease(
        &self,
        claim: &ClaimedDispatch,
    ) -> Result<bool, OrchestrationError> {
        let checked = {
            let workers = self.workers.lock().await;
            workers
                .get(&claim.dispatch_id)
                .map(|w| {
                    if self.managed {
                        let ctx = self.live_resident_context(claim)?;
                        self.verify_resident(w, claim, &ctx, None)?;
                    }
                    Ok(())
                })
                .transpose()
        };
        match checked {
            Ok(found) => Ok(found.is_some()),
            Err(error) => Err(self.reject_resident(claim, None, error).await),
        }
    }

    /// Recheck immediately before actor reuse and subscribe to the native
    /// events while still holding the matching worker map entry. A vanished
    /// previously resident actor must not become an implicit new launch.
    pub(super) async fn prepare_resident_followup(
        &self,
        claim: &ClaimedDispatch,
        lease_file: &PublishedLease,
        token: &str,
        expected_resident: bool,
    ) -> Result<Option<ResidentActor>, OrchestrationError> {
        let checked = {
            let mut workers = self.workers.lock().await;
            (|| {
                let context = if self.managed {
                    Some(self.live_resident_context(claim)?)
                } else {
                    None
                };
                if let Some(w) = workers.get_mut(&claim.dispatch_id) {
                    if let Some(ctx) = &context {
                        self.verify_resident(w, claim, ctx, Some((lease_file, token)))?;
                    }
                    w.claim = claim.clone();
                    w.pending_resume = None;
                    w.lease_file = Some(lease_file.clone());
                    let rx = if !w.pump_spawned {
                        Some(w.actor.subscribe())
                    } else {
                        None
                    };
                    Ok(Some((w.actor.clone(), rx)))
                } else if expected_resident {
                    Err(missing())
                } else {
                    Ok(None)
                }
            })()
        };
        match checked {
            Ok(found) => Ok(found),
            Err(error) => Err(self.reject_resident(claim, Some(lease_file), error).await),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::super::super::{
        contract::{AnswerQuestionParams, AskQuestionParams, CreateRunParams, CreateTaskParams},
        provider_private::{ensure_private_directory, write_private_file},
        service::{OrchestrationClient, OrchestrationService},
        supervisor::SupervisorConfig,
    };
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, sync::Arc, time::Duration};

    #[tokio::test]
    async fn r44_stale_rejection_does_not_shutdown_or_remove_replacement_lease() {
        let dir = tempfile::tempdir().unwrap();
        let service = Arc::new(OrchestrationService::open_in_memory("stale-reject").unwrap());
        let (old, next) = service
            .commit(|s| {
                let (run, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: "repo".into(),
                        base_ref: "main".into(),
                        objective: "handoff".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    100,
                )?;
                s.create_task(
                    &CreateTaskParams {
                        run_id: run,
                        title: "work".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: serde_json::json!({}),
                        requested_scope: vec!["worktree:read".into()],
                        branch: None,
                    },
                    101,
                )?;
                let old = s.claim_next(102)?.unwrap();
                s.mark_dispatch_active(&old.dispatch_id, 103)?;
                let (question, _) = s.ask_question(
                    &AskQuestionParams {
                        dispatch_id: old.dispatch_id.clone(),
                        question_id: None,
                        body: "Continue?".into(),
                        allowed_responders: vec!["human".into()],
                        deadline_ms: None,
                    },
                    104,
                )?;
                s.on_provider_idle(&old.dispatch_id, 105)?;
                s.answer_question(
                    "human",
                    &AnswerQuestionParams {
                        question_id: question,
                        dispatch_id: old.dispatch_id.clone(),
                        revision: "1".into(),
                        body: "yes".into(),
                    },
                    106,
                )?;
                let next = s.claim_next(107)?.unwrap();
                assert!(next.resumed);
                Ok((old, next))
            })
            .unwrap();
        let supervisor = OrchestrationSupervisor::fixture(
            service.clone(),
            SupervisorConfig {
                claude_binary: "unused".into(),
                cli_binary: None,
                worktree_base_dir: dir.path().to_path_buf(),
                default_repo_root: None,
                proxy_url: None,
            },
        );
        let lease_path =
            PublishedLease::publish(dir.path(), &next.dispatch_id, "replacement").unwrap();
        let error = supervisor
            .reject_resident(&old, Some(&lease_path), missing())
            .await;
        assert_eq!(error.message_key, "orch.error.dispatchNotLive");
        assert!(!service.is_frozen());
        assert_eq!(fs::read(&lease_path).unwrap(), b"replacement\n");
        assert!(lease_path.retire());
        service
            .with_store(|s| {
                assert_eq!(
                    s.stopped_actor_state(&next.dispatch_id, Some(next.epoch))
                        .unwrap(),
                    "active"
                );
                Ok(())
            })
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "hosted Linux only: managed bubblewrap process, disposable UDS and synthetic credentials"]
    async fn managed_resident_seed_rotation_fences_before_third_prompt() {
        let directory = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap();
        let root = directory.path().canonicalize().unwrap();
        let profile = root.join("profile");
        fs::create_dir(&profile).unwrap();
        let login = profile.join("provider-login");
        ensure_private_directory(&login).unwrap();
        let seed = login.join("claude-code");
        ensure_private_directory(&seed).unwrap();
        let credential = seed.join("credential.json");
        write_private_file(&credential, b"synthetic-provider-first").unwrap();

        // Real managed adapter, but protocol-only fixture. It never talks to
        // any external provider, reads a personal HOME or needs credentials.
        let binary = root.join("resident-fixture.py");
        fs::write(&binary, r#"#!/usr/bin/env python3
import json, os, sys
initialized = False
project = os.path.join(os.environ["HOME"], ".claude", "projects")
os.makedirs(project, exist_ok=True)
for raw in sys.stdin:
    frame = json.loads(raw)
    if frame.get("type") == "control_request":
        if frame.get("request", {}).get("subtype") == "interrupt":
            print(json.dumps({"type":"control_response","response":{"subtype":"success","request_id":frame["request_id"]}}), flush=True)
            break
        continue
    if frame.get("type") != "user":
        continue
    if not initialized:
        print(json.dumps({"type":"system","subtype":"init","session_id":"fixture-session","claude_code_version":"fixture"}), flush=True)
        initialized = True
    with open(os.path.join(project, "turns.txt"), "a") as f:
        f.write("turn\n")
    print(json.dumps(frame), flush=True)
    print(json.dumps({"type":"result","subtype":"success","is_error":False}), flush=True)
"#).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();

        let service =
            Arc::new(OrchestrationService::open_persistent(&profile, "resident-identity").unwrap());
        let client = OrchestrationClient::new(service.clone());
        assert!(client.start_listener().unwrap());
        let sup = OrchestrationSupervisor::new(
            service.clone(),
            SupervisorConfig {
                claude_binary: binary.to_string_lossy().into_owned(),
                cli_binary: None,
                worktree_base_dir: root.join("workers"),
                default_repo_root: None,
                proxy_url: None,
            },
        );
        service
            .commit(|s| {
                let (run, _) = s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: "disposable-resident-fixture".into(),
                        base_ref: "main".into(),
                        objective: "verify the resident identity boundary".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )?;
                s.create_task(
                    &CreateTaskParams {
                        run_id: run,
                        title: "resident turn".into(),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: serde_json::json!({}),
                        requested_scope: vec![],
                        branch: None,
                    },
                    now_ms(),
                )?;
                Ok(())
            })
            .unwrap();

        let claimed = tokio::time::timeout(Duration::from_secs(20), sup.tick_claim_and_launch())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let dispatch = claimed.dispatch_id.clone();
        let sup = Arc::new(sup);
        super::super::super::lease_renewal::hosted::verify_managed_renewal(
            &sup, &dispatch, &profile,
        )
        .await;
        let home = profile.join("provider-homes").join(&dispatch);
        let marker = home.join(".claude/projects/turns.txt");

        for round in [1, 2] {
            let q = service
                .commit(|s| {
                    s.ask_question(
                        &AskQuestionParams {
                            dispatch_id: dispatch.clone(),
                            question_id: None,
                            body: "Continue?".into(),
                            allowed_responders: vec!["human".into()],
                            deadline_ms: None,
                        },
                        now_ms(),
                    )
                    .map(|(q, _)| q)
                })
                .unwrap();
            let idle = tokio::time::timeout(
                Duration::from_secs(20),
                sup.finish_or_idle_dispatch(&dispatch),
            )
            .await
            .expect("resident turn reaches idle")
            .unwrap();
            assert!(
                idle.is_none(),
                "clean resident idle does not terminate the actor"
            );
            assert_eq!(fs::read_to_string(&marker).unwrap().lines().count(), round);
            service
                .commit(|s| {
                    s.answer_question(
                        "human",
                        &AnswerQuestionParams {
                            question_id: q.clone(),
                            dispatch_id: dispatch.clone(),
                            revision: "1".into(),
                            body: "yes".into(),
                        },
                        now_ms(),
                    )
                    .map(|_| ())
                })
                .unwrap();
            if round == 1 {
                let resumed =
                    tokio::time::timeout(Duration::from_secs(20), sup.tick_claim_and_launch())
                        .await
                        .unwrap()
                        .unwrap()
                        .unwrap();
                assert_eq!(resumed.dispatch_id, dispatch);
                assert!(resumed.resumed);
                assert_eq!(resumed.epoch, 2);
            }
        }

        let lease_file = sup
            .workers
            .lock()
            .await
            .get(&dispatch)
            .unwrap()
            .lease_file
            .clone()
            .unwrap();
        let token = zeroize::Zeroizing::new(fs::read_to_string(&lease_file).unwrap());
        write_private_file(&credential, b"synthetic-provider-rotated").unwrap();
        assert!(
            tokio::time::timeout(Duration::from_secs(20), sup.tick_claim_and_launch())
                .await
                .unwrap()
                .is_err()
        );
        assert!(sup.active_dispatch_ids().await.is_empty());
        assert!(!lease_file.exists());
        assert!(
            service
                .leases
                .verify(
                    token.trim(),
                    service.generation(),
                    service.instance_id(),
                    "cli",
                    None,
                    now_ms()
                )
                .is_err()
        );
        let (state,wake,revoked,exited): (String,String,bool,bool) = service.with_store(|s| {
            s.conn.query_row(
                "SELECT d.state,
                    (SELECT status FROM question_wakes WHERE dispatch_id=d.id ORDER BY rowid DESC LIMIT 1),
                    (SELECT revoked_at IS NOT NULL FROM grants WHERE id=d.grant_set_id),
                    EXISTS(SELECT 1 FROM events WHERE entity_id=d.id AND event_type='dispatch.provider_binding_stopped'
                      AND json_extract(projection_json,'$.confirmedExited')=1)
                 FROM dispatches d WHERE d.id=?1",
                [&dispatch],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
            ).map_err(|e|e.to_string())
        }).unwrap();
        assert_eq!(state, "fenced");
        assert_eq!(wake, "delivery_unknown");
        assert!(revoked);
        assert!(
            exited,
            "advertise cleanup only after a real process-tree exit proof"
        );
        assert!(
            !service.is_frozen(),
            "a rejected resident does not shut down the scheduler"
        );
        assert!(
            service
                .with_store(|s| Ok(s.has_fenced_exit_proof(&dispatch).unwrap()
                    && s.conn
                        .query_row(
                            "SELECT slot_held=0 FROM dispatches WHERE id=?1",
                            [&dispatch],
                            |r| r.get::<_, bool>(0)
                        )
                        .unwrap()))
                .unwrap()
        );
        assert!(!home.exists());
        let archived = profile
            .join("provider-history")
            .join(&dispatch)
            .join("projects/turns.txt");
        assert_eq!(fs::read_to_string(archived).unwrap(), "turn\nturn\n");
        assert_eq!(fs::read(credential).unwrap(), b"synthetic-provider-rotated");
        client.stop_listener();
    }
}
