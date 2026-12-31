//! A local account policy must describe exactly the authenticated turns.
//! The account selector alone does not identify a signing authority or login.
use super::super::{OrchestrationStore, Result, changed, fingerprint, invalid};
use crate::orchestration::{
    billing_admission, billing_identity::Identity, billing_receipts::Statement, budget_scope,
    run_budget,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

// A scheduled occurrence may name the same run budget. Its original
// approval is not an interactive funding target. Keep that separate flow.
pub(super) fn direct(s: &OrchestrationStore, run: &str) -> Result<[u8; 32]> {
    let owner: String = s.conn.query_row(
        "SELECT json_array(r.id,r.project_id,r.lead_agent,r.base_ref,r.created_at,r.policy_version,
                         r.pinned_repo_root,r.pinned_base_commit)
         FROM runs r WHERE r.id=?1 AND r.coordinator_principal='desktop-human'
            AND r.state='active' AND r.settled_at IS NULL
            AND NOT EXISTS(SELECT 1 FROM automation_run_budgets WHERE run_id=r.id)
            AND NOT EXISTS(SELECT 1 FROM automation_billing_pins WHERE run_id=r.id)
            AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.run_id=r.id AND (
                json_extract(t.spec_json,'$.kind') IN ('cron','webhook')
                OR json_type(t.spec_json,'$.triggerId') IS NOT NULL
                OR json_type(t.spec_json,'$.slotSec') IS NOT NULL
                OR json_type(t.spec_json,'$.deliveryId') IS NOT NULL))",
        [run], |r| r.get(0),
    ).map_err(|_| changed())?;
    Ok(fingerprint(&json!(owner)))
}

#[derive(Default)]
pub(in super::super) struct Funding(BTreeMap<String, Contributions>);

pub(super) struct Contributions {
    pub identity: Identity,
    ambiguous: bool,
    pub earliest: i64,
    pub latest: i64,
    pub turns: BTreeMap<(String, String), u128>,
}

impl Funding {
    pub(super) fn multiple(&self) -> bool {
        self.0.len() >= 2
    }

    pub(in super::super) fn add(&mut self, bill: &Statement) -> Result<()> {
        let alias = bill.identity.account_alias(&bill.profile_generation);
        let row = self.0.entry(alias).or_insert_with(|| Contributions {
            identity: bill.identity.clone(),
            ambiguous: false,
            earliest: bill.metered_at_ms,
            latest: bill.metered_at_ms,
            turns: BTreeMap::new(),
        });
        row.ambiguous |= row.identity != bill.identity;
        row.earliest = row.earliest.min(bill.metered_at_ms);
        row.latest = row.latest.max(bill.metered_at_ms);
        // Preserve the signed settlement for each exact pair. Comparing an
        // aggregate cannot detect two adjusted turns with the same sum.
        let (_, usd) = bill.usd_amounts()?;
        if row
            .turns
            .insert(
                (bill.dispatch_id.clone(), bill.reservation_turn_id.clone()),
                usd,
            )
            .is_some()
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn get(&self, alias: &str) -> Result<&Contributions> {
        self.0.get(alias).ok_or_else(changed)
    }

    pub(super) fn ambiguous(&self) -> bool {
        let mut names = BTreeSet::new();
        self.0.values().any(|row| {
            row.ambiguous || !names.insert((&row.identity.provider, &row.identity.account))
        })
    }
}

pub(super) fn held(s: &OrchestrationStore, scope: &str) -> Result<bool> {
    let b = s.query_budget_status(scope)?;
    Ok(b.previous_period_unresolved
        || b.reserved_nano != "0"
        || b.unknown_nano != "0"
        || s.budget_scope_has_unresolved_actor(scope)?)
}

pub(super) struct Source<'a> {
    pub run: &'a str,
    pub scope: &'a str,
    pub reset: i64,
    pub now: i64,
}

