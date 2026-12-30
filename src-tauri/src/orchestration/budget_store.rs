//! Persistent SQLite budget ledger & pre-dispatch reservation (§8.2 / T1, T8 / TASK-21a).
//!
//! Tracks budgets across `(account, source, env, run, resetAt)` via `scope_key`, atomically
//! reserving per `(dispatch_id, turn_id)` before dispatch/resume, emitting a one-time 80% warning,
//! pausing on over-limit or strict unbounded turns, preserving `unknown` outcome reservations until
//! reconciled, and guaranteeing idempotent settlement across retries & restarts.

use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(super) const POLICY_KEY: &str = "__policy__";

fn zero_nano() -> String {
    "0".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetScopeStatus {
    pub scope_key: String,
    pub limit_nano: String,
    pub settled_nano: String,
    pub reserved_nano: String,
    pub unknown_nano: String,
    pub total_committed_nano: String,
    pub utilization_pct: u32,
    pub warned_80: bool,
    #[serde(default = "zero_nano")]
    pub historical_settled_nano: String,
    #[serde(default = "zero_nano")]
    pub late_settled_carry_nano: String,
    #[serde(default)]
    pub previous_period_unresolved: bool,
    pub blocked: bool,
    pub reset_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BudgetReservationReceipt {
    pub scope_key: String,
    pub dispatch_id: String,
    pub turn_id: String,
    pub reserved_nano: String,
    pub newly_warned_80: bool,
    pub idempotent_replay: bool,
}

pub fn build_budget_scope_key(
    account: &str,
    source: &str,
    env: &str,
    run_id: &str,
    reset_at_ms: Option<i64>,
) -> String {
    format!(
        "acct:{account}|src:{source}|env:{env}|run:{run_id}|reset:{}",
        reset_at_ms
            .map(|v| v.to_string())
            .unwrap_or_else(|| "none".into())
    )
}

pub(super) fn invalid_ledger() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.budgetLedgerInvalid")
}

pub(super) fn parse_nano(s: &str) -> Result<u128, OrchestrationError> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid_ledger());
    }
    s.parse().map_err(|_| invalid_ledger())
}

pub(super) fn add(a: u128, b: u128) -> Result<u128, OrchestrationError> {
    a.checked_add(b).ok_or_else(invalid_ledger)
}

