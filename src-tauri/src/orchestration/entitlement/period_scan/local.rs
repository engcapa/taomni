//! A manual successor *local budget*, never a joint provider renewal.
//! Each account must document an uninterrupted series through now. Its
//! amounts stay in the original signed window. Nothing is transferred.
use super::super::{Candidate, Step, Work};
use super::{
    Intent, Job, Lease, MAX, OrchestrationService, OrchestrationStore, Result, Stamp, Subject,
    changed, fingerprint, invalid, ledger, now_ms, rows::Origin,
};
use crate::orchestration::billing_receipts::{
    amount,
    entitlement::{LAST_MS, boundary::issuer_alias},
};
use rusqlite::params;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const MAX_REPORTS: usize = 32;

fn present<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration::billing_receipts::entitlement) struct Terms {
    expected_reset_at_ms: i64,
    reset_at_ms: i64,
    limit_nano: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    carry_review: Option<String>,
}

impl Terms {
    pub(in super::super) fn matches(&self, p: &Value) -> bool {
        p["renewExpectedResetAtMs"] == self.expected_reset_at_ms
            && p["resetAtMs"] == self.reset_at_ms
            && p["limitNano"] == self.limit_nano
            && match &self.carry_review {
                Some(review) => p["carryReview"] == *review,
                None => p.get("carryReview").is_none(),
            }
    }

    fn validate(&self, s: &OrchestrationStore, scope: &str, reset: i64) -> Result<()> {
        let budget = s.query_budget_status(scope)?;
        let now = s.authorization_now(now_ms());
        if self.expected_reset_at_ms != reset
            || budget.reset_at_ms != Some(reset)
            || reset > now
            || self.reset_at_ms <= now
            || self.reset_at_ms > LAST_MS
            || amount(&self.limit_nano)? == 0
            || budget.previous_period_unresolved
        {
            return Err(changed());
        }
        if budget.reserved_nano == "0" && budget.unknown_nano == "0" {
            if self.carry_review.is_some() || s.budget_scope_has_unresolved_actor(scope)? {
                return Err(changed());
            }
        } else {
            let plan = s.carry_plan(&budget)?.ok_or_else(changed)?;
            if self.carry_review.as_ref() != Some(&plan.review) {
                return Err(changed());
            }
        }
        Ok(())
    }
}

// Bound the entire report chain, including cycles with no local usage. Only
// identifiers are read here. Each exact latest revision is captured below.
pub(super) fn cycles(s: &OrchestrationStore, origin: &Origin, now: i64) -> Result<Vec<String>> {
    let mut q = s
        .conn
        .prepare(
            "SELECT b.cycle_ref FROM billing_subscription_balances b
         WHERE b.profile_generation=?1 AND b.series_ref=?2
           AND b.cycle_start_ms BETWEEN ?3 AND ?4
           AND NOT EXISTS(SELECT 1 FROM billing_subscription_balances n
             WHERE n.cycle_ref=b.cycle_ref AND n.revision>b.revision)
         ORDER BY b.cycle_start_ms,b.cycle_ref LIMIT ?5",
        )
        .map_err(|_| invalid())?;
    q.query_map(
        params![
            s.generation(),
            origin.series,
            origin.first,
            now,
            MAX_REPORTS as i64 + 1
        ],
        |r| r.get(0),
    )
    .and_then(|rows| rows.collect())
    .map_err(|_| invalid())
}

#[derive(Default)]
struct Reports {
    ids: BTreeSet<[u8; 32]>,
    intervals: Vec<(i64, i64)>,
    asynchronous: bool,
    signatures: Sha256,
    accounts: Vec<Value>,
}

