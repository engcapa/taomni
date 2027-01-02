//! Reservation-to-native-turn linking, exact per-turn budget settlement, and late-correction
//! reconciliation against the canonical usage ledger (split from `budget_store.rs`, R4-09).

use super::budget_store::{invalid_ledger, parse_nano};
use super::contract::{ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
#[path = "budget_usage_reference.rs"]
mod usage_reference;
use rusqlite::{OptionalExtension, params};

use std::collections::{BTreeSet, HashMap, HashSet};

#[path = "budget_charge_review.rs"]
mod charge_review;
#[path = "budget_model_hold.rs"]
mod model_hold;
#[path = "budget_model_meter.rs"]
mod model_meter;
#[path = "budget_response_prices.rs"]
mod response_prices;

#[derive(Default)]
struct TurnCosts {
    known: HashMap<String, u128>,
    uses_initial_responses: bool,
    // A final amount without corroborating exit or attribution can raise
    // the hold. It cannot independently settle a turn or release capacity.
    invoice_floor: HashMap<String, u128>,
    // An attributed, provider-reported partial charge cannot exceed a
    // verified final turn total. Estimates are not invoice contradictions.
    reported: HashMap<String, u128>,
    invalid_reported: HashSet<String>,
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
    fn resolved(mut self, turns: &BTreeSet<String>, fenced: bool) -> Self {
        if fenced {
            // No inference that the single remaining reservation absorbed
            // unlinked usage: a fenced actor may have generated other requests.
            if self.untagged_unknown || self.untagged.is_some() {
                self.uncertain.extend(turns.iter().cloned());
            }
            return self;
        }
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
        let usage = if self.uncertain.contains(turn) {
            known.saturating_add(self.untagged.unwrap_or(0))
        } else {
            known
        };
        usage.max(self.invoice_floor.get(turn).copied().unwrap_or(0))
    }
}

/// Only a trusted provider reconciliation path may construct this fact.
/// It states the full turn total, not one request's reported cost. There is
/// deliberately no wire command or synthetic fallback to manufacture it.
pub(super) struct VerifiedFencedTurnCost<'a> {
    pub dispatch: &'a str,
    pub reservation_turn: &'a str,
    pub provider: &'a str,
    pub native_session: &'a str,
    pub native_turn: &'a str,
    pub receipt_id: &'a str,
    pub revision: i64,
    pub amount_nano: u128,
}

fn final_receipt_conflict() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.usageAttributionMismatch",
    )
}