impl OrchestrationStore {
    /// Persist or update the budget ceiling for a `scope_key` and clear any `budget_blocks`
    /// waiting on that scope so the supervisor wakes once to re-evaluate (R3-08).
    pub fn set_budget_policy(
        &mut self,
        scope_key: &str,
        limit_nano: u128,
        reset_at_ms: Option<i64>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.set_budget_policy(scope_key, limit_nano, reset_at_ms, now));
        }
        let reset_at_ms = self.validate_budget_policy_update(scope_key, reset_at_ms, now)?;
        super::budget_scope::retire_personal_limit(self, scope_key)?;
        self.conn
            .execute(
                "INSERT INTO budget_reservations
                 (scope_key, dispatch_id, turn_id, limit_nano, reserved_nano, settled_nano, state, reset_at_ms, warned_80, updated_at_ms)
                 VALUES (?1, ?2, ?2, ?3, '0', '0', 'policy', ?4, 0, ?5)
                 ON CONFLICT(scope_key, dispatch_id, turn_id) DO UPDATE SET
                   limit_nano = excluded.limit_nano,
                   reset_at_ms = excluded.reset_at_ms,
                   updated_at_ms = excluded.updated_at_ms",
                params![scope_key, POLICY_KEY, limit_nano.to_string(), reset_at_ms, now],
            )
            .map_err(|e| store_err("set budget policy", e))?;
        self.check_budget_warning(scope_key, now)?;
        let cleared = self
            .conn
            .execute(
                "DELETE FROM budget_blocks WHERE scope_key = ?1",
                [scope_key],
            )
            .map_err(|e| store_err("wake updated budget", e))?;
        if cleared > 0 {
            let _ = self.append_event(
                None,
                scope_key,
                1,
                "budget.updated",
                &json!({ "scopeKey": scope_key, "unblockedTasks": cleared }),
                now,
            );
        }
        Ok(())
    }

    /// Atomically reserve budget for `(scope_key, dispatch_id, turn_id)` before dispatch or resume.
    pub fn reserve_budget_turn(
        &mut self,
        scope_key: &str,
        dispatch_id: &str,
        turn_id: &str,
        estimated_nano: Option<u128>,
        strict_budget: bool,
        now: i64,
    ) -> Result<BudgetReservationReceipt, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.reserve_budget_turn(
                    scope_key,
                    dispatch_id,
                    turn_id,
                    estimated_nano,
                    strict_budget,
                    now,
                )
            });
        }
        let Some(est) = estimated_nano.filter(|n| *n > 0) else {
            // An aggregate policy is still a limit in reserve mode. Missing
            // or zero estimates are not free authorization.
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.strictBudgetUnbounded",
            ));
        };
        let _ = strict_budget; // Strict native enforcement is validated at launch.
        // Idempotent replay on existing `(scope_key, dispatch_id, turn_id)` — never double-charges!
        let existing: Option<(String, String, Option<i64>)> = self
            .conn
            .query_row(
                "SELECT reserved_nano, state, reset_at_ms FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![scope_key, dispatch_id, turn_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("check existing reservation", e))?;
        let status = self.query_budget_status(scope_key)?;
        if status.reset_at_ms.is_some_and(|deadline| deadline <= now) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.budgetResetRequired",
            ));
        }
        if status.previous_period_unresolved {
            return Err(super::budget_cycles::history_unresolved());
        }
        if let Some((prev_res, prev_state, previous_reset)) = existing {
            if previous_reset != status.reset_at_ms
                && !self
                    .closed_budget_periods(scope_key, status.reset_at_ms)?
                    .is_empty()
            {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.budgetReservationConsumed",
                ));
            }
            if prev_state == "reserved" && parse_nano(&prev_res)? == est {
                if parse_nano(&status.total_committed_nano)? > parse_nano(&status.limit_nano)? {
                    return Err(OrchestrationError::new(
                        ErrorCode::ScopeDenied,
                        false,
                        "orch.error.budgetExceeded",
                    ));
                }
                return Ok(BudgetReservationReceipt {
                    scope_key: scope_key.into(),
                    dispatch_id: dispatch_id.into(),
                    turn_id: turn_id.into(),
                    reserved_nano: prev_res,
                    newly_warned_80: false,
                    idempotent_replay: true,
                });
            }
            if prev_state != "released" {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.budgetReservationConsumed",
                ));
            }
        }

        let limit = parse_nano(&status.limit_nano)?;
        let committed = parse_nano(&status.total_committed_nano)?;
        let projected = committed.checked_add(est);
        if projected.is_none_or(|n| n > limit) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.budgetExceeded",
            )
            .with_details(json!({
                "scopeKey": scope_key,
                "limitNano": status.limit_nano,
                "committedNano": status.total_committed_nano,
                "requestedNano": est.to_string()
            })));
        }

        self.conn
            .execute(
                "INSERT INTO budget_reservations
                 (scope_key, dispatch_id, turn_id, limit_nano, reserved_nano, settled_nano, state, reset_at_ms, warned_80, updated_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, 'reserved', ?6, 0, ?7)
                 ON CONFLICT(scope_key,dispatch_id,turn_id) DO UPDATE SET
                   limit_nano=excluded.limit_nano,reserved_nano=excluded.reserved_nano,
                   settled_nano=NULL,state='reserved',reset_at_ms=excluded.reset_at_ms,updated_at_ms=excluded.updated_at_ms
                 WHERE budget_reservations.state='released'",
                params![
                    scope_key,
                    dispatch_id,
                    turn_id,
                    status.limit_nano,
                    est.to_string(),
                    status.reset_at_ms,
                    now
                ],
            )
            .map_err(|e| store_err("insert budget reservation", e))?;

        let newly_warned_80 =
            self.publish_budget_warning(&status, projected.ok_or_else(invalid_ledger)?, now)?;
        Ok(BudgetReservationReceipt {
            scope_key: scope_key.into(),
            dispatch_id: dispatch_id.into(),
            turn_id: turn_id.into(),
            reserved_nano: est.to_string(),
            newly_warned_80,
            idempotent_replay: false,
        })
    }

    /// Settle, release (cancelled), or freeze (`unknown`) a reserved turn idempotently.
    pub fn settle_budget_turn(
        &mut self,
        scope_key: &str,
        dispatch_id: &str,
        turn_id: &str,
        actual_nano: u128,
        outcome: &str, // "settled" | "unknown" | "cancelled"
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.settle_budget_turn(scope_key, dispatch_id, turn_id, actual_nano, outcome, now)
            });
        }
        let changed =
            self.apply_budget_turn(scope_key, dispatch_id, turn_id, actual_nano, outcome, now)?;
        if changed {
            self.check_budget_warning(scope_key, now)?;
        }
        Ok(changed)
    }

    // Multi-turn settlement checks each affected policy once after the batch.
    pub(super) fn apply_budget_turn(
        &mut self,
        scope_key: &str,
        dispatch_id: &str,
        turn_id: &str,
        actual_nano: u128,
        outcome: &str,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let cur: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT state,reserved_nano FROM budget_reservations
             WHERE scope_key=?1 AND dispatch_id=?2 AND turn_id=?3",
                params![scope_key, dispatch_id, turn_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup budget turn", e))?;
        let Some((state, reserved)) = cur else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.budgetTurnNotFound",
            ));
        };
        // Duplicate settlement on already terminal state is an idempotent no-op (never double-charges!).
        if state == "settled" || state == "released" {
            return Ok(false);
        }
        let (next_state, settled_val) = match outcome {
            "settled" => ("settled", Some(actual_nano.to_string())),
            "unknown" => ("unknown", None),
            "cancelled" => ("released", Some("0".to_string())),
            _ => {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidBudgetOutcome",
                ));
            }
        };
        let retained = if next_state == "unknown" {
            parse_nano(&reserved)?.max(actual_nano).to_string()
        } else {
            reserved
        };
        self.conn
            .execute(
                "UPDATE budget_reservations SET state = ?4, settled_nano = ?5, updated_at_ms = ?6, reserved_nano=?7
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![
                    scope_key,
                    dispatch_id,
                    turn_id,
                    next_state,
                    settled_val,
                    now,
                    retained
                ],
            )
            .map_err(|e| store_err("update budget turn", e))?;
        if matches!(next_state, "settled" | "released") {
            self.conn
                .execute(
                    "DELETE FROM budget_blocks WHERE scope_key = ?1",
                    [scope_key],
                )
                .map_err(|e| store_err("wake budget waiters", e))?;
        }
        let _ = self
            .append_event(
                None,
                scope_key,
                1,
                "budget.turn_updated",
                &json!({ "scopeKey": scope_key, "dispatchId": dispatch_id, "turnId": turn_id, "state": next_state }),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        Ok(true)
    }

    /// Reclaim only holds proven never submitted. Invalid or terminal queued
    /// delegations must not lock capacity forever, even when all slots are full.
    pub(super) fn reclaim_unstarted_delegation_budgets(
        &mut self,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let holds: Vec<(String, Option<String>, bool)> = self.conn.prepare(
            "SELECT DISTINCT b.dispatch_id,t.run_id,
                 t.id IS NULL OR COALESCE(r.state,'missing')!='active' OR t.state IN ('cancelled','failed','completed','circuit_broken')
                 OR EXISTS(SELECT 1 FROM task_deps td JOIN tasks d ON d.id=td.depends_on_task_id
                           WHERE td.task_id=t.id AND d.state IN ('cancelled','failed','circuit_broken'))
                 OR EXISTS(SELECT 1 FROM gates g WHERE g.target_id=t.id AND g.state IN ('denied','expired'))
                 OR EXISTS(SELECT 1 FROM budget_reservations h JOIN budget_reservations p
                           ON p.scope_key=h.scope_key AND p.state='policy'
                           WHERE h.dispatch_id=b.dispatch_id AND h.turn_id='delegate-init'
                               AND h.state='reserved' AND p.reset_at_ms<=?1)
             FROM budget_reservations b LEFT JOIN tasks t ON t.id=b.dispatch_id
             LEFT JOIN runs r ON r.id=t.run_id
             WHERE b.turn_id='delegate-init' AND b.state='reserved' AND t.active_dispatch_id IS NULL"
        ).and_then(|mut stmt|stmt.query_map([now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()).map_err(|e|store_err("read held delegations",e))?;
        for (task, run, terminal) in holds {
            if terminal
                || run.is_none()
                || !super::grant_lineage::pending_delegation_valid(
                    self,
                    run.as_deref().unwrap_or_default(),
                    &task,
                    now,
                )?
            {
                self.release_unstarted_budget_turn(&task, "delegate-init", now)?;
            }
        }
        Ok(())
    }

    fn block_budget_task(
        &self,
        run: &str,
        task: &str,
        scope: &str,
        reason: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let inserted=self.conn.execute(
            "INSERT INTO budget_blocks(task_id,run_id,scope_key,reason,blocked_at_ms) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(task_id) DO UPDATE SET scope_key=excluded.scope_key,reason=excluded.reason,blocked_at_ms=excluded.blocked_at_ms
             WHERE budget_blocks.run_id=excluded.run_id AND (budget_blocks.scope_key<>excluded.scope_key OR budget_blocks.reason<>excluded.reason)",
            params![task,run,scope,reason,now],
        ).map_err(|e|store_err("record budget block",e))?;
        if inserted == 1 {
            self.append_event(
                Some(run),
                task,
                1,
                "budget.blocked",
                &json!({"scopeKey":scope,"taskId":task,"reason":reason}),
                now,
            )
            .map_err(|e| store_msg_err(&e))?;
        }
        Ok(())
    }

    /// Enforce ALL matching budget policies (explicit scope, account scope, run scope, environment
    /// scope) simultaneously inside the dispatch claim/resume transaction (R3-08, R3-11 / CR-11).
    /// - Under strict budget OR missing turn estimate when configured, rejects unbounded turns
    ///   (never reserving a fake 1 nano).
    /// - Rolls back partial reservations atomically if ANY matching scope rejects.
    /// - Records transition in `budget_blocks` and emits `budget.blocked` ONLY on transition
    ///   (`unblocked -> blocked`), eliminating infinite write/WAL/CPU feedback loops!
    pub fn reserve_dispatch_budget_if_configured(
        &mut self,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        turn_id: &str,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        self.reserve_action_budget(
            run_id,
            task_id,
            dispatch_id,
            super::billing_admission::BudgetTurn::Scheduled(turn_id),
            now,
        )
    }

    pub(super) fn reserve_action_budget(
        &mut self,
        run_id: &str,
        task_id: &str,
        dispatch_id: &str,
        turn: super::billing_admission::BudgetTurn<'_>,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let turn_id = turn.id();
        let (spec_raw, agent, parent): (String, String, Option<String>) = self
            .conn
            .query_row(
                "SELECT spec_json,agent_id,parent_task_id FROM tasks WHERE id=?1 AND run_id=?2",
                params![task_id, run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("read task spec for budget", e))?
            .ok_or_else(invalid_ledger)?;
        let mut spec: serde_json::Value =
            serde_json::from_str(&spec_raw).map_err(|_| invalid_ledger())?;
        if let Some(parent) = parent {
            match super::delegate_mcp::inherit_budget(self, run_id, &parent, &spec) {
                Ok(bound) => {
                    // Legacy queued tasks may lack the previously omitted budget
                    // fields. Persist the real bound spec so launcher and reservation
                    // use the same strict turn mode and exact native cap.
                    if bound != spec {
                        self.conn
                            .execute(
                                "UPDATE tasks SET spec_json=?2 WHERE id=?1",
                                params![task_id, bound.to_string()],
                            )
                            .map_err(|e| store_err("bind inherited dispatch budget", e))?;
                        spec = bound;
                    }
                }
                Err(err) if err.code == ErrorCode::ScopeDenied => {
                    if turn_id == "turn-1" {
                        self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
                    }
                    let scope = format!("run:{run_id}");
                    self.block_budget_task(run_id, task_id, &scope, &err.message_key, now)?;
                    return Ok(false);
                }
                Err(err) => return Err(err),
            }
        }
        let (revision_bound, origin_scopes) =
            match super::revision_budget::bind_for_dispatch(self, task_id, run_id, &spec) {
                Ok(bound) => bound,
                Err(err) if err.code == ErrorCode::ScopeDenied => {
                    if turn_id == "turn-1" {
                        self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
                    }
                    let scope = format!("run:{run_id}");
                    self.block_budget_task(run_id, task_id, &scope, &err.message_key, now)?;
                    return Ok(false);
                }
                Err(err) => return Err(err),
            };
        if revision_bound != spec {
            self.conn
                .execute(
                    "UPDATE tasks SET spec_json=?2 WHERE id=?1",
                    params![task_id, revision_bound.to_string()],
                )
                .map_err(|e| store_err("bind revision origin budget", e))?;
            spec = revision_bound;
        }
        let environment = self.dispatch_budget_environment(task_id, dispatch_id)?;
        let explicit = spec["budgetScopeKey"].as_str();
        let mut active_scopes =
            self.matching_budget_scopes(Some(run_id), &agent, &environment, explicit)?;
        if let Some(origin) = explicit
            .and_then(|scope| scope.strip_prefix("run:"))
            .filter(|r| *r != run_id)
        {
            active_scopes.extend(self.matching_budget_scopes(
                Some(origin),
                &agent,
                &environment,
                explicit,
            )?);
        }
        if let Some(trigger) = spec["triggerId"].as_str() {
            active_scopes.extend(self.matching_budget_scopes(
                Some(run_id),
                &agent,
                &environment,
                Some(&format!("trigger:{trigger}")),
            )?);
        }
        // Recheck unattended financing against immutable occurrence identity,
        // the live template and actual origin Run inside this very reservation
        // transaction. Review descendants preserve their automation origin too.
        let mut automation = Vec::new();
        for bound_run in std::iter::once(run_id).chain(origin_scopes.iter().map(|o| o.run.as_str()))
        {
            match super::automation_budget::validate_claim(self, bound_run, &spec, Some(&agent)) {
                Ok(Some(binding)) => {
                    automation.push(bound_run.to_owned());
                    active_scopes.extend(self.matching_budget_scopes(
                        binding.scope.strip_prefix("run:"),
                        &agent,
                        &environment,
                        Some(&binding.scope),
                    )?);
                    active_scopes.extend(self.matching_budget_scopes(
                        Some(bound_run),
                        &agent,
                        &environment,
                        Some(&format!("trigger:{}", binding.trigger)),
                    )?);
                }
                Ok(None) => {}
                Err(err) if err.code == ErrorCode::ScopeDenied => {
                    if turn_id == "turn-1" {
                        self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
                    }
                    // Bind this blocked occurrence to its known funding scope
                    // so policy/template edits can wake it without busy looping.
                    let scope = super::automation_budget::load_binding(self, bound_run)?
                        .map(|b| b.scope)
                        .unwrap_or_else(|| format!("run:{run_id}"));
                    self.block_budget_task(run_id, task_id, &scope, &err.message_key, now)?;
                    return Ok(false);
                }
                Err(err) => return Err(err),
            }
        }
        let origin_keys = origin_scopes
            .iter()
            .map(|o| o.explicit.clone())
            .collect::<Vec<_>>();
        for origin in origin_scopes {
            // A follow-up can have a custom or inherited explicit key, but
            // that cannot replace the actual original Run and composite
            // dimensions. Use Core's durable revision lineage, never caller
            // originRunId/trigger assertions.
            active_scopes.extend(self.matching_budget_scopes(
                Some(&origin.run),
                &agent,
                &environment,
                Some(&origin.explicit),
            )?);
            if let Some(original_run) = origin.explicit.strip_prefix("run:") {
                active_scopes.extend(self.matching_budget_scopes(
                    Some(original_run),
                    &agent,
                    &environment,
                    Some(&origin.explicit),
                )?);
            }
            if let Some(trigger) = origin.trigger {
                active_scopes.extend(self.matching_budget_scopes(
                    Some(&origin.run),
                    &agent,
                    &environment,
                    Some(&format!("trigger:{trigger}")),
                )?);
            }
        }
        active_scopes.sort_unstable();
        active_scopes.dedup();
        if let Err(error) = self.bind_claim_scopes(
            task_id,
            &agent,
            dispatch_id,
            &turn,
            explicit,
            &origin_keys,
            &automation,
            &mut active_scopes,
            now,
        ) {
            if !matches!(
                error.code,
                ErrorCode::ScopeDenied | ErrorCode::ToolUnavailable
            ) {
                return Err(error);
            }
            if turn_id == "turn-1" {
                self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
            }
            let scope = active_scopes
                .iter()
                .find(|s| super::budget_scope::requires_account_attestation(s))
                .cloned()
                .unwrap_or_else(|| format!("run:{run_id}"));
            self.block_budget_task(
                run_id,
                task_id,
                &scope,
                if error.message_key == "orch.error.providerLimited" {
                    "orch.error.providerLimited"
                } else {
                    "orch.error.delegateBudgetScopeDenied"
                },
                now,
            )?;
            return Ok(false);
        }
        // Explicit strict mode is a contract, even in the absence of a
        // configured aggregate policy. Invalid/missing ceilings or providers
        // without a native limit must not fall back to unbounded launch.
        if spec["turnMode"] == "strict" {
            // The CLI estimates spend after requests. It cannot itself
            // prevent an online provider from exceeding a USD ceiling.
            let bounded = if self.approved_model_plan(task_id)? {
                !active_scopes.is_empty()
                    && super::billing_admission::bounded_claim(dispatch_id, &spec)
            } else {
                super::run_budget::supports_cap(&agent)
            };
            if !bounded || super::run_budget::launch_limit(&spec).is_none() {
                let scope = active_scopes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| format!("run:{run_id}"));
                let reason = "orch.error.strictBudgetUnbounded";
                if turn_id == "turn-1" {
                    self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
                }
                self.block_budget_task(run_id, task_id, &scope, reason, now)?;
                return Ok(false);
            }
        }
        if active_scopes.is_empty() {
            if turn_id == "turn-1" {
                self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
            }
            let _ = self
                .conn
                .execute("DELETE FROM budget_blocks WHERE task_id = ?1", [task_id]);
            return Ok(true);
        }

        let explicit_strict = spec.get("strictBudget").and_then(|v| v.as_bool());
        let est_nano: Option<u128> = spec
            .get("estimatedTurnNano")
            .or_else(|| spec.get("estimatedCostNano"))
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u128>().ok())
                    .or_else(|| v.as_u64().map(u128::from))
            });
        // R3-11: Default to strict when a budget policy is configured and estimate is missing
        // unless caller explicitly opted into `strictBudget: false` with a known non-zero estimate!
        let strict = spec["turnMode"] == "strict" || explicit_strict.unwrap_or(true);
        let est_nano = if spec["turnMode"] == "strict" {
            // The provider-specific guarantee was checked before reserving any scope.
            est_nano.filter(|n| *n > 0)
        } else {
            est_nano
        };

        // A savepoint preserves existing idempotent reservations, warning
        // flags and event sequence if ANY scope denies the new turn.
        self.conn
            .execute_batch("SAVEPOINT budget_multi_scope")
            .map_err(|e| store_err("begin budget multi-scope", e))?;
        if turn_id == "turn-1" {
            if let Err(err) = self.release_unstarted_budget_turn(task_id, "delegate-init", now) {
                self.conn
                    .execute_batch("ROLLBACK TO budget_multi_scope; RELEASE budget_multi_scope")
                    .map_err(|e| store_err("rollback delegated budget", e))?;
                return Err(err);
            }
        }
        let mut denied = None;
        for scope_key in &active_scopes {
            if let Err(err) =
                self.reserve_budget_turn(scope_key, dispatch_id, turn_id, est_nano, strict, now)
            {
                denied = Some((scope_key, err));
                break;
            }
        }
        if let Some((scope_key, err)) = denied {
            self.conn
                .execute_batch("ROLLBACK TO budget_multi_scope; RELEASE budget_multi_scope")
                .map_err(|e| store_err("rollback budget multi-scope", e))?;
            if !matches!(
                err.message_key.as_str(),
                "orch.error.budgetExceeded"
                    | "orch.error.strictBudgetUnbounded"
                    | "orch.error.budgetResetRequired"
                    | "orch.error.budgetPreviousPeriodUnresolved"
            ) {
                return Err(err);
            }
            // A hold cannot remain committed to a task that cannot transfer it.
            // The next eligible attempt will reserve from the live policy anew.
            if turn_id == "turn-1" {
                self.release_unstarted_budget_turn(task_id, "delegate-init", now)?;
            }
            self.block_budget_task(run_id, task_id, scope_key, &err.message_key, now)?;
            return Ok(false);
        }
        self.conn
            .execute_batch("RELEASE budget_multi_scope")
            .map_err(|e| store_err("commit budget multi-scope", e))?;
        let _ = self
            .conn
            .execute("DELETE FROM budget_blocks WHERE task_id = ?1", [task_id]);
        Ok(true)
    }
}

#[cfg(test)]
#[path = "budget_store_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "r31_budget_tests.rs"]
mod r31_tests;
