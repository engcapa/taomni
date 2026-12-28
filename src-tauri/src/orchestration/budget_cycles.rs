//! Manual closed-period renewal of a stable logical budget scope. No provider
//! reset window or unknown cost is inferred, and no previous row is deleted.
use super::budget_store::{BudgetScopeStatus, POLICY_KEY, add, invalid_ledger, parse_nano};
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeSet;

fn reset_required() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.budgetResetRequired",
    )
}
pub(super) fn history_unresolved() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.budgetPreviousPeriodUnresolved",
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ClosedPeriod {
    pub(super) previous_reset_at_ms: i64,
    next_reset_at_ms: i64,
    previous_limit_nano: String,
    previous_warned_80: bool,
    closing_settled_nano: String,
    closing_late_carry_nano: String,
    closing_reserved_nano: String,
    closing_unknown_nano: String,
    renewed_at_ms: i64,
}

impl OrchestrationStore {
    fn budget_cycle_schema_available(&self) -> Result<bool, OrchestrationError> {
        // A read-only secondary instance may be attached to an older v13
        // writer. It may show conservative cumulative totals, never migrate.
        self.conn
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0))
            .map(|version| version >= 14)
            .map_err(|err| store_err("read budget schema version", err))
    }

    /// Ordinary limit edits cannot change a period boundary, renew an expired
    /// period, or retroactively put existing unperioded reservations into a cycle.
    pub(super) fn validate_budget_policy_update(
        &self,
        scope: &str,
        requested: Option<i64>,
        now: i64,
    ) -> Result<Option<i64>, OrchestrationError> {
        let previous: Option<Option<i64>> = self.conn.query_row(
            "SELECT reset_at_ms FROM budget_reservations WHERE scope_key=?1 AND state='policy' AND dispatch_id='__policy__' AND turn_id='__policy__'", [scope], |r|r.get(0)
        ).optional().map_err(|e|store_err("read existing budget period",e))?;
        if let Some(previous) = previous {
            let previous = self.active_budget_reset(scope, previous)?;
            let requested = if scope.starts_with("acct:") && previous.is_some() {
                requested.or(previous)
            } else {
                super::budget_scope::policy_reset(scope, requested)?
            };
            if previous.is_some_and(|deadline| deadline <= now)
                || previous.zip(requested).is_some_and(|(old, new)| old != new)
            {
                return Err(reset_required());
            }
            if previous.is_none() && requested.is_some() {
                let has_history:bool=self.conn.query_row("SELECT EXISTS(SELECT 1 FROM budget_reservations WHERE scope_key=?1 AND dispatch_id!='__policy__')",[scope],|r|r.get(0)).map_err(|e|store_err("check previous cumulative budget",e))?;
                if has_history {
                    return Err(reset_required());
                }
            }
            Ok(previous.or(requested))
        } else {
            super::budget_scope::policy_reset(scope, requested)
        }
    }

    /// The encoded reset identifies the first period of a composite policy.
    /// Only a contiguous series of human-confirmed renewals can supersede it.
    fn active_budget_reset(
        &self,
        scope: &str,
        stored: Option<i64>,
    ) -> Result<Option<i64>, OrchestrationError> {
        let anchor = super::budget_scope::policy_reset(scope, None)?;
        if let (Some(first), Some(current)) = (anchor, stored) {
            if first != current {
                let history = self.closed_budget_periods(scope, stored)?;
                if history.first() != Some(&first) {
                    return Err(invalid_ledger());
                }
            }
        }
        Ok(stored.or(anchor))
    }

    /// Resolve the actual append-only renewal chain. A missing/malformed
    /// historical period is corruption, not free capacity.
    pub(super) fn closed_budget_periods(
        &self,
        scope: &str,
        active: Option<i64>,
    ) -> Result<BTreeSet<i64>, OrchestrationError> {
        if !self.budget_cycle_schema_available()? {
            return Ok(BTreeSet::new());
        }
        let rows:Vec<(i64,i64)>=self.conn.prepare("SELECT previous_reset_at_ms,next_reset_at_ms FROM budget_cycle_rollovers WHERE scope_key=?1 ORDER BY previous_reset_at_ms")
            .and_then(|mut stmt|stmt.query_map([scope],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<_>>())
            .map_err(|e|store_err("read closed budget periods",e))?;
        let mut closed = BTreeSet::new();
        let mut end = None;
        for (prev, next) in rows {
            if prev <= 0
                || prev >= next
                || end.is_some_and(|last| last != prev)
                || !closed.insert(prev)
            {
                return Err(invalid_ledger());
            }
            end = Some(next);
        }
        if end.is_some() && end != active {
            return Err(invalid_ledger());
        }
        Ok(closed)
    }

    /// Bounded history display shows the immutable amounts at close, separate
    /// from historical actual settlements that can receive later corrections.
    pub(super) fn budget_cycle_history(
        &self,
        scope: &str,
    ) -> Result<Vec<ClosedPeriod>, OrchestrationError> {
        if !self.budget_cycle_schema_available()? {
            return Ok(Vec::new());
        }
        let mut history = self.conn.prepare(
            "SELECT previous_reset_at_ms,next_reset_at_ms,previous_limit_nano,previous_warned_80,
                closing_settled_nano,closing_late_carry_nano,renewed_at_ms
             FROM budget_cycle_rollovers WHERE scope_key=?1 ORDER BY previous_reset_at_ms DESC LIMIT 20",
        ).and_then(|mut stmt| {
            stmt.query_map([scope], |r| Ok(ClosedPeriod {
                previous_reset_at_ms:r.get(0)?,next_reset_at_ms:r.get(1)?,
                previous_limit_nano:r.get(2)?,previous_warned_80:r.get::<_,i64>(3)?!=0,
                closing_settled_nano:r.get(4)?,closing_late_carry_nano:r.get(5)?,renewed_at_ms:r.get(6)?,
                closing_reserved_nano: String::new(), closing_unknown_nano: String::new(),
            }))?.collect::<rusqlite::Result<Vec<_>>>()
        }).map_err(|e| store_err("read budget cycle history",e))?;
        for period in &mut history {
            (period.closing_reserved_nano, period.closing_unknown_nano) =
                self.closing_holds(scope, period.next_reset_at_ms)?;
        }
        Ok(history)
    }

    /// No automatic refund or cross-account substitution. A human can open
    /// the next cycle only after the preceding bounded cycle is settled.
    pub(super) fn renew_budget_policy(
        &mut self,
        principal: &AuthenticatedPrincipal,
        scope: &str,
        expected: i64,
        next: i64,
        limit: u128,
        now: i64,
    ) -> Result<BudgetScopeStatus, OrchestrationError> {
        if scope.starts_with("acct:") {
            return Err(reset_required());
        }
        self.renew_cycle(principal, scope, expected, next, limit, now, None)
    }

    pub(super) fn inherit_composite_cycle(
        &mut self,
        principal: &AuthenticatedPrincipal,
        scope: &str,
        expected: i64,
        next: i64,
        limit: u128,
        now: i64,
    ) -> Result<BudgetScopeStatus, OrchestrationError> {
        if !scope.starts_with("acct:") {
            return Err(reset_required());
        }
        self.renew_cycle(principal, scope, expected, next, limit, now, None)
    }

    pub(super) fn renew_cycle(
        &mut self,
        principal: &AuthenticatedPrincipal,
        scope: &str,
        expected: i64,
        next: i64,
        limit: u128,
        now: i64,
        carry_review: Option<&str>,
    ) -> Result<BudgetScopeStatus, OrchestrationError> {
        if !super::domain_auth::is_desktop_human(principal)
            || principal.channel != "desktop:main"
            || principal.audience != "taomni.orchestration.desktop"
        {
            return Err(OrchestrationError::new(
                ErrorCode::HumanRequired,
                false,
                "orch.error.humanRequired",
            ));
        }
        if self.conn.is_autocommit() {
            return self.atomic(|s| {
                s.renew_cycle(principal, scope, expected, next, limit, now, carry_review)
            });
        }
        let now = self.authorization_now(now);
        if expected <= 0
            || expected > now
            || next <= now
            || next <= expected
            || next > 8_640_000_000_000_000
            || limit == 0
        {
            return Err(reset_required());
        }
        if scope.trim().is_empty() {
            return Err(reset_required());
        }
        self.conn
            .execute_batch("SAVEPOINT budget_cycle_renewal")
            .map_err(|e| store_err("begin budget renewal", e))?;
        let result = (|| {
            // A specific Run may not be reopened by changing a frozen or
            // archived budget. Composite keys use the same persisted Run.
            if let Some(run) = scope
                .split('|')
                .find_map(|part| part.strip_prefix("run:"))
                .filter(|id| *id != "*")
            {
                let state: Option<String> = self
                    .conn
                    .query_row(
                        "SELECT state FROM runs WHERE id=?1 AND (?2=0 OR coordinator_principal=?3)",
                        params![run, scope.starts_with("acct:"), principal.subject],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| store_err("read renewed budget Run", e))?;
                if state.as_deref() != Some("active") {
                    return Err(reset_required());
                }
            }
            if carry_review.is_none() && self.budget_scope_has_unresolved_actor(scope)? {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.budgetActorRecoveryRequired",
                ));
            }
            let old = self.query_budget_status(scope)?;
            if old.reset_at_ms != Some(expected) {
                return Err(reset_required());
            }
            let plan = if let Some(review) = carry_review {
                Some(
                    self.carry_plan(&old)?
                        .filter(|p| p.review == review)
                        .ok_or_else(|| {
                            OrchestrationError::new(
                                ErrorCode::PreviewStale,
                                false,
                                "orch.error.budgetClosingChanged",
                            )
                        })?,
                )
            } else {
                if old.previous_period_unresolved
                    || parse_nano(&old.reserved_nano)? != 0
                    || parse_nano(&old.unknown_nano)? != 0
                {
                    return Err(history_unresolved());
                }
                None
            };
            let closed = self.closed_budget_periods(scope, old.reset_at_ms)?;
            // Legacy ordinary edits could change a boundary after reserving.
            // With no recorded rollover, any mismatched row is ambiguous.
            let rows:Vec<(String,Option<i64>)>=self.conn.prepare("SELECT state,reset_at_ms FROM budget_reservations WHERE scope_key=?1 AND dispatch_id!='__policy__'")
                .and_then(|mut stmt|stmt.query_map([scope],|r|Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<_>>())
                .map_err(|e|store_err("check closed budget period rows",e))?;
            for (state, period) in rows {
                let held = plan.is_some()
                    && period == Some(expected)
                    && matches!(state.as_str(), "reserved" | "unknown");
                if !held && !matches!(state.as_str(), "settled" | "released") {
                    return Err(history_unresolved());
                }
                if period != Some(expected) && !period.is_some_and(|p| closed.contains(&p)) {
                    return Err(invalid_ledger());
                }
            }
            self.conn.execute("INSERT INTO budget_cycle_rollovers(scope_key,previous_reset_at_ms,next_reset_at_ms,previous_limit_nano,previous_warned_80,closing_settled_nano,closing_late_carry_nano,renewed_at_ms,renewed_by) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![scope,expected,next,old.limit_nano,i64::from(old.warned_80),old.settled_nano,old.late_settled_carry_nano,now,principal.subject])
                .map_err(|e|store_err("archive closed budget cycle",e))?;
            if let Some(plan) = &plan {
                plan.record(self, scope, next)?;
            }
            // Snapshot the last human-acknowledged amount for every historical
            // occurrence. Late positive corrections are carried conservatively
            // until the next explicit close; a negative correction never grants
            // free capacity. This replaces accounting baselines, not ledger rows.
            self.conn.execute("INSERT INTO budget_cycle_baselines(scope_key,dispatch_id,turn_id,next_reset_at_ms,accounted_nano)
                SELECT scope_key,dispatch_id,turn_id,?2,CASE WHEN state IN ('reserved','unknown') THEN '0' ELSE settled_nano END
                FROM budget_reservations WHERE scope_key=?1 AND dispatch_id!='__policy__'
                ON CONFLICT(scope_key,dispatch_id,turn_id) DO UPDATE SET next_reset_at_ms=excluded.next_reset_at_ms,accounted_nano=excluded.accounted_nano",
                params![scope,next]).map_err(|e|store_err("snapshot historical budget charges",e))?;
            let changed=self.conn.execute("UPDATE budget_reservations SET limit_nano=?2,reset_at_ms=?3,warned_80=0,updated_at_ms=?4 WHERE scope_key=?1 AND state='policy' AND dispatch_id='__policy__' AND turn_id='__policy__' AND (reset_at_ms=?5 OR (reset_at_ms IS NULL AND ?6=?5))",
                params![scope,limit.to_string(),next,now,expected,super::budget_scope::policy_reset(scope,None)?]).map_err(|e|store_err("activate next budget cycle",e))?;
            if changed != 1 {
                return Err(invalid_ledger());
            }
            self.conn
                .execute("DELETE FROM budget_blocks WHERE scope_key=?1", [scope])
                .map_err(|e| store_err("wake renewed budget", e))?;
            self.append_event(None,scope,1,"budget.renewed",&json!({"scopeKey":scope,"inheritedComposite":scope.starts_with("acct:"),"previousResetAtMs":expected,"resetAtMs":next,"previousLimitNano":old.limit_nano,"closingSettledNano":old.settled_nano,"closingLateCarryNano":old.late_settled_carry_nano,"closingReservedNano":old.reserved_nano,"closingUnknownNano":old.unknown_nano,"limitNano":limit.to_string()}),now)
                .map_err(|e|super::scheduler::store_msg_err(&e))?;
            if plan.is_some() {
                self.check_budget_warning(scope, now)?;
            }
            self.query_budget_status(scope)
        })();
        self.conn
            .execute_batch(if result.is_ok() {
                "RELEASE budget_cycle_renewal"
            } else {
                "ROLLBACK TO budget_cycle_renewal; RELEASE budget_cycle_renewal"
            })
            .map_err(|e| store_err("finish budget renewal", e))?;
        result
    }
}

