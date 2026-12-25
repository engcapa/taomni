//! Actor event handling and turn-completion lifecycle extracted from `supervisor.rs` (CR-05, CR-17).

use super::actor_io::ProcessExitProof;
use super::adapters::{AdapterEvent, AdapterEventEnvelope};
use super::contract::{ErrorCode, OrchestrationError};
use super::store::now_ms;
use super::supervisor::OrchestrationSupervisor;
use super::supervisor_actors::WorkerActor;
use super::usage_ledger::CanonicalUsageInput;
use rusqlite::params;

impl OrchestrationSupervisor {
    /// Process one actor event: persist session ref, bridge approvals, write canonical realtime
    /// usage, and transition idle/settle ONLY on genuine `ForegroundEnded` when no approvals remain.
    pub(crate) async fn handle_actor_event(
        &self,
        dispatch_id: &str,
        agent_id: &str,
        actor: &WorkerActor,
        env: AdapterEventEnvelope,
        owner_label: &str,
    ) -> Result<(bool, Option<ProcessExitProof>), OrchestrationError> {
        match env.event {
            AdapterEvent::Initialized { version, .. } => {
                let provider = agent_id.to_string();
                let session_ref = env.session_ref.clone();
                let _ = self.service().commit(|s| {
                    s.conn
                        .execute(
                            "INSERT INTO sessions
                             (id, dispatch_id, provider, version, profile_ref, native_session_ref,
                              workspace_identity, context_generation, submission, resume_strategy,
                              foreground_state, liveness, updated_at)
                             VALUES (?1, ?2, ?3, ?4, 'default', ?5, 'worktree', 1, 'accepted', 'resume_or_resident', 'running', 'live', ?6)
                             ON CONFLICT(id) DO UPDATE SET
                               native_session_ref = excluded.native_session_ref,
                               foreground_state = 'running',
                               liveness = 'live',
                               updated_at = excluded.updated_at",
                            params![
                                format!("sess-{dispatch_id}"),
                                dispatch_id,
                                provider,
                                version,
                                session_ref,
                                now_ms()
                            ],
                        )
                        .map_err(|e| super::scheduler::store_err("upsert session ref", e))?;
                    Ok(())
                });
                Ok((false, None))
            }
            AdapterEvent::RequiresAction { .. } => {
                let _ = self
                    .sync_pending_permissions(dispatch_id, owner_label)
                    .await;
                Ok((false, None))
            }
            AdapterEvent::UsageObserved {
                input,
                cache_read,
                cache_write,
                output,
            } => {
                let prov_key = if agent_id.to_lowercase().contains("codex") {
                    "codex"
                } else {
                    "claude"
                };
                let req_part = env
                    .turn_ref
                    .clone()
                    .unwrap_or_else(|| format!("seq-{}", env.source_seq));
                let rec = CanonicalUsageInput {
                    record_key: format!("{prov_key}:default:{}:{req_part}", env.session_ref),
                    source_kind: "realtime_provisional".into(),
                    provider_instance: agent_id.to_string(),
                    account_scope: "default".into(),
                    model: agent_id.to_string(),
                    session_id: env.session_ref.clone(),
                    turn_id: env.turn_ref.clone(),
                    request_id: env.turn_ref.clone(),
                    dispatch_id: Some(dispatch_id.to_string()),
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
                let _ = self
                    .service()
                    .commit(|s| s.upsert_canonical_usage(&rec, now_ms()).map(|_| ()));
                Ok((false, None))
            }
            AdapterEvent::ForegroundEnded { .. } => {
                // Never release the execution slot while any native approval is pending (CR-05)!
                let open_approvals: i64 = self
                    .service()
                    .with_store(|s| {
                        s.conn
                            .query_row(
                                "SELECT COUNT(*) FROM approvals WHERE dispatch_id = ?1 AND state = 'open'",
                                [dispatch_id],
                                |r| r.get(0),
                            )
                            .map_err(|e| e.to_string())
                    })
                    .unwrap_or(0);
                if !actor.pending_permissions().is_empty() || open_approvals > 0 {
                    return Ok((false, None));
                }
                let state = self.dispatch_state(dispatch_id);
                if state == "stopping" {
                    let proof = self.stop_and_settle(dispatch_id).await?;
                    return Ok((true, Some(proof)));
                }
                if state == "active" {
                    let _ = self
                        .service()
                        .commit(|s| s.on_provider_idle(dispatch_id, now_ms()).map(|_| ()));
                }
                Ok((true, None))
            }
            AdapterEvent::Disconnected { reason } => {
                let state = self.dispatch_state(dispatch_id);
                let proof = if state == "stopping" {
                    Some(self.stop_and_settle(dispatch_id).await?)
                } else if matches!(state.as_str(), "active" | "starting") {
                    Some(
                        self.handle_abnormal_disconnect(dispatch_id, &reason)
                            .await?,
                    )
                } else {
                    None
                };
                Ok((true, proof))
            }
            AdapterEvent::ProcessExited { code, .. } => {
                let state = self.dispatch_state(dispatch_id);
                let proof = if state == "stopping" {
                    Some(self.stop_and_settle(dispatch_id).await?)
                } else if matches!(state.as_str(), "active" | "starting") {
                    Some(
                        self.handle_abnormal_disconnect(
                            dispatch_id,
                            &format!("unexpected_exit:{code:?}"),
                        )
                        .await?,
                    )
                } else {
                    None
                };
                Ok((true, proof))
            }
            _ => Ok((false, None)),
        }
    }

    /// Wait for the active worker's current turn to reach genuine `ForegroundEnded` or exit
    /// without releasing the slot on arbitrary short timeouts (CR-05).
    pub async fn finish_or_idle_dispatch(
        &self,
        dispatch_id: &str,
    ) -> Result<Option<ProcessExitProof>, OrchestrationError> {
        let (actor, agent_id, mut rx) =
            if let Some(triple) = self.take_unpumped_worker(dispatch_id).await {
                triple
            } else {
                let (a, ag) = self
                    .worker_actor_and_agent(dispatch_id)
                    .await
                    .ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::NotFound,
                            false,
                            "orch.error.dispatchNotFound",
                        )
                    })?;
                let r = a.subscribe();
                (a, ag, r)
            };
        while let Ok(env) = rx.recv().await {
            let (done, proof) = self
                .handle_actor_event(dispatch_id, &agent_id, &actor, env, "main")
                .await?;
            if done {
                if proof.is_some() {
                    return Ok(proof);
                }
                break;
            }
        }
        let state = self.dispatch_state(dispatch_id);
        if state == "stopping" {
            let proof = self.stop_and_settle(dispatch_id).await?;
            return Ok(Some(proof));
        }
        Ok(None)
    }
}