impl Reports {
    fn verify(
        &mut self,
        owner: &OrchestrationService,
        lease: &Lease,
        terms: &Terms,
        alias: &str,
        mut origin: Origin,
        mut runs: Option<&mut super::Ledger>,
    ) -> Result<()> {
        let now = now_ms();
        let refs = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            cycles(&s, &origin, now)?
        };
        if refs.is_empty() || self.ids.len() + refs.len() > MAX_REPORTS {
            return Err(changed());
        }
        let mut reports = Vec::with_capacity(refs.len());
        let mut end = origin.first;
        let mut row = Value::Null;
        for cycle in refs {
            let captured = {
                let s = owner.store_guard()?;
                lease.check(owner)?;
                ledger::capture(&s, &cycle)?.ok_or_else(changed)?
            };
            lease.check(owner)?;
            let issued = captured.authenticate()?;
            let report = {
                let s = owner.store_guard()?;
                lease.check(owner)?;
                let report = issued.check(&s)?;
                if runs.as_deref().and_then(super::Ledger::rotations).is_none()
                    && let Some(expected) = runs.as_deref().and_then(super::Ledger::login)
                {
                    let balance = &report.balance;
                    if crate::orchestration::billing_admission::proof_key(&balance.identity)?
                        != expected
                    {
                        return Err(changed());
                    }
                    let pin = crate::orchestration::billing_identity::reservation_witness(
                        &s,
                        &balance.dispatch_id,
                        &balance.identity,
                        balance.issued_at_ms,
                        expected,
                    )?
                    .ok_or_else(changed)?;
                    self.signatures.update(fingerprint(&pin));
                }
                report
            };
            if let Some(rotations) = runs.as_deref_mut().and_then(super::Ledger::rotations_mut) {
                self.signatures
                    .update(rotations.report(owner, lease, &report)?);
            }
            let b = report.balance;
            if b.series() != origin.series
                || b.currency != origin.currency
                || b.identity.account_alias(&b.profile_generation) != alias
                || b.cycle_start_ms != end
                || b.cycle_start_ms > now
                || b.issued_at_ms > now
                || origin
                    .billed
                    .remove(&cycle)
                    .is_some_and(|r| r != b.revision)
                || !self
                    .ids
                    .insert(Sha256::digest(b.report_id.as_bytes()).into())
            {
                return Err(changed());
            }
            self.signatures
                .update(Sha256::digest(report.raw.as_bytes()));
            let interval = (b.cycle_start_ms, b.cycle_end_ms);
            // Disjoint historical activity alone does not make two otherwise
            // synchronous subscriptions asynchronous.
            self.asynchronous |= self.intervals.iter().any(|&(start, finish)| {
                start < interval.1 && finish > interval.0 && (start, finish) != interval
            });
            self.intervals.push(interval);
            end = b.cycle_end_ms;
            reports.push(json!({
                "revision":b.revision.to_string(),
                "startMs":b.cycle_start_ms,"endMs":b.cycle_end_ms,
                "observedAtMs":b.observed_at_ms,"issuedAtMs":b.issued_at_ms,
                "grantedNano":b.granted_nano,"usedNano":b.used_nano,"remainingNano":b.remaining_nano
            }));
            if row.is_null() {
                row = json!({"accountAlias":alias,"issuerAlias":issuer_alias(&b),
                    "provider":b.identity.provider,"planId":b.plan_id,"currency":b.currency});
            }
        }
        if !origin.billed.is_empty() || end <= now || terms.reset_at_ms > end {
            return Err(changed());
        }
        row["reports"] = json!(reports);
        self.accounts.push(row);
        Ok(())
    }
}

pub(in super::super) struct Scan {
    job: Job,
    terms: Terms,
}

impl Scan {
    pub(in super::super) fn start(
        owner: &OrchestrationService,
        lease: &Lease,
        intent: Intent,
        terms: Terms,
    ) -> Result<Step> {
        let job = Job::start(owner, lease, intent)?;
        {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            terms.validate(&s, &job.intent.scope, job.reset)?;
        }
        let scan = Box::new(Self { job, terms });
        let minimum = if scan.job.intent.account() && !scan.job.intent.shared() {
            1
        } else {
            2
        };
        if !(minimum..=MAX).contains(&scan.job.total) {
            return Ok(Step::Direct(scan.response(if scan.job.total > MAX {
                "limit"
            } else {
                "absent"
            })));
        }
        Ok(Step::Page(Work::Local(scan)))
    }

    fn response(&self, status: &str) -> Value {
        let mut view = self.job.intent.response(status, self.job.total);
        view["localPeriod"] = json!(true);
        view
    }

    pub(in super::super) fn checked(&self) -> usize {
        self.job.checked
    }

    pub(in super::super) fn progress(&self, lease: &Lease) -> Value {
        let mut view = self.response("scanning");
        lease.attach(&mut view, self.checked());
        view
    }

    pub(in super::super) fn advance(
        mut self: Box<Self>,
        owner: &OrchestrationService,
        lease: &Lease,
    ) -> Result<Step> {
        if !self.job.advance(owner, lease)? {
            return Ok(Step::Direct(self.response("absent")));
        }
        if self.checked() < self.job.total {
            return Ok(Step::Page(Work::Local(self)));
        }
        let proposal = self.finish(owner, lease)?.recheck(owner, lease)?;
        Ok(Step::Ready(Box::new(proposal)))
    }

    pub(in super::super) fn rebuild(
        owner: &OrchestrationService,
        lease: &Lease,
        intent: Intent,
        terms: Terms,
    ) -> Result<Candidate> {
        let Step::Page(Work::Local(mut scan)) = Self::start(owner, lease, intent, terms)? else {
            return Err(changed());
        };
        while scan.checked() < scan.job.total {
            if !scan.job.advance(owner, lease)? {
                return Err(changed());
            }
        }
        scan.finish(owner, lease)
    }

