//! Accounting provenance stays scoped to one local budget. A report can
//! include other runs, so a difference is never a new fee or a refund.
use super::super::super::{issuer_alias, scope_evidence::MAX_ACCOUNTS};
use crate::orchestration::billing_receipts::{
    Statement, amount,
    entitlement::{
        Balance, OrchestrationStore, Result, changed, fingerprint, invalid, ledger::Latest,
    },
};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const WINDOWS: usize = 32;

#[derive(Default)]
pub(super) struct Table {
    accounts: BTreeMap<String, [u8; 32]>,
    windows: BTreeMap<String, Row>,
    reports: BTreeSet<[u8; 32]>,
    receipts: BTreeSet<[u8; 32]>,
    provenance: Sha256,
    earliest: Option<i64>,
    invalid_hold: bool,
}

enum Settlement {
    Held,
    Exact,
    Different,
}

struct Row {
    report: Balance,
    account: String,
    gross: u128,
    discount: u128,
    net: u128,
    through_report: u128,
    after_report: u128,
    turns: usize,
    held: usize,
    unmatched: usize,
    newer: usize,
    after_reset: usize,
}

fn add(total: &mut u128, value: &str) -> Result<()> {
    *total = total.checked_add(amount(value)?).ok_or_else(invalid)?;
    Ok(())
}

impl Row {
    fn accumulate(&mut self, bill: &Statement, reset: i64, settlement: Settlement) -> Result<()> {
        let b = &self.report;
        let credit = bill.subscription.as_ref().ok_or_else(invalid)?;
        if b.identity.issuer != bill.identity.issuer
            || b.identity.provider != bill.identity.provider
            || b.identity.account != bill.identity.account
            || b.profile_generation != bill.profile_generation
            || b.plan_id != credit.plan_id
            || b.currency != bill.currency
            || b.cycle_start_ms != bill.cycle_start_ms
            || b.cycle_end_ms != bill.cycle_end_ms
        {
            return Err(changed());
        }
        self.turns += 1;
        match settlement {
            Settlement::Exact => {}
            Settlement::Held => self.held += 1,
            Settlement::Different => self.unmatched += 1,
        }
        self.after_reset += usize::from(bill.metered_at_ms >= reset);
        add(&mut self.gross, &bill.gross_nano)?;
        add(&mut self.discount, &bill.discount_nano)?;
        add(&mut self.net, &bill.total_nano)?;
        // A late revision supersedes its predecessor. Its full current
        // credit stays separate from the issuer's earlier observation.
        if bill.issued_at_ms > b.observed_at_ms {
            self.newer += 1;
            add(&mut self.after_report, &credit.covered_nano)?;
        } else {
            add(&mut self.through_report, &credit.covered_nano)?;
        }
        Ok(())
    }

    fn view(&self) -> Result<Value> {
        let b = &self.report;
        let used = amount(&b.used_nano)?;
        let relation = match self.through_report.cmp(&used) {
            std::cmp::Ordering::Equal => "equal",
            std::cmp::Ordering::Greater => "scopeHigher",
            std::cmp::Ordering::Less => "reportHigher",
        };
        Ok(json!({
            "provider":b.identity.provider,"issuerAlias":issuer_alias(b),"accountAlias":self.account,
            "planId":b.plan_id,"currency":b.currency,"revision":b.revision.to_string(),
            "startMs":b.cycle_start_ms,"endMs":b.cycle_end_ms,"observedAtMs":b.observed_at_ms,
            "turns":self.turns,"held":self.held,"unmatched":self.unmatched,"newer":self.newer,"afterReset":self.after_reset,
            "grossNano":self.gross.to_string(),"discountNano":self.discount.to_string(),"netNano":self.net.to_string(),
            "throughReportNano":self.through_report.to_string(),"afterReportNano":self.after_report.to_string(),
            "usedNano":b.used_nano,"remainingNano":b.remaining_nano,"grantedNano":b.granted_nano,
            "comparison":relation,"differenceNano":self.through_report.abs_diff(used).to_string(),
        }))
    }
}

impl Table {
    pub fn needs(&self, cycle: &str) -> bool {
        !self.windows.contains_key(cycle)
    }

    fn register(&mut self, report: Latest, now: i64) -> Result<bool> {
        let b = report.balance;
        let i = &b.identity;
        let id = i.account_alias(&b.profile_generation);
        let full = fingerprint(&json!([
            b.profile_generation,
            i.issuer,
            i.provider,
            i.account
        ]));
        if self.windows.len() >= WINDOWS
            || self.accounts.len() >= MAX_ACCOUNTS && !self.accounts.contains_key(&id)
        {
            return Ok(false);
        }
        if b.issued_at_ms > now
            || self.windows.contains_key(&b.cycle())
            || self
                .accounts
                .insert(id.clone(), full)
                .is_some_and(|old| old != full)
            || !self
                .reports
                .insert(Sha256::digest(b.report_id.as_bytes()).into())
        {
            return Err(changed());
        }
        self.provenance
            .update(Sha256::digest(report.raw.as_bytes()));
        self.windows.insert(
            b.cycle(),
            Row {
                report: b,
                account: id,
                gross: 0,
                discount: 0,
                net: 0,
                through_report: 0,
                after_report: 0,
                turns: 0,
                held: 0,
                unmatched: 0,
                newer: 0,
                after_reset: 0,
            },
        );
        Ok(true)
    }