impl OrchestrationStore {
    /// Compute persistent budget utilization across `settled`, `reserved`, and `unknown` rows.
    pub fn query_budget_status(
        &self,
        scope_key: &str,
    ) -> Result<BudgetScopeStatus, OrchestrationError> {
        let policy: Option<(String, Option<i64>, i64)> = self
            .conn
            .query_row(
                "SELECT limit_nano, reset_at_ms, warned_80 FROM budget_reservations
                 WHERE scope_key = ?1 AND dispatch_id = ?2 AND turn_id = ?2 AND state='policy'",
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
        // Historical composite policies may have recorded the period in the
        // scope key but omitted reset_at_ms. The encoded boundary is binding.
        let reset_at_ms = self.active_budget_reset(scope_key, reset_at_ms)?;
        let limit = parse_nano(&limit_s)?;
        let closed = self.closed_budget_periods(scope_key, reset_at_ms)?;
        let sql = if self.budget_cycle_schema_available()? {
            "SELECT r.state,r.reserved_nano,r.settled_nano,r.reset_at_ms,b.accounted_nano,b.next_reset_at_ms
             FROM budget_reservations r LEFT JOIN budget_cycle_baselines b
             ON b.scope_key=r.scope_key AND b.dispatch_id=r.dispatch_id AND b.turn_id=r.turn_id
             WHERE r.scope_key=?1 AND r.dispatch_id!=?2"
        } else {
            "SELECT state,reserved_nano,settled_nano,reset_at_ms,NULL,NULL FROM budget_reservations
             WHERE scope_key=?1 AND dispatch_id!=?2"
        };
        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| store_err("prepare budget sum", e))?;
        type CostRow = (
            String,
            String,
            Option<String>,
            Option<i64>,
            Option<String>,
            Option<i64>,
        );
        let rows: Vec<CostRow> = stmt
            .query_map(params![scope_key, POLICY_KEY], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(|e| store_err("query budget rows", e))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|e| store_err("decode budget rows", e))?;

        let mut settled = 0u128;
        let mut reserved = 0u128;
        let mut unknown = 0u128;
        let mut historical_settled = 0u128;
        let mut late_carry = 0u128;
        let mut previous_period_unresolved =
            !closed.is_empty() && self.carried_actor_pending(scope_key, reset_at_ms)?;
        for (st, res_s, set_s, row_reset, accounted, baseline_reset) in rows {
            let amount = parse_nano(&res_s)?;
            if !closed.is_empty() && row_reset != reset_at_ms {
                if !row_reset.is_some_and(|period| closed.contains(&period))
                    || baseline_reset != reset_at_ms
                {
                    return Err(invalid_ledger());
                }
                let baseline = parse_nano(accounted.as_deref().ok_or_else(invalid_ledger)?)?;
                match st.as_str() {
                    "settled" => {
                        let actual = parse_nano(set_s.as_deref().ok_or_else(invalid_ledger)?)?;
                        historical_settled = add(historical_settled, actual)?;
                        late_carry = add(late_carry, actual.saturating_sub(baseline))?;
                    }
                    "released" if set_s.as_deref() == Some("0") => {}
                    // A late correction in a closed period is still a hold;
                    // require reconciliation, not an inferred window reset.
                    "reserved" if set_s.is_none() => {
                        reserved = add(reserved, amount)?;
                        previous_period_unresolved = true;
                    }
                    "unknown" if set_s.is_none() => {
                        unknown = add(unknown, amount)?;
                        previous_period_unresolved = true;
                    }
                    _ => return Err(invalid_ledger()),
                }
                continue;
            }
            if accounted.is_some() || baseline_reset.is_some() {
                return Err(invalid_ledger());
            }
            match st.as_str() {
                "settled" => {
                    settled = add(
                        settled,
                        parse_nano(set_s.as_deref().ok_or_else(invalid_ledger)?)?,
                    )?
                }
                "reserved" if set_s.is_none() => reserved = add(reserved, amount)?,
                "unknown" if set_s.is_none() => unknown = add(unknown, amount)?,
                "released" if set_s.as_deref() == Some("0") => {}
                _ => return Err(invalid_ledger()),
            }
        }
        let committed = add(add(add(settled, reserved)?, unknown)?, late_carry)?;
        // Percentage is presentation only. All admission/80% decisions below
        // use exact integer comparisons and checked sums.
        let pct = if limit == 0 {
            100
        } else {
            (committed as f64 / limit as f64 * 100.0).min(u32::MAX as f64) as u32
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
            historical_settled_nano: historical_settled.to_string(),
            late_settled_carry_nano: late_carry.to_string(),
            previous_period_unresolved,
            blocked: committed >= limit || previous_period_unresolved,
            reset_at_ms,
        })
    }
}
