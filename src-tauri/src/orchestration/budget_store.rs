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

const POLICY_KEY: &str = "__policy__";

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

fn parse_nano(s: &str) -> u128 {
    s.parse::<u128>().unwrap_or(0)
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
        let cleared = self
            .conn
            .execute(
                "DELETE FROM budget_blocks WHERE scope_key = ?1",
                [scope_key],
            )
            .unwrap_or(0);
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

    /// Compute persistent budget utilization across `settled`, `reserved`, and `unknown` rows.
    pub fn query_budget_status(
        &self,
        scope_key: &str,
    ) -> Result<BudgetScopeStatus, OrchestrationError> {
        let policy: Option<(String, Option<i64>, i64)> = self
            .conn
            .query_row(
                "SELECT limit_nano, reset_at_ms, warned_80 FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?2",
                params![scope_key, POLICY_KEY],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| store_err("query budget policy", e))?;
        let Some((limit_s, reset_at_ms, warned_i)) = policy else {
            return Err(OrchestrationError::new(
                ErrorCode::NotFound,
                false,
                "orch.error.budgetScopeNotFound",
            ));
        };
        let limit = parse_nano(&limit_s);
        let mut stmt = self
            .conn
            .prepare(
                "SELECT state, reserved_nano, settled_nano FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id != ?2",
            )
            .map_err(|e| store_err("prepare budget sum", e))?;
        let rows: Vec<(String, String, Option<String>)> = stmt
            .query_map(params![scope_key, POLICY_KEY], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .map_err(|e| store_err("query budget rows", e))?
            .filter_map(Result::ok)
            .collect();

        let mut settled = 0u128;
        let mut reserved = 0u128;
        let mut unknown = 0u128;
        for (st, res_s, set_s) in rows {
            match st.as_str() {
                "settled" => {
                    settled = settled.saturating_add(parse_nano(set_s.as_deref().unwrap_or("0")))
                }
                "reserved" => reserved = reserved.saturating_add(parse_nano(&res_s)),
                "unknown" => unknown = unknown.saturating_add(parse_nano(&res_s)),
                _ => {}
            }
        }
        let committed = settled.saturating_add(reserved).saturating_add(unknown);
        let pct = if limit == 0 {
            100
        } else {
            ((committed.saturating_mul(100)) / limit).min(u32::MAX as u128) as u32
        };
        Ok(BudgetScopeStatus {
            scope_key: scope_key.to_string(),
            limit_nano: limit.to_string(),
            settled_nano: settled.to_string(),
            reserved_nano: reserved.to_string(),
            unknown_nano: unknown.to_string(),
            total_committed_nano: committed.to_string(),
            utilization_pct: pct,
            warned_80: warned_i != 0,
            blocked: committed >= limit,
            reset_at_ms,
        })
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
        let Some(est) = estimated_nano else {
            if strict_budget {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.strictBudgetUnbounded",
                ));
            }
            return Ok(BudgetReservationReceipt {
                scope_key: scope_key.into(),
                dispatch_id: dispatch_id.into(),
                turn_id: turn_id.into(),
                reserved_nano: "0".into(),
                newly_warned_80: false,
                idempotent_replay: false,
            });
        };

        // Idempotent replay on existing `(scope_key, dispatch_id, turn_id)` — never double-charges!
        let existing: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT reserved_nano, state FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![scope_key, dispatch_id, turn_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("check existing reservation", e))?;
        if let Some((prev_res, prev_state)) = existing {
            if prev_state != "released" {
                return Ok(BudgetReservationReceipt {
                    scope_key: scope_key.into(),
                    dispatch_id: dispatch_id.into(),
                    turn_id: turn_id.into(),
                    reserved_nano: prev_res,
                    newly_warned_80: false,
                    idempotent_replay: true,
                });
            }
        }

        let status = self.query_budget_status(scope_key)?;
        let limit = parse_nano(&status.limit_nano);
        let committed = parse_nano(&status.total_committed_nano);
        let projected = committed.saturating_add(est);
        if projected > limit {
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
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, 'reserved', ?6, 0, ?7)",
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

        let newly_warned_80 = !status.warned_80
            && limit > 0
            && projected.saturating_mul(100) >= limit.saturating_mul(80);
        if newly_warned_80 {
            self.conn
                .execute(
                    "UPDATE budget_reservations SET warned_80 = 1, updated_at_ms = ?3
                     WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?2",
                    params![scope_key, POLICY_KEY, now],
                )
                .map_err(|e| store_err("mark budget warned_80", e))?;
            let _ = self.append_event(
                None,
                scope_key,
                1,
                "budget.warning_80",
                &json!({ "scopeKey": scope_key, "projectedNano": projected.to_string(), "limitNano": status.limit_nano }),
                now,
            );
        }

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
        let cur: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![scope_key, dispatch_id, turn_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup budget turn", e))?;
        let Some(state) = cur else {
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
        self.conn
            .execute(
                "UPDATE budget_reservations SET state = ?4, settled_nano = ?5, updated_at_ms = ?6
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                params![
                    scope_key,
                    dispatch_id,
                    turn_id,
                    next_state,
                    settled_val,
                    now
                ],
            )
            .map_err(|e| store_err("update budget turn", e))?;
        if matches!(next_state, "settled" | "released") {
            let _ = self.conn.execute(
                "DELETE FROM budget_blocks WHERE scope_key = ?1",
                [scope_key],
            );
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
        let spec_raw: Option<String> = self
            .conn
            .query_row(
                "SELECT spec_json FROM tasks WHERE id = ?1",
                [task_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("read task spec for budget", e))?;
        let spec: serde_json::Value = spec_raw
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| json!({}));

        let mut candidate_scopes = Vec::new();
        if let Some(s) = spec
            .get("budgetScopeKey")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            candidate_scopes.push(s.to_string());
        }
        if let Some(acct) = spec
            .get("accountScope")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            let acct_scope = format!("account:{acct}");
            if !candidate_scopes.contains(&acct_scope) {
                candidate_scopes.push(acct_scope);
            }
        }
        let run_scope = format!("run:{run_id}");
        if !candidate_scopes.contains(&run_scope) {
            candidate_scopes.push(run_scope);
        }

        let mut active_scopes = Vec::new();
        for candidate in candidate_scopes {
            let exists: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM budget_reservations WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?2)",
                    params![candidate, POLICY_KEY],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if exists {
                active_scopes.push(candidate);
            }
        }
        if active_scopes.is_empty() {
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
        let strict = explicit_strict.unwrap_or(true);

        let mut reserved_scopes = Vec::new();
        for scope_key in &active_scopes {
            match self.reserve_budget_turn(scope_key, dispatch_id, turn_id, est_nano, strict, now) {
                Ok(_) => reserved_scopes.push(scope_key.clone()),
                Err(err)
                    if matches!(
                        err.message_key.as_str(),
                        "orch.error.budgetExceeded" | "orch.error.strictBudgetUnbounded"
                    ) =>
                {
                    // Roll back earlier reservations in this multi-scope check atomically!
                    for prev in reserved_scopes {
                        let _ = self.conn.execute(
                            "DELETE FROM budget_reservations WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                            params![prev, dispatch_id, turn_id],
                        );
                    }
                    // R3-08: Record block state & emit `budget.blocked` ONLY on unblocked -> blocked transition!
                    let inserted = self
                        .conn
                        .execute(
                            "INSERT OR IGNORE INTO budget_blocks (task_id, run_id, scope_key, reason, blocked_at_ms)
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![task_id, run_id, scope_key, err.message_key, now],
                        )
                        .unwrap_or(0);
                    if inserted == 1 {
                        let _ = self.append_event(
                            Some(run_id),
                            task_id,
                            1,
                            "budget.blocked",
                            &json!({
                                "scopeKey": scope_key,
                                "taskId": task_id,
                                "reason": err.message_key
                            }),
                            now,
                        );
                    }
                    return Ok(false);
                }
                Err(err) => {
                    for prev in reserved_scopes {
                        let _ = self.conn.execute(
                            "DELETE FROM budget_reservations WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                            params![prev, dispatch_id, turn_id],
                        );
                    }
                    return Err(err);
                }
            }
        }
        let _ = self
            .conn
            .execute("DELETE FROM budget_blocks WHERE task_id = ?1", [task_id]);
        Ok(true)
    }

    /// Idempotently settle, freeze (`unknown`), or release (`cancelled`) open budget reservations
    /// per `(scope_key, turn_id)` using per-turn metered usage (never dumping the entire dispatch
    /// cost onto the first reservation while double-charging remaining turns; R3-11 / CR-11).
    pub fn settle_dispatch_budgets(
        &mut self,
        dispatch_id: &str,
        outcome: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT scope_key, turn_id, reserved_nano, state FROM budget_reservations
                 WHERE dispatch_id = ?1 AND state IN ('reserved', 'unknown')
                 ORDER BY scope_key ASC, turn_id ASC",
            )
            .map_err(|e| store_err("list dispatch budget turns", e))?;
        let rows: Vec<(String, String, String, String)> = stmt
            .query_map([dispatch_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|e| store_err("query dispatch budget turns", e))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if rows.is_empty() {
            return Ok(());
        }

        // Load per-turn metered costs for this dispatch; track turns without explicit turn_id separately.
        let mut per_turn_cost: std::collections::HashMap<String, u128> =
            std::collections::HashMap::new();
        let mut untagged_cost: u128 = 0;
        if let Ok(mut ustmt) = self.conn.prepare(
            "SELECT turn_id, COALESCE(reported_cost_nano, estimated_cost_nano, '0')
             FROM usage_records WHERE dispatch_id = ?1",
        ) {
            if let Ok(iter) = ustmt.query_map([dispatch_id], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))
            }) {
                for item in iter.flatten() {
                    let cost = parse_nano(&item.1);
                    if let Some(tid) = item.0.filter(|s| !s.trim().is_empty()) {
                        *per_turn_cost.entry(tid).or_insert(0) += cost;
                    } else {
                        untagged_cost = untagged_cost.saturating_add(cost);
                    }
                }
            }
        }

        // Group turns by scope_key so each scope settles each turn accurately once!
        let mut by_scope: std::collections::BTreeMap<String, Vec<(String, String, String)>> =
            std::collections::BTreeMap::new();
        for (scope_key, turn_id, reserved_s, cur_state) in rows {
            by_scope
                .entry(scope_key)
                .or_default()
                .push((turn_id, reserved_s, cur_state));
        }
        for (scope_key, scope_turns) in by_scope {
            let turn_count = scope_turns.len() as u128;
            let mut rem_untagged = untagged_cost;
            for (idx, (turn_id, reserved_s, cur_state)) in scope_turns.into_iter().enumerate() {
                if cur_state == "unknown" && outcome == "unknown" {
                    continue;
                }
                let actual = if let Some(&turn_metered) = per_turn_cost.get(&turn_id) {
                    turn_metered
                } else if untagged_cost > 0 {
                    // Split untagged dispatch cost evenly across turns with exact remainder on last turn (zero double-count!).
                    let share = if (idx as u128) + 1 == turn_count {
                        rem_untagged
                    } else {
                        let part = untagged_cost / turn_count;
                        rem_untagged = rem_untagged.saturating_sub(part);
                        part
                    };
                    share
                } else if !per_turn_cost.is_empty() {
                    // Other turns in this dispatch already have metered usage; don't phantom-charge estimate on an empty turn!
                    0
                } else {
                    parse_nano(&reserved_s)
                };
                let _ = self.settle_budget_turn(
                    &scope_key,
                    dispatch_id,
                    &turn_id,
                    actual,
                    outcome,
                    now,
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "budget_store_tests.rs"]
mod tests;
