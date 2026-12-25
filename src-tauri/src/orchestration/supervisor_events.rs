//! Actor event handling, failure classification, canonical realtime usage & reservation-turn
//! correlation, and turn-completion lifecycle extracted from `supervisor.rs` (CR-05, CR-17, R4-08, R4-09).

use super::actor_io::ProcessExitProof;
use super::adapters::{AdapterEvent, AdapterEventEnvelope};
use super::contract::{ErrorCode, OrchestrationError};
use super::store::now_ms;
use super::supervisor::OrchestrationSupervisor;
use super::supervisor_actors::{WorkerActor, resolve_provider_model};
use super::usage_ledger::{CanonicalUsageInput, canonical_provider_instance};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

fn classify_stop_reason(stop_reason: &str) -> &'static str {
    let lower = stop_reason.trim().to_ascii_lowercase();
    if lower == "authentication_failed"
        || lower == "auth_required"
        || lower.contains("auth_failed")
        || lower.contains("authentication")
    {
        "auth_required"
    } else if lower == "interrupted" || lower == "cancelled" || lower == "canceled" {
        "cancelled"
    } else if lower == "failed" || lower.starts_with("error") {
        "failed"
    } else {
        "normal"
    }
}

fn default_model_for_provider(provider_instance: &str) -> &'static str {
    match provider_instance {
        "codex" => "gpt-5-codex",
        "acp" => "gemini-2.5-pro",
        _ => "claude-sonnet-4-5",
    }
}

