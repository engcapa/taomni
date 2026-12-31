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
    } else if matches!(
        lower.as_str(),
        "completed" | "end_turn" | "success" | "stop_sequence"
    ) {
        "normal"
    } else {
        "failed"
    }
}

fn stale_actor_event() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.staleActorEvent")
}

pub(super) fn ensure_current_event(
    store: &super::store::OrchestrationStore,
    dispatch: &str,
    epoch: i64,
) -> Result<(), OrchestrationError> {
    let valid:bool = store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM dispatches WHERE id=?1 AND epoch=?2 AND state IN ('starting','active','stopping') AND fenced_at IS NULL
           AND NOT EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=?1 AND s.context_generation=?2
              AND s.provider='acp' AND s.foreground_state='reconnecting'))",
        params![dispatch,epoch], |r|r.get(0)).map_err(|e|super::scheduler::store_err("check actor event epoch",e))?;
    if !valid {
        return Err(stale_actor_event());
    }
    Ok(())
}

impl OrchestrationSupervisor {
    fn persist_session_ref_and_backfill(
        &self,
        dispatch_id: &str,
        agent_id: &str,
        version: &str,
        session_ref: &str,
        epoch: i64,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if session_ref.trim().is_empty() {
            return Ok(());
        }
        let provider = canonical_provider_instance(agent_id);
        self.service().commit(|s| {
            ensure_current_event(s, dispatch_id, epoch)?;
            let provider=if let Some(owner) = super::provider_label::owner_provider(agent_id) && s.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id
                JOIN json_each(t.requested_scope_json) a
                WHERE d.id=?1 AND d.epoch=?2 AND t.agent_id=?3 AND a.value='model.request')",
                params![dispatch_id,epoch,agent_id],|r|r.get::<_,bool>(0)
            ).map_err(|_| stale_actor_event())? {
                if !s.reviewed_owner_model(owner,None,Some(dispatch_id))? {
                    return Err(stale_actor_event());
                }
                String::from(owner)
            }else{provider};
            // A queued session event may have waited behind a credential
            // rotation. Resolve its billing identity only after the writer
            // has established that this epoch is still live.
            #[cfg(target_os = "linux")]
            let billing = self
                .service()
                .data_dir()
                .map(|profile| {
                    super::provider_home::current_billing_identity(
                        profile,
                        dispatch_id,
                        &provider,
                        self.service().generation(),
                        s.authorization_now(now),
                    )
                })
                .transpose()?
                .flatten();
            #[cfg(not(target_os = "linux"))]
            let billing = None;
            s.bind_billing_identity(dispatch_id,&provider,session_ref,billing.as_ref(),now)?;
            let changed = s.conn
                .execute(
                    "INSERT INTO sessions
                     (id, dispatch_id, provider, version, profile_ref, native_session_ref,
                      workspace_identity, context_generation, submission, resume_strategy,
                      foreground_state, liveness, updated_at)
                     SELECT ?1, ?2, ?3, ?4,
                         COALESCE((SELECT NULLIF(TRIM(json_extract(t.spec_json,'$.accountScope')),'')
                         FROM tasks t JOIN dispatches d ON d.task_id=t.id WHERE d.id=?2),'default'), ?5, 'worktree', ?7, 'accepted', 'resume_or_resident', 'running', 'live', ?6
                     WHERE EXISTS(SELECT 1 FROM dispatches WHERE id=?2 AND epoch=?7 AND state IN ('starting','active','stopping'))
                     ON CONFLICT(id) DO UPDATE SET
                       context_generation = excluded.context_generation,
                       updated_at = excluded.updated_at
                     WHERE sessions.native_session_ref = excluded.native_session_ref
                       AND sessions.provider = excluded.provider
                       AND sessions.profile_ref = excluded.profile_ref",
                    params![
                        format!("sess-{dispatch_id}"),
                        dispatch_id,
                        provider,
                        version,
                        session_ref,
                        now,
                        epoch,
                    ],
                )
                .map_err(|e| super::scheduler::store_err("upsert session ref", e))?;
            if changed != 1 {
                return Err(stale_actor_event());
            }
            s.backfill_usage_dispatch_attribution(session_ref, dispatch_id, now)
                .map(|_| ())
        })
    }

    /// Process one actor event: persist session ref, bridge approvals, write canonical realtime
    /// usage + `reservation_request_links`, classify `ForegroundEnded` outcomes accurately, and
    /// handle resident-actor subsequent exits cleanly (CR-05, R4-08, R4-09, R5-07).
    pub(crate) async fn handle_actor_event(
        &self,
        dispatch_id: &str,
        agent_id: &str,
        actor: &WorkerActor,
        env: AdapterEventEnvelope,
        owner_label: &str,
    ) -> Result<(bool, Option<ProcessExitProof>), OrchestrationError> {
        // Only the pump belonging to the currently retained physical actor
        // may mutate the dispatch, even if an old task wakes after replacement.
        let event_epoch = {
            let mut workers = self.workers.lock().await;
            let Some(worker) = workers.get_mut(dispatch_id) else {
                return Ok((true, None));
            };
            if !worker.actor.same_actor(actor)
                || worker.agent_id != agent_id
                || !worker.event_cursor.accepts(&env)
            {
                return Ok((false, None));
            }
            worker.claim.epoch
        };
        let still_current = self.service().with_store(|store| {
            store.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM dispatches WHERE id=?1 AND epoch=?2 AND state IN ('starting','active','stopping') AND fenced_at IS NULL)",
                params![dispatch_id, event_epoch], |row| row.get::<_, bool>(0),
            ).map_err(|e| e.to_string())
        }).unwrap_or(false);
        if !still_current {
            // A genuine physical exit during the exact resident handoff still
            // belongs to the old actor. Re-resolve ownership under the map lock.
            if matches!(
                &env.event,
                AdapterEvent::ProcessExited { .. } | AdapterEvent::Disconnected { .. }
            ) {
                let proof = self
                    .handle_abnormal_disconnect(
                        dispatch_id,
                        "exit_during_resident_handoff",
                        Some(actor),
                    )
                    .await?;
                return Ok((true, Some(proof)));
            }
            return Ok((false, None));
        }
        let version = match actor {
            WorkerActor::Acp(peer) => peer.peer_pin.as_ref().map(|pin| pin.version.as_str()),
            _ => None,
        }
        .unwrap_or("live");
        #[cfg(target_os = "linux")]
        let claude_cleared = matches!(&env.event, AdapterEvent::ClaudeRequestCleared { .. });
        match env.event {
            AdapterEvent::Initialized { version, .. } => {
                self.persist_session_ref_and_backfill(
                    dispatch_id,
                    agent_id,
                    &version,
                    &env.session_ref,
                    event_epoch,
                    now_ms(),
                )?;
                Ok((false, None))
            }
            AdapterEvent::PromptAccepted { turn_id } => {
                let now = now_ms();
                self.persist_session_ref_and_backfill(
                    dispatch_id,
                    agent_id,
                    version,
                    &env.session_ref,
                    event_epoch,
                    now,
                )?;
                // R5-07: Link the active budget reservation key (`turn-1` / `resume-N`) to both
                // local and native turn IDs without conflating them with provider request IDs.
                self.service().commit(|s| {
                    ensure_current_event(s,dispatch_id,event_epoch)?;
                    let epoch = event_epoch;
                    let updated = s
                        .conn
                        .execute(
                            "UPDATE sessions SET foreground_state='running', liveness='live'
                         WHERE dispatch_id=?1 AND context_generation=?2 AND native_session_ref=?3",
                            params![dispatch_id, epoch, env.session_ref],
                        )
                        .map_err(|e| super::scheduler::store_err("accept current prompt", e))?;
                    if updated != 1 {
                        return Err(stale_actor_event());
                    }
                    let res_turn = if epoch <= 1 {
                        "turn-1".to_string()
                    } else {
                        format!("resume-{epoch}")
                    };
                    s.conn.execute(
                        "UPDATE question_wakes SET status='delivered' WHERE dispatch_id=?1 AND status='delivering'",
                        [dispatch_id],
                    ).map_err(|e| super::scheduler::store_err("confirm provider wake", e))?;
                    s.record_reservation_turn_link(
                        dispatch_id,
                        &res_turn,
                        Some(&turn_id),
                        None,
                        now,
                    )?;
                    s.record_reservation_request_link(
                        dispatch_id,
                        &res_turn,
                        env.turn_ref.as_deref().or(Some(&turn_id)),
                        Some(&turn_id),
                        None,
                        now,
                    )
                })?;
                Ok((false, None))
            }
            #[cfg(target_os = "linux")]
            AdapterEvent::ClaudeRequestCleared {
                request_id,
                item_id,
            }
            | AdapterEvent::CodexRequestCleared {
                request_id,
                item_id,
            } if self.managed
                && matches!(
                    (actor, claude_cleared),
                    (WorkerActor::Codex(_), false) | (WorkerActor::Claude(_), true)
                ) =>
            {
                let Some(turn) = env.turn_ref.as_deref() else {
                    return Err(stale_actor_event());
                };
                let mut workers = self.workers.lock().await;
                let Some(worker) = workers.get_mut(dispatch_id).filter(|w| {
                    w.actor.same_actor(actor)
                        && w.claim.epoch == event_epoch
                        && w.pending_resume.is_none()
                }) else {
                    return Ok((false, None));
                };
                let entry = worker
                    .approval_keys
                    .iter()
                    .find(|(_, key)| {
                        key.actor_generation == env.context_generation
                            && key.session_ref == env.session_ref
                            && key.turn_ref.as_deref() == Some(turn)
                            && key.provider_request_id == request_id
                            && key.tool_call_id.as_deref() == Some(item_id.as_str())
                    })
                    .map(|(id, _)| id.clone());
                if let Some(id) = entry {
                    let cleared = self.service().commit(|s| {
                        ensure_current_event(s, dispatch_id, event_epoch)?;
                        super::supervisor::resident::withdraw(
                            s,
                            &worker.claim,
                            &id,
                            now_ms(),
                            claude_cleared,
                        )
                    })?;
                    if cleared {
                        worker.approval_keys.remove(&id);
                    }
                }
                Ok((false, None))
            }
            AdapterEvent::RequiresAction { .. } => {
                self.sync_pending_permissions(dispatch_id, owner_label)
                    .await?;
                Ok((false, None))
            }
            AdapterEvent::UsageObserved {
                input,
                cache_read,
                cache_write,
                output,
                reasoning,
                model: observed_model,
                provider_request_id,
                provider_message_id,
                native_turn_id,
            } => {
                let now = now_ms();
                self.persist_session_ref_and_backfill(
                    dispatch_id,
                    agent_id,
                    version,
                    &env.session_ref,
                    event_epoch,
                    now,
                )?;
                let (spec_raw, epoch, account_scope): (String, i64, String) = self
                    .service()
                    .with_store(|s| {
                        s.conn
                            .query_row(
                                "SELECT t.spec_json, d.epoch, s.profile_ref
                                 FROM dispatches d JOIN tasks t ON t.id=d.task_id
                                 JOIN sessions s ON s.id=?2 AND s.dispatch_id=d.id
                                 WHERE d.id=?1 AND s.native_session_ref=?3 AND s.context_generation=d.epoch",
                                params![dispatch_id,format!("sess-{dispatch_id}"),env.session_ref],
                                |r| Ok((r.get(0)?, r.get(1)?,r.get(2)?)),
                            )
                            .optional()
                            .map_err(|e| e.to_string())
                    })
                    .map_err(|_|stale_actor_event())?
                    .ok_or_else(stale_actor_event)?;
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
                let model = observed_model
                    .filter(|m| !m.trim().is_empty())
                    .or_else(|| resolved.and_then(|r| r.model))
                    .or_else(|| explicit_model.map(ToOwned::to_owned))
                    .unwrap_or_else(|| "unknown".to_string());
                // profile_ref is only a frozen, unverified correlation label
                // for manual imports. It never grants a paid-account exemption.
                let effective_turn_id = native_turn_id.or_else(|| env.turn_ref.clone());
                let local_turn_id = env.turn_ref.clone();
                if epoch != event_epoch {
                    return Ok((false, None));
                }
                let reservation_turn = if epoch <= 1 {
                    "turn-1".to_string()
                } else {
                    format!("resume-{epoch}")
                };
                // R5-07: Keep provider_request_id strictly distinct from turn_id — NEVER copy turn_id
                // into request_id! Key per real request (or per sequence when request_id is absent).
                let record_key = match (&provider_message_id, &provider_request_id) {
                    (Some(mid), Some(rid)) => format!(
                        "rt:{provider_instance}:{account_scope}:{}:{mid}:{rid}",
                        env.session_ref
                    ),
                    (None, Some(rid)) => format!(
                        "rt:{provider_instance}:{account_scope}:{}:{rid}",
                        env.session_ref
                    ),
                    _ => format!(
                        "rt:{provider_instance}:{account_scope}:{}:turn:{}:epoch-{event_epoch}:seq-{}",
                        env.session_ref,
                        effective_turn_id.as_deref().unwrap_or("none"),
                        env.source_seq
                    ),
                };
                let rec = CanonicalUsageInput {
                    record_key,
                    source_kind: "realtime_provisional".into(),
                    provider_instance,
                    account_scope,
                    model,
                    session_id: env.session_ref.clone(),
                    turn_id: effective_turn_id.clone(),
                    request_id: provider_request_id.clone(),
                    dispatch_id: Some(dispatch_id.to_string()),
                    category: "primary".into(),
                    non_cached_input: input,
                    cache_read,
                    cache_write_5m: cache_write,
                    cache_write_1h: 0,
                    output,
                    reasoning,
                    usage_quality: "provisional".into(),
                    reported_cost_nano: None,
                    observed_at_ms: now,
                    correction_reason: None,
                };
                self.service().commit(|s| {
                    ensure_current_event(s, dispatch_id, event_epoch)?;
                    s.record_reservation_turn_link(
                        dispatch_id,
                        &reservation_turn,
                        effective_turn_id.as_deref(),
                        provider_request_id.as_deref(),
                        now,
                    )?;
                    s.record_reservation_request_link(
                        dispatch_id,
                        &reservation_turn,
                        local_turn_id.as_deref(),
                        effective_turn_id.as_deref(),
                        provider_request_id.as_deref(),
                        now,
                    )?;
                    s.upsert_canonical_usage(&rec, now)
                })?;
                Ok((false, None))
            }
            #[cfg(target_os = "linux")]
            AdapterEvent::ForegroundRunning if super::acp_peer::requested(agent_id) => {
                self.service().commit(|s| {
                    ensure_current_event(s, dispatch_id, event_epoch)?;
                    s.record_acp_foreground(dispatch_id, event_epoch, &env.session_ref, now_ms())
                })?;
                Ok((false, None))
            }
            AdapterEvent::AcpBackground { activity } => {
                self.service().commit(|s| {
                    ensure_current_event(s, dispatch_id, event_epoch)?;
                    s.record_acp_activity(
                        dispatch_id,
                        event_epoch,
                        &env.session_ref,
                        activity,
                        now_ms(),
                    )
                })?;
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
                    let proof = self
                        .handle_abnormal_disconnect(
                            dispatch_id,
                            "provider_ended_with_pending_approval",
                            Some(actor),
                        )
                        .await?;
                    return Ok((true, Some(proof)));
                }
                let state = self.dispatch_state(dispatch_id);
                if state == "stopping" {
                    let proof = self
                        .stop_owned_event(dispatch_id, actor, Some(event_epoch))
                        .await?;
                    return Ok((true, proof));
                }
                if state == "active" {
                    match classify_stop_reason(&stop_reason) {
                        "auth_required" => {
                            let proof = self
                                .handle_actor_terminal_outcome(
                                    dispatch_id,
                                    "auth_required",
                                    &stop_reason,
                                    actor,
                                    event_epoch,
                                )
                                .await?;
                            return Ok((true, proof));
                        }
                        "failed" => {
                            let proof = self
                                .handle_actor_terminal_outcome(
                                    dispatch_id,
                                    "failed",
                                    &stop_reason,
                                    actor,
                                    event_epoch,
                                )
                                .await?;
                            return Ok((true, proof));
                        }
                        "cancelled" => {
                            let proof = self
                                .handle_actor_terminal_outcome(
                                    dispatch_id,
                                    "cancelled",
                                    &stop_reason,
                                    actor,
                                    event_epoch,
                                )
                                .await?;
                            return Ok((true, proof));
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
                            self.service().commit(|s| {
                                ensure_current_event(s,dispatch_id,event_epoch)?;
                                s.conn.execute(
                                    "UPDATE sessions SET foreground_state = 'idle', updated_at = ?2 WHERE dispatch_id = ?1
                                     AND foreground_state!='waiting_background' AND context_generation=?3",
                                    params![dispatch_id, now_ms(),event_epoch],
                                ).map_err(|e|super::scheduler::store_err("settle provider foreground",e))?;
                                s.on_provider_idle(dispatch_id, now_ms()).map(|_| ())
                            })?;
                        }
                    }
                }
                Ok((true, None))
            }
            AdapterEvent::Disconnected { reason } => {
                let state = self.dispatch_state(dispatch_id);
                let proof = if state == "stopping" {
                    self.stop_owned_event(dispatch_id, actor, None).await?
                } else if matches!(state.as_str(), "active" | "starting") {
                    self.preserve_resident_checkpoint(dispatch_id).await;
                    Some(
                        self.handle_abnormal_disconnect(dispatch_id, &reason, Some(actor))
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
                    self.stop_owned_event(dispatch_id, actor, None).await?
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
                        self.detach_hibernated_worker(dispatch_id, code, actor, event_epoch)
                            .await;
                        None
                    } else if slot_held == 0 {
                        // Resident actor had ended turn without `worker.done` and now exited!
                        self.handle_actor_terminal_outcome(
                            dispatch_id,
                            "exited_without_done",
                            &format!("exited_without_worker_done:{code:?}"),
                            actor,
                            event_epoch,
                        )
                        .await?
                    } else {
                        self.preserve_resident_checkpoint(dispatch_id).await;
                        Some(
                            self.handle_abnormal_disconnect(
                                dispatch_id,
                                &format!("unexpected_exit:{code:?}"),
                                Some(actor),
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
        // Only the persistent supervisor loop owns pump_spawned across turns.
        let (actor, agent_id, mut rx) = {
            let mut workers = self.workers.lock().await;
            let w = workers.get_mut(dispatch_id).ok_or_else(|| {
                OrchestrationError::new(ErrorCode::NotFound, false, "orch.error.dispatchNotFound")
            })?;
            let rx = w.initial_rx.take().unwrap_or_else(|| w.actor.subscribe());
            (w.actor.clone(), w.agent_id.clone(), rx)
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
            return self.stop_owned_event(dispatch_id, &actor, None).await;
        }
        Ok(None)
    }
}

#[test]
fn incomplete_or_unknown_provider_end_cannot_count_as_success() {
    for reason in [
        "",
        "max_tokens",
        "refusal",
        "max_turn_requests",
        "error:missing_status",
    ] {
        assert_eq!(classify_stop_reason(reason), "failed");
    }
    for reason in ["end_turn", "success", "completed"] {
        assert_eq!(classify_stop_reason(reason), "normal");
    }
    assert_eq!(
        classify_stop_reason("authentication_failed"),
        "auth_required"
    );
}
