//! Persistent Cron/DST triggers, HMAC-SHA256 raw-byte webhook ingress, and PR babysit reactor
//! (§10.1, T10–T11 / AC-14 / TASK-21b).

use super::contract::{CreateRunParams, ErrorCode, OrchestrationError};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use subtle::ConstantTimeEq;

pub const MAX_WEBHOOK_PAYLOAD_BYTES: usize = 256 * 1024;
pub const WEBHOOK_FRESHNESS_WINDOW_SECS: i64 = 300;
pub const PR_PENDING_CHECKS_INTERVAL_MS: i64 = 30_000;
pub const PR_FULL_SWEEP_INTERVAL_MS: i64 = 120_000;
pub const PR_COMMENT_ONLY_PAUSE_LIMIT: i64 = 10;
pub const PR_READ_FAILURE_STOP_LIMIT: i64 = 8;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerRegistration {
    pub id: String,
    pub kind: String, // "cron" | "webhook"
    pub owner: String,
    pub project_id: String,
    pub timezone: String,
    pub schedule: String,
    pub template_objective: String,
    pub lead_agent: String,
    pub base_ref: String,
    #[serde(default)]
    pub required_credential_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TriggerFireOutcome {
    CreatedRun { run_id: String },
    SkippedDuplicate,
    SkippedOverlap,
    BlockedCredentials,
    BlockedBudget,
    Disabled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrPollSnapshot {
    pub head_oid: String,
    pub checks_pending: bool,
    pub checks_changed: bool,
    pub check_event_head_oid: String,
    pub conflict_changed: bool,
    pub merge_queue_changed: bool,
    pub review_cursor: Option<String>,
    pub new_comments: usize,
    pub merged_or_closed: Option<String>, // Some("merged") | Some("closed")
    pub rate_limit_retry_after_ms: Option<i64>,
    pub read_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrWatchTickResult {
    pub woke: bool,
    pub paused: bool,
    pub terminated: bool,
    pub pause_reason: Option<String>,
    pub comment_only_streak: i64,
    pub consecutive_read_failures: i64,
    pub next_poll_delay_ms: i64,
}

/// Verify GitHub-style `sha256=<hex>` HMAC directly on raw HTTP body bytes (never re-serialized JSON!).
pub fn verify_webhook_hmac_sha256(
    secret: &[u8],
    raw_body: &[u8],
    signature_header: &str,
) -> Result<(), OrchestrationError> {
    if raw_body.len() > MAX_WEBHOOK_PAYLOAD_BYTES {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.webhookPayloadTooLarge",
        ));
    }
    let hex_sig = signature_header
        .strip_prefix("sha256=")
        .unwrap_or(signature_header);
    let provided = hex::decode(hex_sig).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.invalidWebhookSig",
        )
    })?;
    let mut mac = HmacSha256::new_from_slice(secret).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidWebhookSecret",
        )
    })?;
    mac.update(raw_body);
    let expected = mac.finalize().into_bytes();
    if provided.len() != expected.len()
        || !bool::from(provided.as_slice().ct_eq(expected.as_slice()))
    {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.invalidWebhookSig",
        ));
    }
    Ok(())
}

/// Canonicalize a local wall-clock datetime in an IANA timezone to ONE deterministic UTC epoch second
/// so DST fall-back repeated wall times collapse onto the first instant and never double-fire!
pub fn canonicalize_dst_cron_slot_utc_sec(
    iana_tz: &str,
    year: i16,
    month: i8,
    day: i8,
    hour: i8,
    minute: i8,
) -> Result<i64, OrchestrationError> {
    let tz = jiff::tz::TimeZone::get(iana_tz).map_err(|_| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidTimezone")
    })?;
    let dt = jiff::civil::date(year, month, day).at(hour, minute, 0, 0);
    // `compatible` selects the first occurrence on fall-back overlap and shifts forward on spring-forward gap.
    let zoned = tz.to_zoned(dt).map_err(|_| {
        OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidCronDate")
    })?;
    Ok(zoned.timestamp().as_second())
}

