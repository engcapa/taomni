//! Read-only allocation of already signed turns into their own issuer
//! windows. This path has no date proposal, approval state or budget writer.
use super::{
    COMMAND, Intent, Lease, MAX, OrchestrationService, OrchestrationStore, PAGE, Result, Stamp,
    Subject, changed, fingerprint, invalid,
    scope_evidence::{Accumulator, account_projects::Ledger},
    verify::count,
};
use crate::orchestration::{
    billing_receipts::entitlement::{Balance, ledger},
    store::now_ms,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[path = "independent.rs"]
pub(in crate::orchestration::billing_receipts::entitlement) mod independent;
#[path = "local.rs"]
pub(in crate::orchestration::billing_receipts::entitlement) mod local;
#[path = "window_rows.rs"]
mod rows;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(in crate::orchestration::billing_receipts::entitlement) enum Operation {
    Begin {
        target: Subject,
        scope_key: String,
        renewal_review: String,
    },
    Advance {
        ticket: String,
        checked: usize,
    },
    Cancel {
        ticket: String,
    },
}

pub(super) struct Job {
    intent: Intent,
    initial: Stamp,
    cursor: Stamp,
    total: usize,
    checked: usize,
    reset: i64,
    origin: Accumulator,
    table: rows::Table,
}

impl Job {
    fn start(owner: &OrchestrationService, lease: &Lease, intent: Intent) -> Result<Self> {
        if !intent.account()
            && let Subject::Run { run_id } = &intent.subject
            && intent.scope != format!("run:{run_id}")
        {
            return Err(invalid());
        }
        let s = owner.store_guard()?;
        lease.check(owner)?;
        let initial = Stamp::current(&s)?;
        let context = intent.context(owner, lease);
        let (reset, selected) = context.resolve(&s)?;
        if intent.account() {
            let (name, provider, original) = intent.account_policy()?;
            if selected != Some((name, provider)) || original > reset {
                return Err(invalid());
            }
        } else if selected.is_some() || intent.separate {
            return Err(invalid());
        }
        let origin = if intent.shared() {
            let Subject::Run { run_id } = &intent.subject else {
                return Err(invalid());
            };
            let rotations = intent
                .rotations()
                .then(|| super::rotation::Book::new(intent.shared_cycles()));
            Accumulator::for_account_runs(&s, run_id, intent.projects(), rotations)?
        } else {
            Accumulator::start(&s, context.target, &intent.scope)?
        };
        let total = count(&s, &intent.scope, reset)?;
        Ok(Self {
            intent,
            initial,
            cursor: initial,
            total,
            checked: 0,
            reset,
            origin,
            table: rows::Table::default(),
        })
    }

    fn response(&self, status: &str, lease: Option<&Lease>) -> Value {
        let mut view = self.intent.response(status, self.total);
        view["resetAtMs"] = json!(self.reset);
        if let Some(lease) = lease {
            lease.attach(&mut view, self.checked);
        }
        view
    }

    fn check(
        &self,
        owner: &OrchestrationService,
        lease: &Lease,
        s: &OrchestrationStore,
        stamp: Stamp,
    ) -> Result<()> {
        if stamp.authorities != self.initial.authorities
            || self.intent.context(owner, lease).resolve(s)?.0 != self.reset
            || count(s, &self.intent.scope, self.reset)? != self.total
        {
            return Err(changed());
        }
        Ok(())
    }

    fn advance(&mut self, owner: &OrchestrationService, lease: &Lease) -> Result<bool> {
        self.advance_tracked(owner, lease, None)
    }

    fn advance_tracked(
        &mut self,
        owner: &OrchestrationService,
        lease: &Lease,
        mut funding: Option<&mut independent::Funding>,
    ) -> Result<bool> {
        let size = PAGE.min(self.total - self.checked);
        let rows = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            let stamp = Stamp::current(&s)?;
            if stamp != self.cursor {
                self.check(owner, lease, &s, stamp)?;
                self.cursor = stamp;
            }
            self.origin.page(&s, &self.intent.scope, self.reset, size)?
        };
        if size == 0 || rows.len() != size {
            return Err(changed());
        }
        for row in rows {
            lease.check(owner)?;
            if row.missing() {
                return Ok(false);
            }
            let bill = row.verify()?;
            if bill.subscription.is_none() || !self.intent.covers(&bill)? {
                return Ok(false);
            }
            let cycle = Balance::statement_cycle(&bill)?;
            let (net, captured) = {
                let s = owner.store_guard()?;
                lease.check(owner)?;
                let Some(net) =
                    self.origin
                        .track_window(&s, &self.intent.scope, now_ms(), row, &bill)?
                else {
                    return Ok(false);
                };
                let captured = if self.table.needs(&cycle) {
                    let Some(report) = ledger::capture(&s, &cycle)? else {
                        return Ok(false);
                    };
                    Some(report)
                } else {
                    None
                };
                (net, captured)
            };
            // Consume the exact signed report for the invoice's issuer,
            // provider, account, plan and start, even across a login change.
            // Both signatures are verified outside the writer and Vault gates.
            lease.check(owner)?;
            let issued = captured.map(|item| item.authenticate()).transpose()?;
            let s = owner.store_guard()?;
            lease.check(owner)?;
            let report = issued.map(|item| item.check(&s)).transpose()?;
            if !self.table.record(
                &s,
                &self.intent.scope,
                self.reset,
                now_ms(),
                &bill,
                net,
                report,
            )? {
                return Ok(false);
            }
            if let Some(funds) = funding.as_deref_mut() {
                funds.add(&bill)?;
            }
            self.checked += 1;
        }
        Ok(true)
    }

    fn finish(self, owner: &OrchestrationService, lease: &Lease) -> Result<Verified> {
        let version = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            let version = Stamp::current(&s)?;
            self.check(owner, lease, &s, version)?;
            if self.checked != self.total
                || !self
                    .origin
                    .page(&s, &self.intent.scope, self.reset, 1)?
                    .is_empty()
            {
                return Err(changed());
            }
            version
        };
        let mut view = self.response("compared", Some(lease));
        let (turns, occurrences, runs) = self.origin.window_proof()?;
        if runs.is_some() != self.intent.shared()
            || runs.as_ref().and_then(Ledger::login).is_some() != self.intent.projects()
            || runs.as_ref().and_then(Ledger::rotations).is_some() != self.intent.rotations()
            || runs
                .as_ref()
                .and_then(Ledger::rotations)
                .is_some_and(|book| book.shared_cycles())
                != self.intent.shared_cycles()
        {
            return Err(changed());
        }
        let (comparison, reports) = self.table.finish(self.total, occurrences)?;
        view["comparison"] = comparison;
        Ok(Verified {
            initial: self.initial,
            version,
            intent: self.intent,
            view,
            proof: if let Some(values) = &runs {
                values.proof(&turns, &reports)
            } else {
                fingerprint(&json!(["taomni.period-windows.v1", turns, reports]))
            },
            runs,
        })
    }
}

