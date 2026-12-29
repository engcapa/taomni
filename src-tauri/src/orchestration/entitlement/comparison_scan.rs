//! Full-period read-only comparison with bounded memory and no partial sum.
//! Read the actual latest report at both ends and recheck the signed turns
//! when another write occurred while the user was inspecting progress.
use super::{
    Balance, COMMAND, OrchestrationService, OrchestrationStore, Result, changed,
    comparison::{Aggregate, Window, window},
    invalid, ledger,
    scan::{Lease, MAX, PAGE, Stamp},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Operation {
    Begin { cycle_ref: String, revision: String },
    Advance { ticket: String, checked: usize },
    Cancel { ticket: String },
}

pub(super) struct Job {
    report: Balance,
    envelope: [u8; 32],
    entries: Window,
    initial: Stamp,
    observed: Stamp,
    total: Aggregate,
}

fn response(status: &str, report: &Balance, turns: usize) -> Value {
    json!({"status":status,"cycleRef":report.cycle(),"revision":report.revision.to_string(),
        "turns":turns,"limit":MAX})
}

impl Job {
    fn start(
        owner: &OrchestrationService,
        lease: &Lease,
        cycle: &str,
        revision: &str,
    ) -> Result<Self> {
        let s = owner.store_guard()?;
        lease.check(owner)?;
        let initial = Stamp::current(&s)?;
        let latest = ledger::latest(&s, cycle)?.ok_or_else(changed)?;
        if latest.balance.revision.to_string() != revision
            || latest.balance.profile_generation != owner.generation()
        {
            return Err(changed());
        }
        let entries = window(&s, &latest.balance)?;
        Ok(Self {
            report: latest.balance,
            envelope: Sha256::digest(latest.raw.as_bytes()).into(),
            entries,
            initial,
            observed: initial,
            total: Aggregate::default(),
        })
    }

    fn response(&self, status: &str, lease: &Lease) -> Value {
        let mut view = response(status, &self.report, self.entries.turns);
        lease.attach(&mut view, self.total.len());
        view
    }

    fn read_back(&self, s: &OrchestrationStore) -> Result<Balance> {
        let current = ledger::latest(s, &self.report.cycle())?.ok_or_else(changed)?;
        let digest: [u8; 32] = Sha256::digest(current.raw.as_bytes()).into();
        if digest != self.envelope
            || current.balance.view() != self.report.view()
            || window(s, &current.balance)? != self.entries
        {
            return Err(changed());
        }
        Ok(current.balance)
    }

    fn advance(&mut self, owner: &OrchestrationService, lease: &Lease) -> Result<()> {
        let size = PAGE.min(self.entries.turns - self.total.len());
        let rows = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            let stamp = Stamp::current(&s)?;
            if stamp.authorities != self.initial.authorities {
                return Err(changed());
            }
            if stamp != self.observed {
                self.read_back(&s)?;
                self.observed = stamp;
            }
            self.total.page(&s, &self.report, size)?
        };
        if rows.len() != size || size == 0 {
            return Err(changed());
        }
        for row in rows {
            lease.check(owner)?;
            let bill = row.verify()?;
            let s = owner.store_guard()?;
            lease.check(owner)?;
            self.total.add(&s, &self.report, row, bill)?;
        }
        Ok(())
    }

    fn finish(self, owner: &OrchestrationService, lease: &Lease) -> Result<Verified> {
        let s = owner.store_guard()?;
        lease.check(owner)?;
        if self.total.len() != self.entries.turns
            || !self.total.page(&s, &self.report, 1)?.is_empty()
        {
            return Err(changed());
        }
        let report = self.read_back(&s)?;
        let version = Stamp::current(&s)?;
        if version.authorities != self.initial.authorities {
            return Err(changed());
        }
        let mut view = self.response("compared", lease);
        let (detail, evidence) = self.total.finish(&report)?;
        view["balance"] = report.view();
        view["detail"] = detail;
        Ok(Verified {
            initial: self.initial,
            version,
            cycle: report.cycle(),
            revision: report.revision.to_string(),
            view,
            evidence,
        })
    }
}

struct Verified {
    initial: Stamp,
    version: Stamp,
    cycle: String,
    revision: String,
    view: Value,
    evidence: [u8; 32],
}

impl Verified {
    fn stable(mut self, owner: &OrchestrationService, lease: &Lease) -> Result<Self> {
        for _ in 0..2 {
            if self.initial == self.version {
                return Ok(self);
            }
            let mut job = Job::start(owner, lease, &self.cycle, &self.revision)?;
            if job.entries.turns > MAX || job.initial.authorities != self.initial.authorities {
                return Err(changed());
            }
            while job.total.len() < job.entries.turns {
                job.advance(owner, lease)?;
            }
            let fresh = job.finish(owner, lease)?;
            if fresh.view != self.view || fresh.evidence != self.evidence {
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

pub(super) fn execute(
    owner: &OrchestrationService,
    epoch: u64,
    request: &Operation,
) -> Result<Value> {
    if owner.data_dir().is_none() {
        return Err(invalid());
    }
    let queue = &owner.period_scans.comparisons;
    let (lease, task) = match request {
        Operation::Begin {
            cycle_ref,
            revision,
        } => {
            let lease = {
                let _guard = owner.authority_guard(COMMAND, epoch)?;
                queue.begin(epoch)?
            };
            let first = Job::start(owner, &lease, cycle_ref, revision).map(Box::new);
            (lease, first)
        }
        Operation::Advance { ticket, checked } => {
            let (lease, mut job) = queue.take(ticket, epoch, |job| job.total.len() == *checked)?;
            let result = job.advance(owner, &lease).map(|_| job);
            (lease, result)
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
        let job = task?;
        lease.check(owner)?;
        if job.entries.turns > MAX {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if !queue.remove(&lease.id, epoch) {
                return Err(changed());
            }
            return Ok(response("limit", &job.report, job.entries.turns));
        }
        if job.total.len() < job.entries.turns {
            let view = job.response("scanning", &lease);
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            queue.publish(&lease, job)?;
            return Ok(view);
        }
        let verified = job.finish(owner, &lease)?.stable(owner, &lease)?;
        let s = owner.store_guard()?;
        lease.check(owner)?;
        if Stamp::current(&s)? != verified.version {
            return Err(changed());
        }
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        if !queue.remove(&lease.id, epoch) {
            return Err(changed());
        }
        Ok(verified.view)
    })();
    if result.is_err() {
        queue.remove(&lease.id, epoch);
    }
    result
}
