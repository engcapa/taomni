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
    /// Persist or update the budget ceiling for a `scope_key`.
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

    /// Check if a persistent budget policy covers `(run_id, task_id)` and reserve for `(dispatch_id, turn_id)`
    /// inside the dispatch claim/resume transaction (CR-11 / TASK-21a).
    /// Returns `Ok(true)` if admitted (or no budget policy exists), `Ok(false)` if blocked by budget.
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

        let explicit_scope = spec
            .get("budgetScopeKey")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned);
        let run_scope = format!("run:{run_id}");
        let mut scopes = Vec::new();
        if let Some(s) = explicit_scope {
            scopes.push(s);
        }
        if !scopes.contains(&run_scope) {
            scopes.push(run_scope);
        }

        let strict = spec
            .get("strictBudget")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let est_nano: Option<u128> = spec
            .get("estimatedTurnNano")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u128>().ok())
                    .or_else(|| v.as_u64().map(u128::from))
            })
            .or_else(|| if strict { None } else { Some(1) });

        let mut active_scope = None;
        for candidate in scopes {
            let exists: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM budget_reservations WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?2)",
                    params![candidate, POLICY_KEY],
                    |r| r.get(0),
                )
                .unwrap_or(false);
            if exists {
                active_scope = Some(candidate);
                break;
            }
        }
        let Some(scope_key) = active_scope else {
            return Ok(true);
        };

        match self.reserve_budget_turn(&scope_key, dispatch_id, turn_id, est_nano, strict, now) {
            Ok(_) => Ok(true),
            Err(err)
                if matches!(
                    err.message_key.as_str(),
                    "orch.error.budgetExceeded" | "orch.error.strictBudgetUnbounded"
                ) =>
            {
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
                Ok(false)
            }
            Err(err) => Err(err),
        }
    }

    /// Idempotently settle, freeze (`unknown`), or release (`cancelled`) all open budget reservations
    /// associated with `dispatch_id` (CR-11).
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
                 WHERE dispatch_id = ?1 AND state IN ('reserved', 'unknown')",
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
        // Compute metered cost from usage_records for this dispatch if available.
        let metered_nano: u128 = self
            .conn
            .prepare(
                "SELECT COALESCE(reported_cost_nano, estimated_cost_nano, '0') FROM usage_records WHERE dispatch_id = ?1",
            )
            .ok()
            .and_then(|mut s| {
                s.query_map([dispatch_id], |r| r.get::<_, String>(0))
                    .ok()
                    .map(|it| it.filter_map(Result::ok).map(|v| parse_nano(&v)).sum())
            })
            .unwrap_or(0);

        for (idx, (scope_key, turn_id, reserved_s, cur_state)) in rows.into_iter().enumerate() {
            if cur_state == "unknown" && outcome == "unknown" {
                continue;
            }
            let actual = if idx == 0 && metered_nano > 0 {
                metered_nano
            } else {
                parse_nano(&reserved_s)
            };
            let _ =
                self.settle_budget_turn(&scope_key, dispatch_id, &turn_id, actual, outcome, now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_budget_enforces_80_once_strict_unbounded_unknown_retention_and_reopen_idempotency()
     {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("budget.db");
        let scope =
            build_budget_scope_key("acct-1", "claude", "local", "run-1", Some(1_900_000_000));
        {
            let mut store = OrchestrationStore::open(&db, "gen-b").unwrap();
            store
                .set_budget_policy(&scope, 1_000, Some(1_900_000_000), 1_000)
                .unwrap();

            // Strict unbounded turn rejected immediately!
            assert_eq!(
                store
                    .reserve_budget_turn(&scope, "d1", "t0", None, true, 1_010)
                    .unwrap_err()
                    .code,
                ErrorCode::ScopeDenied
            );

            // Reserve 850 -> triggers 80% warning ONCE.
            let r1 = store
                .reserve_budget_turn(&scope, "d1", "t1", Some(850), true, 1_020)
                .unwrap();
            assert!(r1.newly_warned_80);
            assert!(!r1.idempotent_replay);

            // Re-reserving same (dispatch, turn) is idempotent replay — never double-charges!
            let r1_dup = store
                .reserve_budget_turn(&scope, "d1", "t1", Some(850), true, 1_025)
                .unwrap();
            assert!(r1_dup.idempotent_replay);
            assert!(!r1_dup.newly_warned_80);

            // Exceeding ceiling (850 + 200 > 1000) blocked!
            assert_eq!(
                store
                    .reserve_budget_turn(&scope, "d2", "t1", Some(200), true, 1_030)
                    .unwrap_err()
                    .code,
                ErrorCode::ScopeDenied
            );

            // Unknown outcome retains reservation across restart!
            assert!(
                store
                    .settle_budget_turn(&scope, "d1", "t1", 0, "unknown", 1_040)
                    .unwrap()
            );
        }

        // Reopen DB from disk: unknown 850 still held, warned_80 still true!
        let mut reopened = OrchestrationStore::open(&db, "gen-b").unwrap();
        let st = reopened.query_budget_status(&scope).unwrap();
        assert_eq!(st.unknown_nano, "850");
        assert!(st.warned_80);

        // Reconcile unknown -> settled at 500; duplicate settle is no-op!
        assert!(
            reopened
                .settle_budget_turn(&scope, "d1", "t1", 500, "settled", 2_000)
                .unwrap()
        );
        assert!(
            !reopened
                .settle_budget_turn(&scope, "d1", "t1", 500, "settled", 2_010)
                .unwrap()
        );

        // Now 400 more fits (500 + 400 = 900 <= 1000), and warned_80 does NOT re-fire!
        let r2 = reopened
            .reserve_budget_turn(&scope, "d2", "t1", Some(400), true, 2_020)
            .unwrap();
        assert!(!r2.newly_warned_80);

        // Cancel d2 releases its 400 reservation cleanly.
        assert!(
            reopened
                .settle_budget_turn(&scope, "d2", "t1", 0, "cancelled", 2_030)
                .unwrap()
        );
        let final_st = reopened.query_budget_status(&scope).unwrap();
        assert_eq!(final_st.settled_nano, "500");
        assert_eq!(final_st.reserved_nano, "0");
    }

    #[test]
    fn cr11_claim_next_enforces_budget_skips_over_limit_and_settles_on_terminal() {
        use crate::orchestration::contract::{
            CreateRunParams, CreateTaskParams, WorkerDoneParams, WorkerOutcome,
        };
        let mut store = OrchestrationStore::open_in_memory("gen-cr11").unwrap();
        let (run_tight, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "p1".into(),
                    base_ref: "main".into(),
                    objective: "Tight".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
            .unwrap();
        let (run_ok, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "p2".into(),
                    base_ref: "main".into(),
                    objective: "Funded".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_001,
            )
            .unwrap();
        store
            .set_budget_policy(&format!("run:{run_tight}"), 100, None, 1_002)
            .unwrap();
        store
            .set_budget_policy(&format!("run:{run_ok}"), 1_000, None, 1_002)
            .unwrap();

        // Task 1 asks for 500 > 100 -> blocked; Task 2 asks for 300 <= 1000 -> admitted!
        let (_t_over, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: run_tight.clone(),
                    title: "Over budget".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "estimatedTurnNano": "500", "strictBudget": true }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                1_010,
            )
            .unwrap();
        let (t_ok, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: run_ok.clone(),
                    title: "Within budget".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "estimatedTurnNano": "300", "strictBudget": true }),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                1_011,
            )
            .unwrap();

        let claimed = store
            .claim_next(1_020)
            .unwrap()
            .expect("funded run must claim");
        assert_eq!(claimed.task_id, t_ok);
        let st_mid = store.query_budget_status(&format!("run:{run_ok}")).unwrap();
        assert_eq!(st_mid.reserved_nano, "300");

        // Second claim sees no remaining funded tasks (run_tight is still blocked).
        assert!(store.claim_next(1_025).unwrap().is_none());

        // Settle funded dispatch -> budget transitions reserved -> settled once!
        store
            .mark_dispatch_active(&claimed.dispatch_id, 1_030)
            .unwrap();
        store
            .worker_done(
                &WorkerDoneParams {
                    task_id: t_ok,
                    dispatch_id: claimed.dispatch_id.clone(),
                    revision: "2".into(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                1_040,
            )
            .unwrap();
        store.confirm_stop(&claimed.dispatch_id, 1_050).unwrap();
        let st_done = store.query_budget_status(&format!("run:{run_ok}")).unwrap();
        assert_eq!(st_done.reserved_nano, "0");
        assert_eq!(st_done.settled_nano, "300");
    }
}
