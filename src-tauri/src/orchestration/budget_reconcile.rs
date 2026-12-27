//! Reservation-to-native-turn linking, exact per-turn budget settlement, and late-correction
//! reconciliation against the canonical usage ledger (split from `budget_store.rs`, R4-09).

use super::budget_store::{invalid_ledger, parse_nano};
use super::contract::OrchestrationError;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};

use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Default)]
struct TurnCosts {
    known: HashMap<String, u128>,
    uncertain: HashSet<String>,
    // Unattributed but priced usage must never be divided among unrelated turns.
    untagged: Option<u128>,
    untagged_unknown: bool,
}

fn record_link(map: &mut HashMap<String, Option<String>>, key: String, turn: &str) {
    if !key.is_empty() {
        map.entry(key)
            .and_modify(|old| {
                if old.as_deref() != Some(turn) {
                    *old = None;
                }
            })
            .or_insert_with(|| Some(turn.into()));
    }
}

impl TurnCosts {
    fn resolved(mut self, turns: &BTreeSet<String>) -> Self {
        let missing: Vec<_> = turns
            .iter()
            .filter(|t| !self.known.contains_key(*t) && !self.uncertain.contains(*t))
            .collect();
        if self.untagged_unknown {
            self.uncertain.extend(turns.iter().cloned());
        } else if let Some(unallocated) = self.untagged {
            if missing.len() == 1 {
                // Only one outstanding reservation can absorb the unattributed
                // ledger total, preserving aggregate cost. Never split over
                // multiple turns or reduce another turn to a fabricated zero.
                self.known.insert(missing[0].clone(), unallocated);
            } else if turns.len() == 1 {
                let turn = turns.first().unwrap().clone();
                let current = self.known.entry(turn.clone()).or_default();
                if let Some(n) = current.checked_add(unallocated) {
                    *current = n;
                } else {
                    self.uncertain.insert(turn);
                }
            } else {
                self.uncertain.extend(turns.iter().cloned());
            }
        }
        self
    }

    fn cost(&self, turn: &str) -> Option<u128> {
        (!self.uncertain.contains(turn))
            .then(|| self.known.get(turn).copied())
            .flatten()
    }