    pub fn record(
        &mut self,
        s: &OrchestrationStore,
        scope: &str,
        reset: i64,
        now: i64,
        bill: &Statement,
        usd: u128,
        report: Option<Latest>,
    ) -> Result<bool> {
        if let Some(report) = report
            && !self.register(report, now)?
        {
            return Ok(false);
        }
        if !self
            .receipts
            .insert(Sha256::digest(bill.receipt_id.as_bytes()).into())
        {
            return Err(changed());
        }
        let (state, settled, held): (String, Option<String>, String) = s
            .conn
            .query_row(
                "SELECT state,settled_nano,reserved_nano FROM budget_reservations
             WHERE scope_key=?1 AND reset_at_ms=?2 AND dispatch_id=?3 AND turn_id=?4",
                params![scope, reset, bill.dispatch_id, bill.reservation_turn_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| changed())?;
        let local = settled.as_deref().map(amount).transpose()?;
        self.earliest = Some(
            self.earliest
                .map_or(bill.metered_at_ms, |time| time.min(bill.metered_at_ms)),
        );
        if matches!(state.as_str(), "reserved" | "unknown") {
            self.invalid_hold |= local.is_some() || !amount(&held).is_ok_and(|n| n > 0);
        }
        let outcome = match state.as_str() {
            "reserved" | "unknown" => Settlement::Held,
            "settled" if local == Some(usd) => Settlement::Exact,
            "released" if usd == 0 && local.unwrap_or(0) == 0 => Settlement::Exact,
            "settled" | "released" => Settlement::Different,
            _ => return Err(changed()),
        };
        self.provenance
            .update(fingerprint(&json!([state, settled, held])));
        self.windows
            .get_mut(&Balance::statement_cycle(bill)?)
            .ok_or_else(changed)?
            .accumulate(bill, reset, outcome)?;
        Ok(true)
    }

    pub fn finish(self, turns: usize, occurrences: Option<usize>) -> Result<(Value, String)> {
        let mut rows: Vec<_> = self.windows.into_values().collect();
        if rows.is_empty()
            || self.receipts.len() != turns
            || rows.iter().map(|r| r.turns).sum::<usize>() != turns
        {
            return Err(changed());
        }
        rows.sort_by(|a, b| {
            (&a.account, &a.report.plan_id, a.report.cycle_start_ms).cmp(&(
                &b.account,
                &b.report.plan_id,
                b.report.cycle_start_ms,
            ))
        });
        if rows.windows(2).any(|pair| {
            let a = &pair[0];
            let b = &pair[1];
            a.account == b.account
                && a.report.plan_id == b.report.plan_id
                && a.report.cycle_end_ms > b.report.cycle_start_ms
        }) {
            return Err(changed());
        }
        let views = rows.iter().map(Row::view).collect::<Result<Vec<_>>>()?;
        Ok((
            json!({"accounts":self.accounts.len(),"occurrences":occurrences,"windows":views}),
            hex::encode(self.provenance.finalize()),
        ))
    }
}

// Only the explicit local rollover reads these anchors. A read-only
// comparison continues to show discrepancies, multiple plans and late bills.
pub(super) struct Origin {
    pub series: String,
    pub currency: String,
    pub first: i64,
    pub billed: BTreeMap<String, i64>,
}

impl Table {
    pub(super) fn origins(
        &self,
        previous: Option<i64>,
        account_mode: bool,
    ) -> Result<(BTreeMap<String, Origin>, usize)> {
        let expected = if account_mode {
            1..=1
        } else {
            2..=MAX_ACCOUNTS
        };
        if !expected.contains(&self.accounts.len())
            || self.invalid_hold
            || self
                .earliest
                .is_none_or(|first| previous.is_some_and(|start| first < start))
        {
            return Err(changed());
        }
        let mut groups = BTreeMap::new();
        let mut held = 0;
        for row in self.windows.values() {
            let b = &row.report;
            if row.newer != 0
                || row.unmatched != 0
                || row.after_reset != 0
                || row.through_report > amount(&b.used_nano)?
            {
                return Err(changed());
            }
            let origin = groups.entry(row.account.clone()).or_insert_with(|| Origin {
                series: b.series(),
                currency: b.currency.clone(),
                first: b.cycle_start_ms,
                billed: BTreeMap::new(),
            });
            if origin.series != b.series()
                || origin.currency != b.currency
                || origin.billed.insert(b.cycle(), b.revision).is_some()
            {
                return Err(changed());
            }
            origin.first = origin.first.min(b.cycle_start_ms);
            held += row.held;
        }
        Ok((groups, held))
    }
}
