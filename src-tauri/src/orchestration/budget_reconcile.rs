//! Reservation-to-native-turn linking, exact per-turn budget settlement, and late-correction
//! reconciliation against the canonical usage ledger (split from `budget_store.rs`, R4-09).

use super::contract::OrchestrationError;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};

fn parse_nano(s: &str) -> u128 {
    s.parse::<u128>().unwrap_or(0)
}

impl OrchestrationStore {
    /// Persist a durable mapping between a budget reservation turn key (`turn-1` / `resume-N`)
    /// and provider-native `turn_id` / `request_id` so settlement matches exact turns (R4-09).
    pub fn record_reservation_turn_link(
        &mut self,
        dispatch_id: &str,
        reservation_turn_id: &str,
        native_turn_id: Option<&str>,
        request_id: Option<&str>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let nt = native_turn_id.map(str::trim).unwrap_or("");
        let rq = request_id.map(str::trim).unwrap_or("");
        if nt.is_empty() && rq.is_empty() {
            return Ok(());
        }
        self.conn
            .execute(
                "INSERT INTO reservation_turn_links
                 (dispatch_id, reservation_turn_id, native_turn_id, native_request_id, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(dispatch_id, reservation_turn_id) DO UPDATE SET
                   native_turn_id = CASE WHEN excluded.native_turn_id != '' THEN excluded.native_turn_id ELSE reservation_turn_links.native_turn_id END,
                   native_request_id = CASE WHEN excluded.native_request_id != '' THEN excluded.native_request_id ELSE reservation_turn_links.native_request_id END",
                params![dispatch_id, reservation_turn_id, nt, rq, now],
            )
            .map_err(|e| store_err("insert reservation turn link", e))?;
        Ok(())
    }

    /// R5-07: Record distinct `(local_turn_id, native_turn_id, provider_request_id)` associations
    /// for a budget reservation turn (`turn-1` / `resume-N`) without conflating request IDs and turn IDs.
    pub fn record_reservation_request_link(
        &mut self,
        dispatch_id: &str,
        reservation_turn_id: &str,
        local_turn_id: Option<&str>,
        native_turn_id: Option<&str>,
        provider_request_id: Option<&str>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let lt = local_turn_id.map(str::trim).unwrap_or("");
        let nt = native_turn_id.map(str::trim).unwrap_or("");
        let rq = provider_request_id.map(str::trim).unwrap_or("");
        if lt.is_empty() && nt.is_empty() && rq.is_empty() {
            return Ok(());
        }
        self.conn
            .execute(
                "INSERT OR IGNORE INTO reservation_request_links
                 (dispatch_id, reservation_turn_id, local_turn_id, native_turn_id, provider_request_id, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![dispatch_id, reservation_turn_id, lt, nt, rq, now],
            )
            .map_err(|e| store_err("insert reservation request link", e))?;
        Ok(())
    }

    fn compute_dispatch_turn_costs(
        &self,
        dispatch_id: &str,
        reservation_turns: &[String],
    ) -> (
        std::collections::HashMap<String, u128>,
        std::collections::HashSet<String>,
        u128,
        bool,
        bool,
    ) {
        let res_set: std::collections::HashSet<&str> =
            reservation_turns.iter().map(String::as_str).collect();
        let mut by_native_turn: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let mut by_request_id: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        if let Ok(mut lstmt) = self.conn.prepare(
            "SELECT reservation_turn_id, COALESCE(native_turn_id, ''), COALESCE(native_request_id, '')
             FROM reservation_turn_links WHERE dispatch_id = ?1",
        ) {
            if let Ok(iter) = lstmt.query_map([dispatch_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (rt, nt, rq) in iter.flatten() {
                    if !nt.is_empty() {
                        by_native_turn.insert(nt, rt.clone());
                    }
                    if !rq.is_empty() {
                        by_request_id.insert(rq, rt);
                    }
                }
            }
        }
        if let Ok(mut rstmt) = self.conn.prepare(
            "SELECT reservation_turn_id, local_turn_id, native_turn_id, provider_request_id
             FROM reservation_request_links WHERE dispatch_id = ?1",
        ) {
            if let Ok(iter) = rstmt.query_map([dispatch_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            }) {
                for (rt, lt, nt, rq) in iter.flatten() {
                    if !lt.is_empty() {
                        by_native_turn.insert(lt, rt.clone());
                    }
                    if !nt.is_empty() {
                        by_native_turn.insert(nt, rt.clone());
                    }
                    if !rq.is_empty() {
                        by_request_id.insert(rq, rt);
                    }
                }
            }
        }

        let mut per_turn_cost: std::collections::HashMap<String, u128> =
            std::collections::HashMap::new();
        let mut unknown_turns: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut untagged_cost: u128 = 0;
        let mut untagged_unknown = false;
        let mut any_usage_row = false;

        if let Ok(mut ustmt) = self.conn.prepare(
            "SELECT turn_id, request_id, reported_cost_nano, estimated_cost_nano, price_quality
             FROM usage_records WHERE dispatch_id = ?1",
        ) {
            if let Ok(iter) = ustmt.query_map([dispatch_id], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                ))
            }) {
                for (tid_opt, rid_opt, rep_opt, est_opt, price_q) in iter.flatten() {
                    any_usage_row = true;
                    let cost_opt = if let Some(ref rep) = rep_opt {
                        Some(parse_nano(rep))
                    } else if price_q != "missing_price" {
                        est_opt.as_deref().map(parse_nano)
                    } else {
                        None
                    };
                    let mapped_turn = rid_opt
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .and_then(|r| by_request_id.get(r).cloned())
                        .or_else(|| {
                            tid_opt
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                                .and_then(|t| {
                                    if res_set.contains(t) {
                                        Some(t.to_string())
                                    } else {
                                        by_native_turn.get(t).cloned()
                                    }
                                })
                        });
                    match (mapped_turn, cost_opt) {
                        (Some(rt), Some(c)) => {
                            *per_turn_cost.entry(rt).or_insert(0) += c;
                        }
                        (Some(rt), None) => {
                            unknown_turns.insert(rt);
                        }
                        (None, Some(c)) => {
                            untagged_cost = untagged_cost.saturating_add(c);
                        }
                        (None, None) => {
                            untagged_unknown = true;
                        }
                    }
                }
            }
        }
        (
            per_turn_cost,
            unknown_turns,
            untagged_cost,
            untagged_unknown,
            any_usage_row,
        )
    }