impl OrchestrationSupervisor {
    /// Process one actor event: persist session ref, bridge approvals, write canonical realtime
    /// usage + `reservation_turn_links`, classify `ForegroundEnded` outcomes accurately, and
    /// handle resident-actor subsequent exits cleanly (CR-05, R4-08, R4-09).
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
                let provider = canonical_provider_instance(agent_id);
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
                               provider = excluded.provider,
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
            AdapterEvent::PromptAccepted { turn_id } => {
                // R4-09: Link the active budget reservation key (`turn-1` / `resume-N`) to native `turn_id`.
                let _ = self.service().commit(|s| {
                    let epoch: i64 = s
                        .conn
                        .query_row(
                            "SELECT epoch FROM dispatches WHERE id = ?1",
                            [dispatch_id],
                            |r| r.get(0),
                        )
                        .unwrap_or(1);
                    let res_turn = if epoch <= 1 {
                        "turn-1".to_string()
                    } else {
                        format!("resume-{epoch}")
                    };
                    s.record_reservation_turn_link(
                        dispatch_id,
                        &res_turn,
                        Some(&turn_id),
                        None,
                        now_ms(),
                    )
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
                let now = now_ms();
                let (spec_raw, epoch): (String, i64) = self
                    .service()
                    .with_store(|s| {
                        s.conn
                            .query_row(
                                "SELECT t.spec_json, d.epoch
                                 FROM dispatches d JOIN tasks t ON t.id = d.task_id
                                 WHERE d.id = ?1",
                                [dispatch_id],
                                |r| Ok((r.get(0)?, r.get(1)?)),
                            )
                            .optional()
                            .map_err(|e| e.to_string())
                    })
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| ("{}".into(), 1));
                let spec: Value = serde_json::from_str(&spec_raw).unwrap_or_else(|_| Value::Null);
                let explicit_model = spec
                    .get("resolvedModel")
                    .or_else(|| spec.get("modelId"))
                    .and_then(Value::as_str);
                let resolved = resolve_provider_model(agent_id, explicit_model).ok();
                let provider_instance = resolved
                    .as_ref()
                    .map(|r| r.provider_instance.to_string())
                    .unwrap_or_else(|| canonical_provider_instance(agent_id));
                let model = resolved
                    .and_then(|r| r.model)
                    .or_else(|| explicit_model.map(ToOwned::to_owned))
                    .unwrap_or_else(|| default_model_for_provider(&provider_instance).to_string());
                let account_scope = spec
                    .get("accountScope")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("default")
                    .to_string();
                let req_part = env
                    .turn_ref
                    .clone()
                    .unwrap_or_else(|| format!("seq-{}", env.source_seq));
                let reservation_turn = if epoch <= 1 {
                    "turn-1".to_string()
                } else {
                    format!("resume-{epoch}")
                };
                let rec = CanonicalUsageInput {
                    record_key: format!(
                        "{provider_instance}:{account_scope}:{}:{req_part}",
                        env.session_ref
                    ),
                    source_kind: "realtime_provisional".into(),
                    provider_instance,
                    account_scope,
                    model,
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
                    observed_at_ms: now,
                    correction_reason: None,
                };
                if let Err(err) = self.service().commit(|s| {
                    s.record_reservation_turn_link(
                        dispatch_id,
                        &reservation_turn,
                        env.turn_ref.as_deref(),
                        env.turn_ref.as_deref(),
                        now,
                    )?;
                    s.upsert_canonical_usage(&rec, now)
                }) {
                    tracing::warn!(dispatch_id = %dispatch_id, key = %err.message_key, "Failed to persist realtime usage");
                }
                Ok((false, None))
            }
            AdapterEvent::ForegroundEnded { stop_reason } => {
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
                    match classify_stop_reason(&stop_reason) {
                        "auth_required" => {
                            let proof = self
                                .handle_actor_terminal_outcome(
                                    dispatch_id,
                                    "auth_required",
                                    &stop_reason,
                                )
                                .await?;
                            return Ok((true, Some(proof)));
                        }
                        "failed" => {
                            let proof = self
                                .handle_actor_terminal_outcome(dispatch_id, "failed", &stop_reason)
                                .await?;
                            return Ok((true, Some(proof)));
                        }
                        "cancelled" => {
                            let proof = self
                                .handle_actor_terminal_outcome(
                                    dispatch_id,
                                    "cancelled",
                                    &stop_reason,
                                )
                                .await?;
                            return Ok((true, Some(proof)));
                        }
                        _ => {
                            let has_open_question: bool = self
                                .service()
                                .with_store(|s| {
                                    s.conn
                                        .query_row(
                                            "SELECT EXISTS(SELECT 1 FROM questions WHERE dispatch_id = ?1 AND status = 'open')",
                                            [dispatch_id],
                                            |r| r.get(0),
                                        )
                                        .map_err(|e| e.to_string())
                                })
                                .unwrap_or(false);
                            if !has_open_question {
                                // Actor finished normally without `worker.done` and stays resident:
                                // snapshot recoverable checkpoint immediately while keeping actor alive!
                                self.preserve_resident_checkpoint(dispatch_id).await;
                            }
                            let _ = self.service().commit(|s| {
                                let _ = s.conn.execute(
                                    "UPDATE sessions SET foreground_state = 'idle', updated_at = ?2 WHERE dispatch_id = ?1",
                                    params![dispatch_id, now_ms()],
                                );
                                s.on_provider_idle(dispatch_id, now_ms()).map(|_| ())
                            });
                        }
                    }
                }
                Ok((true, None))
            }
            AdapterEvent::Disconnected { reason } => {
                let state = self.dispatch_state(dispatch_id);
                let proof = if state == "stopping" {
                    Some(self.stop_and_settle(dispatch_id).await?)
                } else if matches!(state.as_str(), "active" | "starting") {
                    self.preserve_resident_checkpoint(dispatch_id).await;
                    Some(
                        self.handle_abnormal_disconnect(dispatch_id, &reason)
                            .await?,
                    )
                } else {
                    None
                };
                Ok((true, proof))
            }
            AdapterEvent::ProcessExited { code } => {
                let state = self.dispatch_state(dispatch_id);
                let proof = if state == "stopping" {
                    Some(self.stop_and_settle(dispatch_id).await?)
                } else if matches!(state.as_str(), "active" | "starting") {
                    let (slot_held, has_open_q): (i64, bool) = self
                        .service()
                        .with_store(|s| {
                            let sh: i64 = s
                                .conn
                                .query_row(
                                    "SELECT slot_held FROM dispatches WHERE id = ?1",
                                    [dispatch_id],
                                    |r| r.get(0),
                                )
                                .unwrap_or(1);
                            let oq: bool = s
                                .conn
                                .query_row(
                                    "SELECT EXISTS(SELECT 1 FROM questions WHERE dispatch_id = ?1 AND status = 'open')",
                                    [dispatch_id],
                                    |r| r.get(0),
                                )
                                .unwrap_or(false);
                            Ok((sh, oq))
                        })
                        .unwrap_or((1, false));
                    if slot_held == 0 && has_open_q {
                        // Hibernated cleanly while awaiting human/coordinator answer; future wake resumes via session_ref.
                        self.detach_hibernated_worker(dispatch_id, code).await;
                        None
                    } else if slot_held == 0 {
                        // Resident actor had ended turn without `worker.done` and now exited!
                        Some(
                            self.handle_actor_terminal_outcome(
                                dispatch_id,
                                "exited_without_done",
                                &format!("exited_without_worker_done:{code:?}"),
                            )
                            .await?,
                        )
                    } else {
                        self.preserve_resident_checkpoint(dispatch_id).await;
                        Some(
                            self.handle_abnormal_disconnect(
                                dispatch_id,
                                &format!("unexpected_exit:{code:?}"),
                            )
                            .await?,
                        )
                    }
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