impl OrchestrationStore {
    #[cfg(test)]
    /// Exercise the legacy direct evidence path with a single atomic invoice.
    pub(super) fn record_verified_fenced_turn_cost(
        &mut self,
        proof: &VerifiedFencedTurnCost<'_>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.record_verified_fenced_turn_cost(proof, now));
        }
        self.bind_verified_fenced_turn_cost(proof, now)?;
        self.reconcile_dispatch_budgets_from_ledger(proof.dispatch, now)
    }

    /// Internal receipt boundary for a provider's verified final turn total.
    /// Exit and cost evidence are independent and may arrive in either order.
    /// Require a containing transaction. Its owner reconciles all affected
    /// dispatches once, after the complete set of signed revisions is bound.
    pub(super) fn bind_verified_fenced_turn_cost(
        &mut self,
        proof: &VerifiedFencedTurnCost<'_>,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if self.conn.is_autocommit()
            || proof.revision <= 0
            || now < 0
            || [
                proof.dispatch,
                proof.reservation_turn,
                proof.provider,
                proof.native_session,
                proof.native_turn,
                proof.receipt_id,
            ]
            .iter()
            .any(|value| value.trim().is_empty() || value.len() > 1024)
        {
            return Err(final_receipt_conflict());
        }
        let bound: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN sessions s ON s.dispatch_id=d.id
             WHERE d.id=?1 AND (d.state='fenced' OR (d.state='settled' AND EXISTS(
                 SELECT 1 FROM billing_turn_statements b WHERE b.dispatch_id=d.id AND b.reservation_turn_id=?2)))
               AND s.provider=?3 AND s.native_session_ref=?4
               AND EXISTS(SELECT 1 FROM budget_reservations r
                          WHERE r.dispatch_id=d.id AND r.turn_id=?2)
               AND (EXISTS(SELECT 1 FROM reservation_request_links l
                           WHERE l.dispatch_id=d.id AND l.reservation_turn_id=?2 AND l.native_turn_id=?5)
                    OR EXISTS(SELECT 1 FROM reservation_turn_links l
                              WHERE l.dispatch_id=d.id AND l.reservation_turn_id=?2 AND l.native_turn_id=?5))
               AND NOT EXISTS(SELECT 1 FROM reservation_request_links l
                              WHERE l.dispatch_id=d.id AND l.reservation_turn_id!=?2 AND l.native_turn_id=?5)
               AND NOT EXISTS(SELECT 1 FROM reservation_turn_links l
                              WHERE l.dispatch_id=d.id AND l.reservation_turn_id!=?2 AND l.native_turn_id=?5)
               AND NOT EXISTS(SELECT 1 FROM reservation_request_links l
                 WHERE l.dispatch_id=d.id AND l.reservation_turn_id=?2 AND l.native_turn_id!=?5
                   AND (l.native_turn_id!='' OR NOT EXISTS(SELECT 1 FROM reservation_request_links x
                     WHERE x.dispatch_id=l.dispatch_id AND x.reservation_turn_id=l.reservation_turn_id
                       AND x.native_turn_id=?5 AND ((l.provider_request_id!='' AND x.provider_request_id=l.provider_request_id)
                         OR (l.provider_request_id='' AND l.local_turn_id!='' AND x.local_turn_id=l.local_turn_id)))))
               AND NOT EXISTS(SELECT 1 FROM reservation_turn_links l
                 WHERE l.dispatch_id=d.id AND l.reservation_turn_id=?2 AND COALESCE(l.native_turn_id,'')!=?5
                   AND (COALESCE(l.native_turn_id,'')!='' OR NOT EXISTS(SELECT 1 FROM reservation_request_links x
                     WHERE x.dispatch_id=l.dispatch_id AND x.reservation_turn_id=l.reservation_turn_id
                       AND x.native_turn_id=?5 AND l.native_request_id!='' AND x.provider_request_id=l.native_request_id))))",
            params![proof.dispatch,proof.reservation_turn,proof.provider,proof.native_session,proof.native_turn],
            |r|r.get(0),
        ).map_err(|e| store_err("verify final turn cost binding",e))?;
        if !bound {
            return Err(final_receipt_conflict());
        }
        let previous: Option<(String,String,String,String,i64,String)> = self.conn.query_row(
            "SELECT provider_instance,native_session_ref,native_turn_id,receipt_id,revision,amount_nano
             FROM fenced_turn_final_costs WHERE dispatch_id=?1 AND reservation_turn_id=?2",
            params![proof.dispatch,proof.reservation_turn],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)),
        ).optional().map_err(|e|store_err("read final turn cost",e))?;
        if let Some((provider, session, turn, receipt, revision, amount)) = previous {
            if provider != proof.provider
                || session != proof.native_session
                || turn != proof.native_turn
                || receipt != proof.receipt_id
                || revision > proof.revision
                || (revision == proof.revision && parse_nano(&amount)? != proof.amount_nano)
            {
                return Err(final_receipt_conflict());
            }
            if revision == proof.revision {
                return Ok(());
            }
        }
        self.conn.execute(
            "INSERT INTO fenced_turn_final_costs(dispatch_id,reservation_turn_id,provider_instance,native_session_ref,
             native_turn_id,receipt_id,revision,amount_nano,confirmed_at_ms)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(dispatch_id,reservation_turn_id) DO UPDATE SET revision=excluded.revision,
              amount_nano=excluded.amount_nano,confirmed_at_ms=excluded.confirmed_at_ms",
            params![proof.dispatch,proof.reservation_turn,proof.provider,proof.native_session,proof.native_turn,
                proof.receipt_id,proof.revision,proof.amount_nano.to_string(),now],
        ).map_err(|e|store_err("persist final turn cost",e))?;
        Ok(())
    }

    fn confirmed_turn_cost(
        &self,
        dispatch: &str,
        turn: &str,
        costs: &TurnCosts,
        fenced: bool,
    ) -> Result<Option<u128>, OrchestrationError> {
        if costs.untagged_unknown
            || costs.untagged.is_some()
            || costs.invalid_reported.contains(turn)
            || (fenced && !self.has_fenced_exit_proof(dispatch)?)
        {
            return Ok(None);
        }
        let raw: Option<String> = self.conn.query_row(
            "SELECT f.amount_nano FROM fenced_turn_final_costs f WHERE f.dispatch_id=?1 AND f.reservation_turn_id=?2
            AND EXISTS(SELECT 1 FROM sessions s WHERE s.dispatch_id=f.dispatch_id AND s.provider=f.provider_instance AND s.native_session_ref=f.native_session_ref)
            AND (EXISTS(SELECT 1 FROM reservation_request_links l WHERE l.dispatch_id=f.dispatch_id AND l.reservation_turn_id=f.reservation_turn_id AND l.native_turn_id=f.native_turn_id)
              OR EXISTS(SELECT 1 FROM reservation_turn_links l WHERE l.dispatch_id=f.dispatch_id AND l.reservation_turn_id=f.reservation_turn_id AND l.native_turn_id=f.native_turn_id))
            AND NOT EXISTS(SELECT 1 FROM reservation_request_links l WHERE l.dispatch_id=f.dispatch_id AND l.reservation_turn_id!=f.reservation_turn_id AND l.native_turn_id=f.native_turn_id)
            AND NOT EXISTS(SELECT 1 FROM reservation_turn_links l WHERE l.dispatch_id=f.dispatch_id AND l.reservation_turn_id!=f.reservation_turn_id AND l.native_turn_id=f.native_turn_id)
            AND NOT EXISTS(SELECT 1 FROM reservation_request_links l
              WHERE l.dispatch_id=f.dispatch_id AND l.reservation_turn_id=f.reservation_turn_id AND l.native_turn_id!=f.native_turn_id
                AND (l.native_turn_id!='' OR NOT EXISTS(SELECT 1 FROM reservation_request_links x
                  WHERE x.dispatch_id=l.dispatch_id AND x.reservation_turn_id=l.reservation_turn_id
                    AND x.native_turn_id=f.native_turn_id AND ((l.provider_request_id!='' AND x.provider_request_id=l.provider_request_id)
                      OR (l.provider_request_id='' AND l.local_turn_id!='' AND x.local_turn_id=l.local_turn_id)))))
            AND NOT EXISTS(SELECT 1 FROM reservation_turn_links l
              WHERE l.dispatch_id=f.dispatch_id AND l.reservation_turn_id=f.reservation_turn_id AND COALESCE(l.native_turn_id,'')!=f.native_turn_id
                AND (COALESCE(l.native_turn_id,'')!='' OR NOT EXISTS(SELECT 1 FROM reservation_request_links x
                  WHERE x.dispatch_id=l.dispatch_id AND x.reservation_turn_id=l.reservation_turn_id
                    AND x.native_turn_id=f.native_turn_id AND l.native_request_id!='' AND x.provider_request_id=l.native_request_id)))",
            params![dispatch,turn], |r|r.get(0)
        ).optional().map_err(|e|store_err("read verified final cost",e))?;
        let total = raw.as_deref().map(parse_nano).transpose()?;
        if let Some(n) = total {
            if self.current_bill_matches(
                dispatch,
                turn,
                n,
                costs.reported.get(turn).copied().unwrap_or(0),
            )? {
                return Ok(Some(n));
            }
        }
        Ok(None)
    }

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
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.record_reservation_turn_link(
                    dispatch_id,
                    reservation_turn_id,
                    native_turn_id,
                    request_id,
                    now,
                )
            });
        }
        // Keep all historical native identities, not just the latest pointer.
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
        self.record_reservation_request_link(
            dispatch_id,
            reservation_turn_id,
            None,
            native_turn_id,
            request_id,
            now,
        )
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
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.record_reservation_request_link(
                    dispatch_id,
                    reservation_turn_id,
                    local_turn_id,
                    native_turn_id,
                    provider_request_id,
                    now,
                )
            });
        }
        let changed = self.conn
            .execute(
                "INSERT OR IGNORE INTO reservation_request_links
                 (dispatch_id, reservation_turn_id, local_turn_id, native_turn_id, provider_request_id, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![dispatch_id, reservation_turn_id, lt, nt, rq, now],
            )
            .map_err(|e| store_err("insert reservation request link", e))?;
        if changed != 0 {
            // A late link may contradict this receipt or a peer's earlier match.
            self.reconcile_usage_link(dispatch_id, now)?;
        }
        Ok(())
    }

    fn compute_dispatch_turn_costs(
        &self,
        dispatch_id: &str,
        fenced: bool,
        now: i64,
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
        let mut pending = response_prices::Pending::default();
        let mut known_records = HashMap::new();
        // Do not add a signed statement and its constituent usage together.
        // Restored or revoked evidence can only increase this lower bound.
        let mut bills = self
            .conn
            .prepare(
                "SELECT reservation_turn_id, amount_nano FROM fenced_turn_final_costs
             WHERE dispatch_id=?1",
            )
            .map_err(|e| store_err("prepare pending invoice floors", e))?;
        let amounts = bills
            .query_map([dispatch_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| store_err("query pending invoice floors", e))?;
        for amount in amounts {
            let (turn, raw) = amount.map_err(|e| store_err("decode pending invoice floor", e))?;
            costs.invoice_floor.insert(turn, parse_nano(&raw)?);
        }
        let disputed = Self::disputed_usage_sql();
        let mut stmt = self.conn.prepare(&format!(
            "SELECT turn_id,request_id,reported_cost_nano,estimated_cost_nano,price_quality,usage_quality,pricing_version,observed_at_ms,model,pricing_window_id,
                    input_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,output_tokens,reasoning_tokens,source_kind,{disputed} AS is_disputed,cache_write_basis,messages_tier,messages_speed,messages_thinking_at,record_key
             FROM usage_records u WHERE dispatch_id=?1"
        )).map_err(|e|store_err("read budget usage",e))?;
        let rows = stmt
            .query_map([dispatch_id], |r| {
                Ok((
                    r.get::<_, Option<String>>("turn_id")?,
                    r.get::<_, Option<String>>("request_id")?,
                    r.get::<_, Option<String>>("reported_cost_nano")?,
                    r.get::<_, String>("usage_quality")?,
                    r.get::<_, String>("source_kind")?,
                    r.get::<_, bool>("is_disputed")?,
                    usage_reference::UsageReference::read(r)?,
                    r.get::<_, String>("record_key")?,
                ))
            })
            .map_err(|e| store_err("query budget usage", e))?;
        for row in rows {
            let (turn, request, reported, quality, source, disputed, reference, key) =
                row.map_err(|e| store_err("decode budget usage", e))?;
            let reported_partial = if quality == "confirmed" && source != "realtime_provisional" {
                reported.as_deref().and_then(|n| parse_nano(n).ok())
            } else {
                None
            };
            let invalid_reported = quality == "confirmed"
                && source != "realtime_provisional"
                && reported.is_some()
                && reported_partial.is_none();
            let needs_response = !fenced
                && !disputed
                && quality == "confirmed"
                && source == "codex_jsonl"
                && reported.is_none()
                && reference.awaits_responses();
            let cost = if !matches!(quality.as_str(), "confirmed" | "provisional") {
                None
            } else if let Some(raw) = reported {
                parse_nano(&raw).ok()
            } else {
                reference.confirmed(self, &source)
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
            if disputed {
                if let Some(t) = candidates.first() {
                    costs.uncertain.insert(t.clone());
                    costs.invalid_reported.insert(t.clone());
                } else {
                    costs.untagged_unknown = true;
                }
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
                    if quality == "confirmed"
                        && !disputed
                        && matches!(source.as_str(), "claude_jsonl" | "codex_jsonl")
                    {
                        known_records.insert(key, t.clone());
                    }
                    if let Some(reported) = reported_partial {
                        let floor = costs.reported.entry(t.clone()).or_default();
                        *floor = floor.checked_add(reported).ok_or_else(invalid_ledger)?;
                    }
                    let prev = costs.known.entry(t).or_default();
                    *prev = prev.checked_add(n).ok_or_else(invalid_ledger)?;
                }
                (Some(t), None) if needs_response => pending.defer(t, key, &mut costs),
                (Some(t), None) => {
                    if invalid_reported {
                        costs.invalid_reported.insert(t.clone());
                    }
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
        pending.reconcile(self, dispatch_id, &mut costs, now)?;
        let mut costs = costs.resolved(&turns, fenced);
        // Known earlier usage is only a floor while an original signed-cap
        // request remains unmetered. Do not disturb normal attribution or the
        // existing complete, verified signed statement reconciliation path.
        costs
            .uncertain
            .extend(self.unresolved_signed_model_turns(dispatch_id, &known_records)?);
        Ok(costs)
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
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.settle_dispatch_budgets(dispatch_id, outcome, now));
        }
        let mut touched = BTreeSet::new();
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
        let dispatch: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT submission,state FROM dispatches WHERE id=?1",
                [dispatch_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| store_err("lookup budget submission", e))?;
        let fenced = dispatch.as_ref().is_some_and(|d| d.1 == "fenced");
        let submitted = dispatch.as_ref().map(|d| d.0.as_str());
        let costs = self.compute_dispatch_turn_costs(dispatch_id, fenced, now)?;
        // Missing usage is unknown after submission, not the reservation or zero.
        // A proven unsubmitted attempt can release its unused reservation.
        for (scope, turn, state) in rows {
            let known = self.current_turn_cost(dispatch_id, &turn, &costs, fenced)?;
            let (actual, next) = match outcome {
                "unknown" => (costs.floor(&turn), "unknown"),
                "settled" | "cancelled" => match known {
                    Some(n) => (n, "settled"),
                    None if outcome == "cancelled"
                        && !fenced
                        && state == "reserved"
                        && !costs.invoice_floor.contains_key(&turn)
                        && submitted.is_none_or(|s| s == "prepared")
                        && !costs.uncertain.contains(&turn)
                        && costs.untagged.is_none() =>
                    {
                        (0, "cancelled")
                    }
                    None => (costs.floor(&turn), "unknown"),
                },
                _ => return Err(invalid_ledger()),
            };
            self.apply_budget_turn(&scope, dispatch_id, &turn, actual, next, now)?;
            touched.insert(scope);
        }
        for scope in touched {
            self.check_budget_warning(&scope, now)?;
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
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.reconcile_dispatch_budgets_from_ledger(dispatch_id, now));
        }
        self.reconcile_dispatch_batch([dispatch_id], now)
            .map(|_| ())
    }

    pub(super) fn reconcile_dispatch_batch<'a>(
        &mut self,
        dispatches: impl IntoIterator<Item = &'a str>,
        now: i64,
    ) -> Result<BTreeSet<String>, OrchestrationError> {
        if self.conn.is_autocommit() {
            return Err(invalid_ledger());
        }
        let mut touched = BTreeSet::new();
        for dispatch in dispatches {
            self.reconcile_budget_rows(dispatch, now, &mut touched)?;
        }
        for scope in &touched {
            self.check_budget_warning(scope, now)?;
        }
        Ok(touched)
    }

    fn reconcile_budget_rows(
        &mut self,
        dispatch_id: &str,
        now: i64,
        touched: &mut BTreeSet<String>,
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
        if !matches!(state.as_deref(), Some("settled" | "fenced")) {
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
        let fenced = state.as_deref() == Some("fenced");
        let costs = self.compute_dispatch_turn_costs(dispatch_id, fenced, now)?;
        for (scope, turn, state, reserved, previous) in rows {
            let known = self.current_turn_cost(dispatch_id, &turn, &costs, fenced)?;
            let (next, actual, floor) = if let Some(n) = known {
                ("settled", Some(n.to_string()), reserved)
            } else {
                if state == "released"
                    && !costs.invoice_floor.contains_key(&turn)
                    && !costs.uncertain.contains(&turn)
                    && (!fenced || !costs.known.contains_key(&turn))
                {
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
            // An unchanged row may be part of an approved opening balance.
            // Preserve its settlement time across later turns on this dispatch.
            self.conn.execute(
                "UPDATE budget_reservations SET state=?4,settled_nano=?5,reserved_nano=?6,updated_at_ms=?7
                 WHERE scope_key=?1 AND dispatch_id=?2 AND turn_id=?3
                   AND (state IS NOT ?4 OR settled_nano IS NOT ?5 OR reserved_nano IS NOT ?6)",
                params![scope,dispatch_id,turn,next,actual,floor,now],
            ).map_err(|e|store_err("reconcile budget turn",e))?;
            if next == "settled" {
                self.conn
                    .execute("DELETE FROM budget_blocks WHERE scope_key=?1", [&scope])
                    .map_err(|e| store_err("wake reconciled budget", e))?;
            }
            touched.insert(scope);
        }
        Ok(())
    }
}