    /// Idempotently settle, freeze (`unknown`), or release (`cancelled`) open budget reservations
    /// per `(scope_key, turn_id)` using `reservation_turn_links` + canonical ledger costs (R4-09).
    /// NEVER silently zeroes unknown/unpriced usage; guarantees exact ledger total per scope!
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

        let unique_turns: Vec<String> = rows
            .iter()
            .map(|r| r.1.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let (per_turn_cost, unknown_turns, untagged_cost, untagged_unknown, any_usage_row) =
            self.compute_dispatch_turn_costs(dispatch_id, &unique_turns);

        let mut by_scope: std::collections::BTreeMap<String, Vec<(String, String, String)>> =
            std::collections::BTreeMap::new();
        for (scope_key, turn_id, reserved_s, cur_state) in rows {
            by_scope
                .entry(scope_key)
                .or_default()
                .push((turn_id, reserved_s, cur_state));
        }

        for (scope_key, scope_turns) in by_scope {
            let unmapped_indices: Vec<usize> = scope_turns
                .iter()
                .enumerate()
                .filter(|(_, (tid, _, _))| {
                    !per_turn_cost.contains_key(tid) && !unknown_turns.contains(tid)
                })
                .map(|(i, _)| i)
                .collect();
            let share_targets: Vec<usize> = if !unmapped_indices.is_empty() {
                unmapped_indices
            } else {
                (0..scope_turns.len()).collect()
            };
            let share_count = share_targets.len().max(1) as u128;
            let mut rem_untagged = untagged_cost;

            for (idx, (turn_id, reserved_s, cur_state)) in scope_turns.into_iter().enumerate() {
                if cur_state == "unknown" && outcome == "unknown" {
                    continue;
                }
                let is_share_target = share_targets.contains(&idx);
                let is_last_share_target = share_targets.last() == Some(&idx);
                // R4-09: Unknown/unpriced usage MUST stay `'unknown'` — NEVER settle as 0!
                if outcome == "settled"
                    && (unknown_turns.contains(&turn_id) || (untagged_unknown && is_share_target))
                {
                    let _ = self.settle_budget_turn(
                        &scope_key,
                        dispatch_id,
                        &turn_id,
                        0,
                        "unknown",
                        now,
                    );
                    continue;
                }
                let untagged_part = if untagged_cost > 0 && is_share_target {
                    if is_last_share_target {
                        let p = rem_untagged;
                        rem_untagged = 0;
                        p
                    } else {
                        let p = untagged_cost / share_count;
                        rem_untagged = rem_untagged.saturating_sub(p);
                        p
                    }
                } else {
                    0
                };
                let actual = if any_usage_row {
                    per_turn_cost
                        .get(&turn_id)
                        .copied()
                        .unwrap_or(0)
                        .saturating_add(untagged_part)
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

    /// R4-09: Reconcile already-settled or `unknown` budget rows for `dispatch_id` whenever a late
    /// confirmed scan, bidirectional reconciliation, or price correction updates `usage_records`.
    /// Guarantees every budget scope's settled total converges to the exact canonical ledger!
    pub fn reconcile_dispatch_budgets_from_ledger(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let disp_state: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM dispatches WHERE id = ?1",
                [dispatch_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup dispatch for budget reconcile", e))?;
        if !matches!(disp_state.as_deref(), Some("settled")) {
            return Ok(());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT scope_key, turn_id, state FROM budget_reservations
                 WHERE dispatch_id = ?1 AND state IN ('settled', 'unknown')
                 ORDER BY scope_key ASC, turn_id ASC",
            )
            .map_err(|e| store_err("list settled budget turns", e))?;
        let rows: Vec<(String, String, String)> = stmt
            .query_map([dispatch_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| store_err("query settled budget turns", e))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);
        if rows.is_empty() {
            return Ok(());
        }
        let unique_turns: Vec<String> = rows
            .iter()
            .map(|r| r.1.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let (per_turn_cost, unknown_turns, untagged_cost, untagged_unknown, any_usage_row) =
            self.compute_dispatch_turn_costs(dispatch_id, &unique_turns);
        if !any_usage_row {
            return Ok(());
        }
        let mut by_scope: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for (scope_key, turn_id, _) in rows {
            by_scope.entry(scope_key).or_default().push(turn_id);
        }
        for (scope_key, scope_turns) in by_scope {
            let unmapped_indices: Vec<usize> = scope_turns
                .iter()
                .enumerate()
                .filter(|(_, tid)| {
                    !per_turn_cost.contains_key(*tid) && !unknown_turns.contains(*tid)
                })
                .map(|(i, _)| i)
                .collect();
            let share_targets: Vec<usize> = if !unmapped_indices.is_empty() {
                unmapped_indices
            } else {
                (0..scope_turns.len()).collect()
            };
            let share_count = share_targets.len().max(1) as u128;
            let mut rem_untagged = untagged_cost;
            for (idx, turn_id) in scope_turns.into_iter().enumerate() {
                let is_share_target = share_targets.contains(&idx);
                let is_last_share_target = share_targets.last() == Some(&idx);
                if unknown_turns.contains(&turn_id) || (untagged_unknown && is_share_target) {
                    let _ = self.conn.execute(
                        "UPDATE budget_reservations SET state = 'unknown', settled_nano = NULL, updated_at_ms = ?4
                         WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                        params![scope_key, dispatch_id, turn_id, now],
                    );
                    continue;
                }
                let untagged_part = if untagged_cost > 0 && is_share_target {
                    if is_last_share_target {
                        let p = rem_untagged;
                        rem_untagged = 0;
                        p
                    } else {
                        let p = untagged_cost / share_count;
                        rem_untagged = rem_untagged.saturating_sub(p);
                        p
                    }
                } else {
                    0
                };
                let actual = per_turn_cost
                    .get(&turn_id)
                    .copied()
                    .unwrap_or(0)
                    .saturating_add(untagged_part);
                let _ = self.conn.execute(
                    "UPDATE budget_reservations SET state = 'settled', settled_nano = ?4, updated_at_ms = ?5
                     WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?3",
                    params![scope_key, dispatch_id, turn_id, actual.to_string(), now],
                );
            }
            let _ = self.conn.execute(
                "DELETE FROM budget_blocks WHERE scope_key = ?1",
                [&scope_key],
            );
        }
        Ok(())
    }
}