/// No adapter currently proves an explicit template credential. Fail closed,
/// including missing historical configuration: only an explicit persisted null is unrestricted.
pub(super) fn explicit_credentials_proven(cfg: &Value) -> bool {
    cfg.is_object() && cfg.get("requiredCredentialKey").is_some_and(Value::is_null)
}

impl OrchestrationStore {
    pub fn register_automation_trigger(
        &mut self,
        reg: &TriggerRegistration,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if reg
            .required_credential_key
            .as_ref()
            .is_some_and(|key| key.trim().is_empty() || key.len() > 256)
        {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.invalidTrigger",
            ));
        }
        let cfg = json!({
            "billingProof": self.registration_billing_proof(&reg.lead_agent,now)?,
            "requiredCredentialKey": reg.required_credential_key,
            "templateObjective": reg.template_objective,
            "leadAgent": reg.lead_agent,
            "baseRef": reg.base_ref
        })
        .to_string();
        let inserted=self.conn
            .execute(
                "INSERT INTO automation_triggers
                 (id, kind, owner, project_id, timezone, schedule, config_json, enabled, last_slot_sec, next_at_ms, updated_at_ms)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,1,NULL,NULL,?8)
                 ON CONFLICT(id) DO UPDATE SET
                   timezone = excluded.timezone,
                   schedule = excluded.schedule,
                   config_json = CASE WHEN json_extract(excluded.config_json,'$.requiredCredentialKey') IS NULL
                       AND json_type(automation_triggers.config_json,'$.requiredCredentialKey') NOT IN ('null')
                       THEN json_set(excluded.config_json,'$.requiredCredentialKey',json_extract(automation_triggers.config_json,'$.requiredCredentialKey'))
                       ELSE excluded.config_json END,
                   last_slot_sec = CASE WHEN blocked_slot_sec IS NULL THEN last_slot_sec
                       ELSE MAX(COALESCE(last_slot_sec,blocked_slot_sec),blocked_slot_sec) END,
                   blocked_slot_sec = NULL, blocked_reason = NULL,
                   enabled = 1,
                   updated_at_ms = excluded.updated_at_ms
                 WHERE owner=excluded.owner AND project_id=excluded.project_id AND kind=excluded.kind
                   AND (json_type(excluded.config_json,'$.requiredCredentialKey')='text'
                        OR json_type(automation_triggers.config_json,'$.requiredCredentialKey') IS NOT NULL)",
                params![
                    reg.id,
                    reg.kind,
                    reg.owner,
                    reg.project_id,
                    reg.timezone,
                    reg.schedule,
                    cfg,
                    now
                ],
            )
            .map_err(|e| store_err("register automation trigger", e))?;
        if inserted != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.triggerOwnerMismatch",
            ));
        }
        self.conn.execute("UPDATE webhook_deliveries SET state='expired' WHERE trigger_id=?1 AND state IN ('blocked_credentials','blocked_budget')",[&reg.id])
            .map_err(|e|store_err("expire replaced webhook template",e))?;
        super::automation_budget::wake_trigger_tasks(self, &reg.id)?;
        Ok(())
    }

    pub fn set_trigger_enabled(
        &mut self,
        trigger_id: &str,
        enabled: bool,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "UPDATE automation_triggers SET enabled = ?2, updated_at_ms = ?3 WHERE id = ?1",
                params![trigger_id, if enabled { 1 } else { 0 }, now],
            )
            .map_err(|e| store_err("toggle trigger", e))?;
        if !enabled {
            self.expire_blocked_cron_slot(trigger_id, None, now)?;
            self.conn.execute("UPDATE webhook_deliveries SET state='expired' WHERE trigger_id=?1 AND state IN ('blocked_credentials','blocked_budget')",[trigger_id])
                .map_err(|e|store_err("expire disabled webhook",e))?;
        }
        super::automation_budget::wake_trigger_tasks(self, trigger_id)?;
        Ok(())
    }

    /// Persist the skip of a previously blocked slot when its due minute has
    /// passed (default missed policy is skip), or when its template is disabled.
    pub(super) fn expire_blocked_cron_slot(
        &mut self,
        trigger_id: &str,
        due: Option<i64>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let blocked: Option<i64> = self
            .conn
            .query_row(
                "SELECT blocked_slot_sec FROM automation_triggers WHERE id=?1",
                [trigger_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("inspect blocked cron slot", e))?
            .flatten();
        if let Some(slot) = blocked.filter(|slot| Some(*slot) != due) {
            self.conn.execute(
                "UPDATE automation_triggers SET last_slot_sec=MAX(COALESCE(last_slot_sec,?2),?2),
                 blocked_slot_sec=NULL,blocked_reason=NULL,updated_at_ms=?3 WHERE id=?1",
                params![trigger_id,slot,now],
            ).map_err(|e|store_err("expire blocked cron slot",e))?;
            self.append_event(
                None,
                trigger_id,
                1,
                "trigger.skipped_missed",
                &json!({"triggerId":trigger_id,"slotSec":slot}),
                now,
            )
            .map_err(|e| super::scheduler::store_msg_err(&e))?;
        }
        Ok(())
    }

    /// Fire a scheduled cron slot once per canonical UTC second with overlap, credential, and budget guards.
    pub fn fire_cron_trigger(
        &mut self,
        trigger_id: &str,
        canonical_utc_slot_sec: i64,
        active_run_exists: bool,
        credentials_ok: bool,
        budget_ok: bool,
        now: i64,
    ) -> Result<TriggerFireOutcome, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.fire_cron_trigger(
                    trigger_id,
                    canonical_utc_slot_sec,
                    active_run_exists,
                    credentials_ok,
                    budget_ok,
                    now,
                )
            });
        }
        let row: Option<(String, String, String, i64, Option<i64>, Option<i64>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT owner, project_id, config_json, enabled, last_slot_sec, blocked_slot_sec, blocked_reason
                 FROM automation_triggers WHERE id = ?1 AND kind='cron'",
                [trigger_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup cron trigger", e))?;
        let Some((owner, project_id, cfg_raw, enabled, last_slot, blocked_slot, blocked_reason)) =
            row
        else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.triggerNotFound",
            ));
        };
        if enabled == 0 {
            return Ok(TriggerFireOutcome::Disabled);
        }
        if last_slot.is_some_and(|slot| slot >= canonical_utc_slot_sec)
            || blocked_slot.is_some_and(|slot| slot > canonical_utc_slot_sec)
        {
            return Ok(TriggerFireOutcome::SkippedDuplicate);
        }
        self.expire_blocked_cron_slot(trigger_id, Some(canonical_utc_slot_sec), now)?;
        if active_run_exists {
            self.conn
                .execute(
                    "UPDATE automation_triggers SET last_slot_sec=?2,blocked_slot_sec=NULL,
                 blocked_reason=NULL,updated_at_ms=?3 WHERE id=?1",
                    params![trigger_id, canonical_utc_slot_sec, now],
                )
                .map_err(|e| store_err("consume overlapping slot", e))?;
            self.append_event(
                None,
                trigger_id,
                1,
                "trigger.skipped_overlap",
                &json!({"triggerId":trigger_id,"slotSec":canonical_utc_slot_sec}),
                now,
            )
            .map_err(|e| super::scheduler::store_msg_err(&e))?;
            return Ok(TriggerFireOutcome::SkippedOverlap);
        }
        let cfg: Value = serde_json::from_str(&cfg_raw).unwrap_or(Value::Null);
        let blocked = if !credentials_ok || !explicit_credentials_proven(&cfg) {
            Some((
                "trigger.blocked_credentials",
                TriggerFireOutcome::BlockedCredentials,
            ))
        } else if !budget_ok {
            Some(("trigger.blocked_budget", TriggerFireOutcome::BlockedBudget))
        } else {
            None
        };
        if let Some((reason, outcome)) = blocked {
            if blocked_slot != Some(canonical_utc_slot_sec)
                || blocked_reason.as_deref() != Some(reason)
            {
                self.conn.execute(
                    "UPDATE automation_triggers SET blocked_slot_sec=?2,blocked_reason=?3,updated_at_ms=?4 WHERE id=?1",
                    params![trigger_id,canonical_utc_slot_sec,reason,now],
                ).map_err(|e|store_err("record blocked cron slot",e))?;
                self.append_event(None,trigger_id,1,reason,
                    &json!({"triggerId":trigger_id,"slotSec":canonical_utc_slot_sec,"recoverable":true}),now)
                    .map_err(|e|super::scheduler::store_msg_err(&e))?;
            }
            return Ok(outcome);
        }
        let objective = cfg["templateObjective"]
            .as_str()
            .unwrap_or("Scheduled run")
            .to_string();
        let lead_agent = cfg["leadAgent"]
            .as_str()
            .unwrap_or("Claude Code")
            .to_string();
        let base_ref = cfg["baseRef"].as_str().unwrap_or("main").to_string();
        let (run_id, _) = self.create_run(
            &owner,
            &CreateRunParams {
                project_id: project_id.clone(),
                base_ref: base_ref.clone(),
                objective: objective.clone(),
                lead_agent: lead_agent.clone(),
                policy_ref: None,
            },
            now,
        )?;
        super::automation_budget::record_binding(self, &run_id, trigger_id, &cfg)?;
        // R3-12: Atomically create the executable Task alongside the Run so the supervisor
        // claims, executes, and settles it (never stranding an empty active Run!).
        let _ = self.create_task(
            &super::contract::CreateTaskParams {
                run_id: run_id.clone(),
                title: format!("[Cron] {objective}"),
                agent_id: lead_agent,
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({
                    "kind": "cron",
                    "triggerId": trigger_id,
                    "budgetScopeKey": cfg["budgetScopeKey"].as_str().map(str::to_owned).unwrap_or_else(||format!("trigger:{trigger_id}")),
                    "estimatedTurnNano": cfg["estimatedTurnNano"],
                    "strictBudget": true,
                    "turnMode":cfg["turnMode"],
                    "slotSec": canonical_utc_slot_sec,
                    "objective": objective,
                    "planOnly": false
                }),
                requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                branch: Some(format!("cron/{trigger_id}/{canonical_utc_slot_sec}")),
            },
            now,
        )?;
        self.conn
            .execute(
                "UPDATE automation_triggers SET last_slot_sec = ?2, blocked_slot_sec=NULL, blocked_reason=NULL, updated_at_ms = ?3 WHERE id = ?1",
                params![trigger_id, canonical_utc_slot_sec, now],
            )
            .map_err(|e| store_err("record cron slot", e))?;
        Ok(TriggerFireOutcome::CreatedRun { run_id })
    }

    /// Register a PR watch ONLY on a parent (root) task (`parent_task_id IS NULL`; §10.1 / T10).
    pub fn open_pr_watch(
        &mut self,
        pr_key: &str,
        run_id: &str,
        task_id: &str,
        host: &str,
        repo_id: &str,
        pr_number: i64,
        head_oid: &str,
        base_ref: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let parent: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT parent_task_id FROM tasks WHERE id = ?1 AND run_id = ?2",
                [task_id, run_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup watch task", e))?;
        match parent {
            None => {
                return Err(OrchestrationError::new(
                    ErrorCode::NotFound,
                    false,
                    "orch.error.taskNotFound",
                ));
            }
            Some(Some(_)) => {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.prWatchParentTaskOnly",
                ));
            }
            Some(None) => {}
        }
        let inserted=self.conn
            .execute(
                "INSERT INTO pr_watches
                 (pr_key, run_id, task_id, host, repo_id, pr_number, head_oid, base_ref,
                  review_cursor, comment_only_streak, consecutive_read_failures, paused, pause_reason,
                  terminated, last_checked_ms, last_full_sweep_ms, etag, updated_at_ms)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,NULL,0,0,0,NULL,0,?9,?9,NULL,?9)
                 ON CONFLICT(pr_key) DO NOTHING",
                params![pr_key, run_id, task_id, host, repo_id, pr_number, head_oid, base_ref, now],
            )
            .map_err(|e| store_err("insert pr_watch", e))?;
        if inserted != 1 {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.watchExists",
            ));
        }
        Ok(())
    }

    /// Reduce one PR poll tick atomically in SQLite (§10.1 / T10–T11):
    /// - 30s pending checks, 2m full sweep, rate-limit backoff
    /// - Only comment-only wakes increment the 10-wake pause counter; real progress resets it to 0
    /// - 8 consecutive read failures pause/stop; any successful read resets failure counter to 0
    /// - Stale-head check failures ignored; merged/closed terminates watch
    pub fn reduce_pr_watch_tick(
        &mut self,
        pr_key: &str,
        poll: &PrPollSnapshot,
        now: i64,
    ) -> Result<PrWatchTickResult, OrchestrationError> {
        let row: Option<(
            String,
            String,
            String,
            Option<String>,
            i64,
            i64,
            i64,
            Option<String>,
            i64,
        )> = self
            .conn
            .query_row(
                "SELECT run_id, task_id, head_oid, review_cursor, comment_only_streak,
                            consecutive_read_failures, paused, pause_reason, terminated
                     FROM pr_watches WHERE pr_key = ?1",
                [pr_key],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| store_err("lookup pr_watch", e))?;
        let Some((
            run_id,
            task_id,
            stored_head,
            stored_cursor,
            mut comment_streak,
            mut read_failures,
            paused_i,
            mut pause_reason,
            terminated_i,
        )) = row
        else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.prWatchNotFound",
            ));
        };
        let mut paused = paused_i != 0;
        let terminated = terminated_i != 0;
        if terminated || paused {
            return Ok(PrWatchTickResult {
                woke: false,
                paused,
                terminated,
                pause_reason,
                comment_only_streak: comment_streak,
                consecutive_read_failures: read_failures,
                next_poll_delay_ms: PR_FULL_SWEEP_INTERVAL_MS,
            });
        }

        let base_delay = if poll.checks_pending {
            PR_PENDING_CHECKS_INTERVAL_MS
        } else {
            PR_FULL_SWEEP_INTERVAL_MS
        };
        let next_delay = poll
            .rate_limit_retry_after_ms
            .map(|r| r.max(base_delay))
            .unwrap_or(base_delay);

        if poll.read_error.is_some() {
            read_failures += 1;
            if read_failures >= PR_READ_FAILURE_STOP_LIMIT {
                paused = true;
                pause_reason = Some("consecutive_read_failures".into());
            }
            self.conn
                .execute(
                    "UPDATE pr_watches SET consecutive_read_failures = ?2, paused = ?3, pause_reason = ?4, last_checked_ms = ?5, updated_at_ms = MAX(updated_at_ms+1,?5)
                     WHERE pr_key = ?1",
                    params![pr_key, read_failures, if paused { 1 } else { 0 }, pause_reason, now],
                )
                .map_err(|e| store_err("update pr_watch read error", e))?;
            // A failed observation cannot leave an untouched proposal
            // available for approval against potentially stale remote state.
            self.supersede_pr_revision(pr_key, now)?;
            return Ok(PrWatchTickResult {
                woke: false,
                paused,
                terminated: false,
                pause_reason,
                comment_only_streak: comment_streak,
                consecutive_read_failures: read_failures,
                next_poll_delay_ms: if poll.rate_limit_retry_after_ms.is_some() {
                    next_delay
                } else {
                    next_delay
                        .saturating_mul(1i64 << (read_failures - 1).clamp(0, 3))
                        .min(600_000)
                },
            });
        }

        // Successful read resets consecutive read failures!
        read_failures = 0;

        if let Some(ref terminal) = poll.merged_or_closed {
            self.conn
                .execute(
                    "UPDATE pr_watches SET terminated = 1, consecutive_read_failures = 0, last_checked_ms = ?2, updated_at_ms = MAX(updated_at_ms+1,?2)
                     WHERE pr_key = ?1",
                    params![pr_key, now],
                )
                .map_err(|e| store_err("terminate pr_watch", e))?;
            self.supersede_pr_revision(pr_key, now)?;
            let _ = self
                .append_event(
                    Some(&run_id),
                    &task_id,
                    1,
                    "pr.watch.terminated",
                    &json!({ "prKey": pr_key, "reason": terminal }),
                    now,
                )
                .map_err(|e| store_msg_err(&e))?;
            return Ok(PrWatchTickResult {
                woke: true,
                paused: false,
                terminated: true,
                pause_reason: None,
                comment_only_streak: comment_streak,
                consecutive_read_failures: 0,
                next_poll_delay_ms: 0,
            });
        }

        let head_changed = poll.head_oid != stored_head;
        let fresh_check_change = poll.checks_changed && poll.check_event_head_oid == poll.head_oid;
        let real_progress =
            head_changed || fresh_check_change || poll.conflict_changed || poll.merge_queue_changed;
        let cursor_advanced = poll.review_cursor.is_some() && poll.review_cursor != stored_cursor;
        let comment_only = !real_progress && (poll.new_comments > 0 || cursor_advanced);

        let mut woke = false;
        if real_progress {
            comment_streak = 0;
            woke = true;
        } else if comment_only {
            comment_streak += 1;
            if comment_streak >= PR_COMMENT_ONLY_PAUSE_LIMIT {
                paused = true;
                pause_reason = Some("comment_only_limit".into());
            } else {
                woke = true;
            }
        }

        let next_cursor = poll.review_cursor.clone().or(stored_cursor);
        self.conn
            .execute(
                "UPDATE pr_watches
                 SET head_oid = ?2, review_cursor = ?3, comment_only_streak = ?4,
                     consecutive_read_failures = 0, paused = ?5, pause_reason = ?6,
                     last_checked_ms = ?7, updated_at_ms = MAX(updated_at_ms+1,?7)
                 WHERE pr_key = ?1",
                params![
                    pr_key,
                    poll.head_oid,
                    next_cursor,
                    comment_streak,
                    if paused { 1 } else { 0 },
                    pause_reason,
                    now
                ],
            )
            .map_err(|e| store_err("update pr_watch tick", e))?;

        if paused || woke {
            self.supersede_pr_revision(pr_key, now)?;
        }
        if woke {
            let wake_seq = self
                .append_event(
                    Some(&run_id),
                    &task_id,
                    1,
                    "pr.watch.wake",
                    &json!({
                        "prKey": pr_key,
                        "headOid": poll.head_oid,
                        "realProgress": real_progress,
                        "commentOnlyStreak": comment_streak
                    }),
                    now,
                )
                .map_err(|e| store_msg_err(&e))?;
            self.conn.execute("INSERT INTO pr_revision_queue(pr_key,head,wake_seq) VALUES(?1,?2,?3)
                ON CONFLICT(pr_key) DO UPDATE SET head=excluded.head,wake_seq=excluded.wake_seq,plan=NULL",
                params![pr_key,poll.head_oid,wake_seq as i64]).map_err(|e|store_err("queue PR revision",e))?;
        }

        Ok(PrWatchTickResult {
            woke,
            paused,
            terminated,
            pause_reason,
            comment_only_streak: comment_streak,
            consecutive_read_failures: read_failures,
            next_poll_delay_ms: next_delay,
        })
    }
}

#[cfg(test)]
#[path = "automation_rt_tests.rs"]
mod tests;