    fn floor(&self, turn: &str) -> u128 {
        // Where attribution is unresolved, hold a conservative unknown floor;
        // it is not a per-turn settled charge.
        let known = self.known.get(turn).copied().unwrap_or(0);
        if self.uncertain.contains(turn) {
            known.saturating_add(self.untagged.unwrap_or(0))
        } else {
            known
        }
    }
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
    ) -> Result<TurnCosts, OrchestrationError> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT turn_id FROM budget_reservations WHERE dispatch_id=?1")
            .map_err(|e| store_err("list reservation identities", e))?;
        let turns: BTreeSet<String> = stmt
            .query_map([dispatch_id], |r| r.get(0))
            .map_err(|e| store_err("read reservation identities", e))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| store_err("decode reservation identities", e))?;
        let mut by_turn = HashMap::new();
        let mut by_request = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT reservation_turn_id, '', COALESCE(native_turn_id,''), COALESCE(native_request_id,'')
             FROM reservation_turn_links WHERE dispatch_id=?1
             UNION ALL SELECT reservation_turn_id,local_turn_id,native_turn_id,provider_request_id
             FROM reservation_request_links WHERE dispatch_id=?1"
        ).map_err(|e|store_err("read budget links",e))?;
        let rows = stmt
            .query_map([dispatch_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| store_err("query budget links", e))?;
        for row in rows {
            let (local, lt, nt, rq) = row.map_err(|e| store_err("decode budget link", e))?;
            record_link(&mut by_turn, lt, &local);
            record_link(&mut by_turn, nt, &local);
            record_link(&mut by_request, rq, &local);
        }
        let mut costs = TurnCosts::default();
        let mut stmt = self.conn.prepare(
            "SELECT turn_id,request_id,reported_cost_nano,estimated_cost_nano,price_quality,usage_quality,pricing_version,observed_at_ms,model,pricing_window_id,
                    input_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,output_tokens,reasoning_tokens
             FROM usage_records WHERE dispatch_id=?1"
        ).map_err(|e|store_err("read budget usage",e))?;
        let rows = stmt
            .query_map([dispatch_id], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<i64>>(9)?,
                    [
                        r.get::<_, i64>(10)?,
                        r.get(11)?,
                        r.get(12)?,
                        r.get(13)?,
                        r.get(14)?,
                        r.get(15)?,
                    ],
                ))
            })
            .map_err(|e| store_err("query budget usage", e))?;
        for row in rows {
            let (
                turn,
                request,
                reported,
                estimated,
                price,
                quality,
                pricing_version,
                observed_at,
                model,
                pricing_window_id,
                counts,
            ) = row.map_err(|e| store_err("decode budget usage", e))?;
            let cost = if !matches!(quality.as_str(), "confirmed" | "provisional") {
                None
            } else if let Some(raw) = reported {
                parse_nano(&raw).ok()
            } else if matches!(price.as_str(), "priced" | "estimated_fallback")
                && counts.iter().all(|n| *n >= 0)
            {
                let expected = pricing_version.as_deref().and_then(|version| {
                    self.reference_cost_at(
                        version,
                        pricing_window_id,
                        &model,
                        observed_at,
                        counts.map(|n| n as u64),
                    )
                });
                estimated
                    .as_deref()
                    .and_then(|n| parse_nano(n).ok())
                    .filter(|n| expected == Some(*n))
            } else {
                None
            };
            let mut candidates = BTreeSet::new();
            let mut ambiguous = false;
            for linked in [
                turn.as_ref().and_then(|t| by_turn.get(t)),
                request.as_ref().and_then(|r| by_request.get(r)),
            ]
            .into_iter()
            .flatten()
            {
                if let Some(t) = linked {
                    candidates.insert(t.clone());
                } else {
                    ambiguous = true;
                }
            }
            if let Some(t) = turn.filter(|t| turns.contains(t)) {
                candidates.insert(t);
            }
            if ambiguous || candidates.len() > 1 || candidates.iter().any(|t| !turns.contains(t)) {
                costs.untagged_unknown = true;
                if let Some(n) = cost {
                    costs.untagged = Some(
                        costs
                            .untagged
                            .unwrap_or(0)
                            .checked_add(n)
                            .ok_or_else(invalid_ledger)?,
                    );
                }
                continue;
            }
            match (candidates.into_iter().next(), cost) {
                (Some(t), Some(n)) => {
                    let prev = costs.known.entry(t).or_default();
                    *prev = prev.checked_add(n).ok_or_else(invalid_ledger)?;
                }
                (Some(t), None) => {
                    costs.uncertain.insert(t);
                }
                (None, Some(n)) => {
                    costs.untagged = Some(
                        costs
                            .untagged
                            .unwrap_or(0)
                            .checked_add(n)
                            .ok_or_else(invalid_ledger)?,
                    );
                }
                (None, None) => {
                    costs.untagged_unknown = true;
                }
            }
        }
        Ok(costs.resolved(&turns))
    }

    /// Release only the unused *new* reservation after a failed resume CAS.
    /// Older turns may already have incurred charges.
    pub(super) fn release_unstarted_budget_turn(
        &mut self,
        dispatch_id: &str,
        turn_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        // Capture precisely which scopes gain capacity; clearing only the
        // releasing task's block leaves other waiting tasks asleep forever.
        let scopes: Vec<String> = self
            .conn
            .prepare(
                "SELECT scope_key FROM budget_reservations
             WHERE dispatch_id=?1 AND turn_id=?2 AND state='reserved'",
            )
            .and_then(|mut stmt| {
                stmt.query_map(params![dispatch_id, turn_id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .map_err(|e| store_err("read unstarted budget scopes", e))?;
        self.conn
            .execute_batch("SAVEPOINT release_unstarted_budget")
            .map_err(|e| store_err("begin unstarted release", e))?;
        let result = (|| {
            for scope in scopes {
                self.settle_budget_turn(&scope, dispatch_id, turn_id, 0, "cancelled", now)?;
            }
            Ok(())
        })();
        self.conn
            .execute_batch(if result.is_ok() {
                "RELEASE release_unstarted_budget"
            } else {
                "ROLLBACK TO release_unstarted_budget; RELEASE release_unstarted_budget"
            })
            .map_err(|e| store_err("finish unstarted release", e))?;
        result
    }

    pub fn settle_dispatch_budgets(
        &mut self,
        dispatch_id: &str,
        outcome: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let mut stmt=self.conn.prepare(
            "SELECT scope_key,turn_id,state FROM budget_reservations WHERE dispatch_id=?1 AND state IN ('reserved','unknown')"
        ).map_err(|e|store_err("list dispatch budget turns",e))?;
        let rows: Vec<(String, String, String)> = stmt
            .query_map([dispatch_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| store_err("query dispatch budget turns", e))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| store_err("decode dispatch budget turns", e))?;
        drop(stmt);
        if rows.is_empty() {
            return Ok(());
        }
        let costs = self.compute_dispatch_turn_costs(dispatch_id)?;
        let submitted: Option<String> = self
            .conn
            .query_row(
                "SELECT submission FROM dispatches WHERE id=?1",
                [dispatch_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup budget submission", e))?;
        // Missing usage is unknown after submission, not the reservation or zero.
        // A proven unsubmitted attempt can release its unused reservation.
        for (scope, turn, state) in rows {
            let (actual, next) = match outcome {
                "unknown" => (costs.floor(&turn), "unknown"),
                "settled" | "cancelled" => match costs.cost(&turn) {
                    Some(n) => (n, "settled"),
                    None if outcome == "cancelled"
                        && state == "reserved"
                        && submitted.as_deref().is_none_or(|s| s == "prepared")
                        && !costs.uncertain.contains(&turn)
                        && costs.untagged.is_none() =>
                    {
                        (0, "cancelled")
                    }
                    None => (costs.floor(&turn), "unknown"),
                },
                _ => return Err(invalid_ledger()),
            };
            self.settle_budget_turn(&scope, dispatch_id, &turn, actual, next, now)?;
        }
        Ok(())
    }

    /// Late usage corrections may settle a known turn or restore an unknown
    /// reservation without erasing a previously observed cost floor.
    pub fn reconcile_dispatch_budgets_from_ledger(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let state: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM dispatches WHERE id=?1",
                [dispatch_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("lookup dispatch for budget reconcile", e))?;
        if state.as_deref() != Some("settled")
            && !(state.as_deref() == Some("fenced") && self.has_fenced_exit_proof(dispatch_id)?)
        {
            return Ok(());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT scope_key,turn_id,state,reserved_nano,settled_nano FROM budget_reservations
             WHERE dispatch_id=?1 AND state IN ('settled','unknown','released')",
            )
            .map_err(|e| store_err("list settled budget turns", e))?;
        let rows: Vec<(String, String, String, String, Option<String>)> = stmt
            .query_map([dispatch_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(|e| store_err("query settled budget turns", e))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| store_err("decode settled budget turns", e))?;
        drop(stmt);
        if rows.is_empty() {
            return Ok(());
        }
        let costs = self.compute_dispatch_turn_costs(dispatch_id)?;
        for (scope, turn, state, reserved, previous) in rows {
            let (next, actual, floor) = if let Some(n) = costs.cost(&turn) {
                ("settled", Some(n.to_string()), reserved)
            } else {
                if state == "released" && !costs.uncertain.contains(&turn) {
                    continue;
                }
                let previous = previous
                    .as_deref()
                    .map(parse_nano)
                    .transpose()?
                    .unwrap_or(0);
                (
                    "unknown",
                    None,
                    parse_nano(&reserved)?
                        .max(previous)
                        .max(costs.floor(&turn))
                        .to_string(),
                )
            };
            self.conn.execute(
                "UPDATE budget_reservations SET state=?4,settled_nano=?5,reserved_nano=?6,updated_at_ms=?7
                 WHERE scope_key=?1 AND dispatch_id=?2 AND turn_id=?3",
                params![scope,dispatch_id,turn,next,actual,floor,now],
            ).map_err(|e|store_err("reconcile budget turn",e))?;
            if next == "settled" {
                self.conn
                    .execute("DELETE FROM budget_blocks WHERE scope_key=?1", [scope])
                    .map_err(|e| store_err("wake reconciled budget", e))?;
            }
        }
        Ok(())
    }
}