struct Verified {
    initial: Stamp,
    version: Stamp,
    intent: Intent,
    view: Value,
    proof: [u8; 32],
    runs: Option<Ledger>,
}

impl Verified {
    fn stable(mut self, owner: &OrchestrationService, lease: &Lease) -> Result<Self> {
        // Recheck the actual documents after unrelated writer activity.
        // A different signed correction can have exactly the same totals.
        for _ in 0..2 {
            if self.initial == self.version {
                return Ok(self);
            }
            let mut job = Job::start(owner, lease, self.intent.clone())?;
            if !(1..=MAX).contains(&job.total)
                || job.initial.authorities != self.initial.authorities
            {
                return Err(changed());
            }
            while job.checked < job.total {
                if !job.advance(owner, lease)? {
                    return Err(changed());
                }
            }
            let fresh = job.finish(owner, lease)?;
            if fresh.view != self.view || fresh.proof != self.proof {
                return Err(changed());
            }
            self = fresh;
        }
        if self.initial != self.version {
            return Err(changed());
        }
        Ok(self)
    }
}

pub(in crate::orchestration::billing_receipts::entitlement) fn execute(
    owner: &OrchestrationService,
    epoch: u64,
    operation: &Operation,
) -> Result<Value> {
    if owner.data_dir().is_none() {
        return Err(invalid());
    }
    let queue = &owner.period_scans.windows;
    let (lease, current) = match operation {
        Operation::Begin {
            target,
            scope_key,
            renewal_review,
        } => {
            let lease = {
                let _guard = owner.authority_guard(COMMAND, epoch)?;
                queue.begin(epoch)?
            };
            let input = Intent {
                account_mode: super::AccountMode::Unbound,
                subject: target.clone(),
                scope: scope_key.clone(),
                renewal: renewal_review.clone(),
                separate: false,
            };
            let start = Job::start(owner, &lease, input).map(|job| (Box::new(job), true));
            (lease, start)
        }
        Operation::Advance { ticket, checked } => {
            let (lease, mut job) = queue.take(ticket, epoch, |job| job.checked == *checked)?;
            let next = job.advance(owner, &lease).map(|available| (job, available));
            (lease, next)
        }
        Operation::Cancel { ticket } => {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if !queue.remove(ticket, epoch) {
                return Err(changed());
            }
            return Ok(json!({"status":"cancelled","ticket":ticket}));
        }
    };
    let result = (|| {
        let (job, available) = current?;
        lease.check(owner)?;
        if !available || job.total == 0 || job.total > MAX {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if !queue.remove(&lease.id, epoch) {
                return Err(changed());
            }
            return Ok(job.response(if job.total > MAX { "limit" } else { "absent" }, None));
        }
        if job.checked < job.total {
            let view = job.response("scanning", Some(&lease));
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            queue.publish(&lease, job)?;
            return Ok(view);
        }
        let verified = job.finish(owner, &lease)?.stable(owner, &lease)?;
        let s = owner.store_guard()?;
        lease.check(owner)?;
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        if Stamp::current(&s)? != verified.version || !queue.remove(&lease.id, epoch) {
            return Err(changed());
        }
        Ok(verified.view)
    })();
    if result.is_err() {
        queue.remove(&lease.id, epoch);
    }
    result
}