    fn finish(self, owner: &OrchestrationService, lease: &Lease) -> Result<Candidate> {
        let mut response = self.response("ready");
        // A corrected invoice in the previous local period must never be
        // included again as a newly billed turn of this period.
        let previous = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            s.closed_budget_periods(&self.job.intent.scope, Some(self.job.reset))?
                .last()
                .copied()
        };
        let account_mode = self.job.intent.account();
        let (origins, held) = self.job.table.origins(previous, account_mode)?;
        if (held > 0) != self.terms.carry_review.is_some() {
            return Err(changed());
        }
        let turns = self.job.total;
        let reset = self.job.reset;
        let mut verified = self.job.finish(owner, lease)?;
        let mut reports = Reports::default();
        for (alias, origin) in origins {
            reports.verify(
                owner,
                lease,
                &self.terms,
                &alias,
                origin,
                verified.runs.as_mut(),
            )?;
        }
        let rotations = verified
            .runs
            .as_ref()
            .and_then(super::Ledger::rotations)
            .map(|book| {
                book.seal(
                    owner,
                    lease,
                    self.terms.reset_at_ms,
                    verified.intent.idle_windows(),
                )
            })
            .transpose()?;
        if !account_mode && !reports.asynchronous {
            return Err(changed());
        }
        let intent = verified.intent;
        let version = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            let stamp = Stamp::current(&s)?;
            if stamp.authorities != verified.initial.authorities
                || intent.context(owner, lease).resolve(&s)?.0 != reset
            {
                return Err(changed());
            }
            self.terms.validate(&s, &intent.scope, reset)?;
            stamp
        };
        lease.attach(&mut response, turns);
        let comparison = &verified.view["comparison"];
        let review = hex::encode(fingerprint(&json!([
            if intent.projects() {
                "taomni.subscription.account-projects.v1"
            } else if intent.shared() {
                "taomni.subscription.account-runs.v1"
            } else if account_mode {
                "taomni.subscription.account-period.v1"
            } else {
                "taomni.subscription.local-period.v1"
            },
            owner.instance_id(),
            owner.generation(),
            lease.epoch,
            lease.id,
            intent.subject,
            intent.scope,
            intent.renewal,
            previous,
            self.terms,
            hex::encode(version.authorities),
            verified.proof,
            comparison,
            hex::encode(reports.signatures.finalize()),
            reports.accounts,
        ])));
        let review = rotations
            .as_ref()
            .map_or_else(|| review.clone(), |chain| chain.extend(&review));
        let mut consents = Vec::new();
        let mut reviews = Vec::new();
        for row in &mut reports.accounts {
            let digest = hex::encode(fingerprint(&json!([
                "taomni.subscription.local-account.v1",
                review,
                row
            ])));
            row["review"] = json!(digest);
            reviews.push(digest.clone());
            consents
                .push(json!({"confirmed":true,"accountAlias":row["accountAlias"],"review":digest}));
        }
        let mut choice = json!({"confirmed":true,"review":review,"batch":{"ticket":lease.id,"turns":turns},
            "localPeriod":self.terms,"accountConsents":consents});
        if held > 0 {
            choice["carryConfirmed"] = json!(true);
        }
        match &intent.subject {
            Subject::Run { run_id } => choice["runId"] = json!(run_id),
            Subject::Trigger { trigger } => {
                choice["trigger"] = json!(trigger);
                choice["coverage"] = json!({"occurrences":comparison["occurrences"],"turns":turns});
            }
        }
        let mut receipt = json!({"review":review,"turns":turns,"accounts":consents.len(),
            "reports":reports.ids.len(),"held":held,"resetAtMs":self.terms.reset_at_ms,
            "limitNano":self.terms.limit_nano});
        if account_mode {
            choice["accountScope"] = json!(true);
            receipt["accountScope"] = json!(true);
        }
        response["boundary"] = json!({"review":review,"terms":self.terms,"comparison":comparison,
            "accounts":reports.accounts,"receipt":receipt});
        let mut audit = json!({"scopeSha256":hex::encode(Sha256::digest(intent.scope.as_bytes())),
            "fromMs":reset,"receipt":receipt,"accountReviews":reviews,
            "occurrences":comparison["occurrences"],"renewalReview":intent.renewal,
            "carryReview":self.terms.carry_review});
        if let Some(ledger) = verified.runs {
            ledger.bind(&review, &mut choice, &mut response, &mut audit);
        }
        let rotation =
            rotations.map(|chain| chain.bind(&review, &mut choice, &mut response, &mut audit));
        Ok(Candidate {
            rotation,
            initial: verified.initial,
            version,
            scope: intent,
            choice,
            response,
            reset,
            end: self.terms.reset_at_ms,
            audit: audit.to_string(),
            local: Some(self.terms),
        })
    }
}
