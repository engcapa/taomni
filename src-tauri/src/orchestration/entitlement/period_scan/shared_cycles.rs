//! A signed subscription has one cumulative allowance per issuer window,
//! even when the personal login changed inside it. Prove every revision
//! against the actual funded turns. Never add one snapshot to another.
use super::{
    Balance, Book, Latest, Lease, OrchestrationService, Result, Statement, amount, changed,
    dispatch, fingerprint, invalid,
};
use crate::orchestration::billing_receipts::entitlement::ledger;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MAX_REVISIONS: i64 = 64;

struct Turn {
    source: [u8; 32],
    issued: i64,
    net: u128,
    covered: u128,
}

type Funding = BTreeMap<i64, Vec<Turn>>;

#[derive(Default)]
pub(super) struct History {
    pending: BTreeMap<String, Funding>,
    rows: Vec<Value>,
    shared: usize,
    revisions: i64,
}

impl History {
    pub(super) fn add(&mut self, bill: &Statement) -> Result<()> {
        let subscription = bill.subscription.as_ref().ok_or_else(invalid)?;
        let turn = Turn {
            source: dispatch(&bill.dispatch_id),
            issued: bill.issued_at_ms,
            net: amount(&bill.total_nano)?,
            covered: amount(&subscription.covered_nano)?,
        };
        self.pending
            .entry(Balance::statement_cycle(bill)?)
            .or_default()
            .entry(bill.identity.generation)
            .or_default()
            .push(turn);
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn complete(&self) -> Result<Periods> {
        // A new approval must not silently authorize an ordinary review.
        if self.shared == 0 || !self.pending.is_empty() {
            return Err(changed());
        }
        Ok(Periods {
            rows: self.rows.clone(),
            shared: self.shared,
            revisions: self.revisions,
        })
    }
}

struct Checkpoint {
    generation: i64,
    source: [u8; 32],
    revision: i64,
    observed: i64,
    issued: i64,
    used: u128,
    remaining: u128,
}

impl Checkpoint {
    fn new(latest: &Balance, b: &Balance, revision: i64, prior: Option<&Self>) -> Result<Self> {
        // The series key alone intentionally does not include the login
        // instance, key, report ID or grant. Check each original here.
        let a = &latest.identity;
        let i = &b.identity;
        if i.issuer != a.issuer
            || i.provider != a.provider
            || i.account != a.account
            || i.instance != a.instance
            || i.key_id != a.key_id
            || b.profile_generation != latest.profile_generation
            || b.report_id != latest.report_id
            || b.plan_id != latest.plan_id
            || b.currency != latest.currency
            || b.cycle_start_ms != latest.cycle_start_ms
            || b.cycle_end_ms != latest.cycle_end_ms
            || b.granted_nano != latest.granted_nano
            || b.revision != revision
            || prior.is_some_and(|p| {
                p.generation > i.generation
                    || p.observed > b.observed_at_ms
                    || p.issued > b.issued_at_ms
            })
        {
            return Err(changed());
        }
        Ok(Self {
            generation: i.generation,
            source: dispatch(&b.dispatch_id),
            revision,
            observed: b.observed_at_ms,
            issued: b.issued_at_ms,
            used: amount(&b.used_nano)?,
            remaining: amount(&b.remaining_nano)?,
        })
    }
}

fn sum(mut values: impl Iterator<Item = u128>) -> Result<u128> {
    values.try_fold(0u128, |a, b| a.checked_add(b).ok_or_else(invalid))
}

// End each generation at its final signed observation, and only then
// compare the next generation against the cumulative amount already proved.
// A corrected turn whose previous version would be needed to explain an
// earlier snapshot is ineligible. A matching final sum alone is insufficient.
fn portions(mut funding: Funding, mut versions: &[Checkpoint]) -> Result<Vec<Value>> {
    if funding.is_empty() {
        // A zero-use bridge still needs the exact funded dispatch witness
        // checked by Book::attest. Never infer a handoff from an empty cycle.
        funding.insert(versions.first().ok_or_else(changed)?.generation, vec![]);
    }
    let mut rows = Vec::new();
    let mut base = 0u128;
    for (generation, turns) in funding {
        let n = versions
            .iter()
            .take_while(|r| r.generation == generation)
            .count();
        if n == 0 {
            return Err(changed());
        }
        let (series, tail) = versions.split_at(n);
        versions = tail;
        for report in series {
            let counted = || turns.iter().filter(|t| t.issued <= report.observed);
            let covered = sum(counted().map(|t| t.covered))?;
            if base.checked_add(covered) != Some(report.used)
                || !turns.is_empty() && !counted().any(|t| t.source == report.source)
            {
                return Err(changed());
            }
        }
        let last = series.last().ok_or_else(changed)?;
        if turns.iter().any(|t| t.issued > last.observed) {
            return Err(changed());
        }
        let net = sum(turns.iter().map(|t| t.net))?;
        let covered = last.used.checked_sub(base).ok_or_else(changed)?;
        // An empty bridge is not a funded generation. Zero-value turns
        // alone cannot establish a second sponsor for a shared allowance.
        if !turns.is_empty() && net == 0 && covered == 0 {
            return Err(changed());
        }
        rows.push(json!({
            "credentialGeneration":generation.to_string(),
            "firstRevision":series[0].revision.to_string(),"revision":last.revision.to_string(),
            "observedAtMs":last.observed,"issuedAtMs":last.issued,
            "turns":turns.len(),"netNano":net.to_string(),"coveredNano":covered.to_string(),
            "usedNano":last.used.to_string(),"remainingNano":last.remaining.to_string()
        }));
        base = last.used;
    }
    if !versions.is_empty() {
        return Err(changed());
    }
    Ok(rows)
}

impl Book {
    pub(super) fn shared_report(
        &mut self,
        owner: &OrchestrationService,
        lease: &Lease,
        report: &Latest,
    ) -> Result<[u8; 32]> {
        let b = &report.balance;
        let cycle = b.cycle();
        let revisions = self.history.as_ref().ok_or_else(changed)?.revisions;
        if !(1..=MAX_REVISIONS - revisions).contains(&b.revision) {
            return Err(changed());
        }
        let mut versions = Vec::new();
        let mut proof = Sha256::new();
        proof.update(b"taomni.subscription.cumulative-versions.v1");
        for revision in 1..=b.revision {
            lease.check(owner)?;
            // Only one historical envelope at a time. No SQLite or Vault
            // guard spans a signature verification or the full series.
            let previous;
            let current = if revision == b.revision {
                report
            } else {
                let raw = {
                    let s = owner.store_guard()?;
                    lease.check(owner)?;
                    ledger::capture_revision(&s, &cycle, revision)?
                };
                lease.check(owner)?;
                let signed = raw.authenticate()?;
                let s = owner.store_guard()?;
                lease.check(owner)?;
                previous = signed.check(&s)?;
                &previous
            };
            let snapshot = Checkpoint::new(b, &current.balance, revision, versions.last())?;
            let first = versions
                .last()
                .is_none_or(|p| p.generation != snapshot.generation);
            let pin = {
                let s = owner.store_guard()?;
                lease.check(owner)?;
                self.attest(&s, &current.balance, first)?
            };
            proof.update(pin);
            proof.update(Sha256::digest(current.raw.as_bytes()));
            versions.push(snapshot);
        }
        let history = self.history.as_mut().ok_or_else(changed)?;
        let charges = history.pending.remove(&cycle).unwrap_or_default();
        let rows = portions(charges, &versions)?;
        history.shared += usize::from(rows.len() > 1);
        history.revisions += b.revision;
        history.rows.push(json!({
            "startMs":b.cycle_start_ms,"endMs":b.cycle_end_ms,"portions":rows
        }));
        Ok(proof.finalize().into())
    }
}

pub(super) struct Periods {
    rows: Vec<Value>,
    shared: usize,
    revisions: i64,
}

impl Periods {
    pub(super) fn extend(&self, prior: &str, logins: &[u8; 32]) -> String {
        hex::encode(fingerprint(&json!([
            "taomni.subscription.account-shared-cycles.v1",
            prior,
            logins,
            self.shared,
            self.revisions,
            self.rows
        ])))
    }

    pub(super) fn bind(
        mut self,
        review: &str,
        choice: &mut Value,
        response: &mut Value,
        audit: &mut Value,
    ) {
        let mut consents = Vec::new();
        let mut digests = Vec::new();
        for period in &mut self.rows {
            let digest = hex::encode(fingerprint(&json!([
                "taomni.subscription.cycle-consent.v1",
                review,
                period
            ])));
            period["review"] = json!(digest);
            digests.push(digest.clone());
            consents.push(json!({"startMs":period["startMs"],"endMs":period["endMs"],
                "review":digest,"confirmed":true}));
        }
        choice["includeSharedCycles"] = json!(true);
        choice["cycleConsents"] = json!(consents);
        response["boundary"]["cycleReviews"] = json!(self.rows);
        response["boundary"]["receipt"]["sharedCycles"] = json!(self.shared);
        response["boundary"]["receipt"]["revisions"] = json!(self.revisions);
        audit["cycleReviews"] = json!(digests);
    }
}

#[cfg(test)]
#[path = "shared_cycles_tests.rs"]
mod tests;