impl Contributions {
    fn same_turns(
        &self,
        s: &OrchestrationStore,
        source: &Source<'_>,
        scope: &str,
        reset: i64,
    ) -> Result<bool> {
        if self.latest >= reset
            || s.closed_budget_periods(scope, Some(reset))?
                .last()
                .is_some_and(|t| self.earliest < *t)
        {
            return Ok(false);
        }
        // Every signed source turn was already checked against its terminal
        // USD settlement. A matching total cannot hide a replaced turn.
        let mut q = s
            .conn
            .prepare(
                "SELECT b.dispatch_id,b.turn_id, b.state IN ('settled','released')
              AND src.state IS b.state AND src.settled_nano IS b.settled_nano
             FROM budget_reservations b
             LEFT JOIN budget_reservations src
              ON src.scope_key=?3 AND src.reset_at_ms=?4
              AND src.dispatch_id=b.dispatch_id AND src.turn_id=b.turn_id
             WHERE b.scope_key=?1 AND b.reset_at_ms=?2 AND b.dispatch_id!='__policy__'
             ORDER BY b.dispatch_id,b.turn_id LIMIT ?5",
            )
            .map_err(|_| invalid())?;
        let mut rows = q
            .query(params![
                scope,
                reset,
                source.scope,
                source.reset,
                self.turns.len() as i64 + 1
            ])
            .map_err(|_| invalid())?;
        let mut expected = self.turns.keys();
        while let Some(r) = rows.next().map_err(|_| invalid())? {
            let id: String = r.get(0).map_err(|_| invalid())?;
            let turn: String = r.get(1).map_err(|_| invalid())?;
            let exact: bool = r.get(2).map_err(|_| invalid())?;
            if !exact || expected.next() != Some(&(id, turn)) {
                return Ok(false);
            }
        }
        Ok(expected.next().is_none())
    }

    pub(super) fn policy(
        &self,
        s: &OrchestrationStore,
        source: &Source<'_>,
        alias: &str,
        end: i64,
        row: &Value,
    ) -> Result<(&'static str, Option<Value>)> {
        let account = &self.identity.account;
        let provider = &self.identity.provider;
        let agent = match provider.as_str() {
            "codex" => "Codex",
            "claude-code" => "Claude Code",
            "google-gemini" => "ACP · Gemini",
            "deepseek" => "DeepSeek API",
            _ => return Ok(("ambiguous", None)),
        };
        // Reuse the dispatcher's conservative source/run/environment filter
        // before requiring *one* canonical, exact account selector. Neither a
        // wildcard nor an ambiguous legacy policy is a navigation choice.
        let mut scopes = s
            .matching_budget_scopes(Some(source.run), agent, "local", None)?
            .into_iter()
            .filter(|scope| {
                budget_scope::requires_account_attestation(scope)
                    && billing_admission::applies(scope, account)
            });
        let Some(scope) = scopes.next() else {
            return Ok(("missing", None));
        };
        if scopes.next().is_some() {
            return Ok(("ambiguous", None));
        }
        let Ok((name, selected, original)) =
            super::super::super::account::selection(&scope, source.run)
        else {
            return Ok(("ambiguous", None));
        };
        if name != account || selected != provider {
            return Ok(("ambiguous", None));
        }
        let budget = s.query_budget_status(&scope)?;
        let Some(reset) = budget.reset_at_ms.filter(|r| *r >= original) else {
            return Ok(("mismatch", None));
        };
        if held(s, &scope)? {
            // A signed, already funded turn may predate this restriction.
            // Reconcile only those exact actors for this read. A live hold,
            // a missing receipt or a different account remains frozen.
            let Some(at) =
                super::limits::untouched_at(s, source.run, &self.identity, row, source.now)
            else {
                return Ok(("frozen", None));
            };
            let funded = self
                .turns
                .keys()
                .map(|(dispatch, _)| dispatch.as_str())
                .collect();
            if budget.previous_period_unresolved
                || budget.total_committed_nano != "0"
                || s.unused_limit_has_uncovered_actor(&scope, source.run, at, &funded)?
            {
                return Ok(("frozen", None));
            }
            return Ok((
                if reset > source.now {
                    "running"
                } else {
                    "expiredUnused"
                },
                None,
            ));
        }
        if reset > source.now {
            return Ok(("running", None));
        }
        if super::limits::untouched_at(s, source.run, &self.identity, row, source.now).is_some() {
            return Ok(("expiredUnused", None));
        }
        if !self.same_turns(s, source, &scope, reset)? {
            return Ok(("mismatch", None));
        }
        let review = run_budget::renewal_review(s, &budget)?;
        Ok((
            "eligible",
            Some(
                json!({"scopeKey":scope,"renewalReview":review,"resetAtMs":reset,
            "accountAlias":alias,"provider":provider,"endMs":end}),
            ),
        ))
    }
}
