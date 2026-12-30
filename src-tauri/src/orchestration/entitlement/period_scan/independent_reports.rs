//! Include accepted, signed zero-local-usage cycles. A missing interval is
//! evidence of a gap, never a zero charge or an assumed subscription end.
use super::{
    super::{
        Job, Lease, OrchestrationService, Result, Stamp, Subject, changed, fingerprint, invalid,
        ledger, local, now_ms, rows::Origin,
    },
    Funding,
    funding::{self, Source},
};
use crate::orchestration::{
    billing_admission, billing_identity, billing_receipts::entitlement::boundary::issuer_alias,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Reports {
    ids: BTreeSet<[u8; 32]>,
    signatures: Sha256,
    gap: bool,
    ambiguous: bool,
    ended: bool,
    earliest_live: Option<i64>,
}

struct Line {
    alias: String,
    end: i64,
    row: Value,
}

impl Reports {
    fn verify(
        &mut self,
        owner: &OrchestrationService,
        lease: &Lease,
        now: i64,
        alias: String,
        mut origin: Origin,
        funds: &Funding,
    ) -> Result<Line> {
        let refs = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            local::cycles(&s, &origin, now)?
        };
        if refs.is_empty() || self.ids.len() + refs.len() > 32 {
            return Err(changed());
        }
        let identity = &funds.get(&alias)?.identity;
        let mut end = origin.first;
        let mut reports = Vec::with_capacity(refs.len());
        let mut row = Value::Null;
        let mut gap = false;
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
                let b = &report.balance;
                let key = billing_admission::proof_key(&b.identity)?;
                let pin = billing_identity::reservation_witness(
                    &s,
                    &b.dispatch_id,
                    &b.identity,
                    b.issued_at_ms,
                    &key,
                )?;
                self.ambiguous |= b.identity != *identity || pin.is_none();
                self.signatures.update(fingerprint(&json!(pin)));
                report
            };
            let b = report.balance;
            if b.series() != origin.series
                || b.currency != origin.currency
                || b.identity.account_alias(&b.profile_generation) != alias
                || b.cycle_start_ms < end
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
            gap |= end < b.cycle_start_ms;
            end = b.cycle_end_ms;
            reports.push(json!({"revision":b.revision.to_string(),
                "startMs":b.cycle_start_ms,"endMs":end,"observedAtMs":b.observed_at_ms,
                "issuedAtMs":b.issued_at_ms,"grantedNano":b.granted_nano,
                "usedNano":b.used_nano,"remainingNano":b.remaining_nano}));
            if row.is_null() {
                row = json!({"accountAlias":alias,"issuerAlias":issuer_alias(&b),
                    "provider":b.identity.provider,"planId":b.plan_id,"currency":b.currency});
            }
        }
        if !origin.billed.is_empty() {
            return Err(changed());
        }
        if end <= now {
            self.ended = true;
        } else {
            self.earliest_live = Some(self.earliest_live.map_or(end, |t| t.min(end)));
        }
        self.gap |= gap;
        row["reports"] = json!(reports);
        row["gap"] = json!(gap);
        row["current"] = json!(end > now);
        Ok(Line { alias, end, row })
    }
}

pub(super) struct Snapshot {
    pub funds: Funding,
    pub identities: BTreeMap<String, billing_identity::Identity>,
    pub proof: [u8; 32],
    pub routes: BTreeMap<String, Value>,
    pub view: Value,
    pub initial: Stamp,
    pub version: Stamp,
    pub live: Option<i64>,
}

impl Snapshot {
    pub(super) fn capture(
        job: Job,
        funds: Funding,
        direct: [u8; 32],
        owner: &OrchestrationService,
        lease: &Lease,
        predecessor: Option<&str>,
    ) -> Result<Self> {
        let previous = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            s.closed_budget_periods(&job.intent.scope, Some(job.reset))?
                .last()
                .copied()
        };
        let (origins, holds) = job.table.origins(previous, predecessor.is_some())?;
        let reset = job.reset;
        let verified = job.finish(owner, lease)?;
        let Subject::Run { run_id } = &verified.intent.subject else {
            return Err(invalid());
        };
        let now = now_ms();
        let scope = &verified.intent.scope;
        let source = Source {
            run: run_id,
            scope,
            reset,
            now,
        };
        let mut reports = Reports {
            ambiguous: funds.ambiguous(),
            ..Reports::default()
        };
        let mut lines = Vec::with_capacity(origins.len());
        for (alias, origin) in origins {
            lines.push(reports.verify(owner, lease, now, alias, origin, &funds)?);
        }
        let mut identities = BTreeMap::new();
        let mut routes = BTreeMap::new();
        let mut accounts = Vec::with_capacity(lines.len());
        let mut earlier = None;
        let (frozen, version) = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            let frozen = holds != 0 || funding::held(&s, scope)?;
            for Line {
                alias,
                end,
                mut row,
            } in lines
            {
                identities.insert(alias.clone(), funds.get(&alias)?.identity.clone());
                let state = if end <= now {
                    "ended"
                } else if reports.gap {
                    "gap"
                } else if reports.ambiguous {
                    "ambiguous"
                } else if frozen {
                    "frozen"
                } else if !reports.ended {
                    "current"
                } else {
                    let (state, choice) =
                        funds.get(&alias)?.policy(&s, &source, &alias, end, &row)?;
                    if let Some(route) = choice {
                        routes.insert(alias, route);
                    }
                    state
                };
                row["state"] = json!(state);
                accounts.push(row);
            }
            if let Some(review) = predecessor {
                let [row] = accounts.as_slice() else {
                    return Err(changed());
                };
                if row["state"] != "current" || !routes.is_empty() {
                    return Err(changed());
                }
                let alias = row["accountAlias"].as_str().ok_or_else(changed)?;
                let (member, _, _, _) = super::limits::current_member(
                    &s,
                    run_id,
                    reset,
                    funds.get(alias)?,
                    row,
                    now,
                    Some(review),
                )?;
                earlier = member.prior_summary()?;
            }
            if funding::direct(&s, run_id)? != direct {
                return Err(changed());
            }
            let stamp = Stamp::current(&s)?;
            if stamp.authorities != verified.initial.authorities
                || verified.intent.context(owner, lease).resolve(&s)?.0 != reset
            {
                return Err(changed());
            }
            (frozen, stamp)
        };
        // A second matching account policy is a competing ceiling. Never
        // choose a different row as an implicit fallback for this review.
        if accounts.iter().any(|a| a["state"] == "ambiguous") {
            reports.ambiguous = true;
            routes.clear();
            for row in &mut accounts {
                if row["current"] == true {
                    row["state"] = json!("ambiguous");
                }
            }
        }
        let mut view = verified.view;
        if let Some(previous) = predecessor {
            view["previousFunding"] = json!(previous);
            if let Some((settled, turns, periods)) = earlier {
                view["priorUsage"] = json!({"settledNano":settled,"turns":turns,"periods":periods});
            }
        }
        view["accounts"] = json!(accounts);
        view["gap"] = json!(reports.gap);
        view["ambiguous"] = json!(reports.ambiguous);
        view["frozen"] = json!(frozen);
        view["allCurrent"] = json!(!reports.ended && !reports.gap);
        // Omit observation time only. Bind every revision, login, receipt,
        // source policy, exact destination policy and its independent review.
        let proof = fingerprint(&json!([
            "taomni.subscription.independent.v1",
            view,
            direct,
            verified.proof,
            verified.initial.authorities,
            hex::encode(reports.signatures.finalize()),
            routes
        ]));
        view["asOfMs"] = json!(now);
        Ok(Self {
            funds,
            proof,
            routes,
            identities,
            view,
            initial: verified.initial,
            version,
            live: reports.earliest_live,
        })
    }
}
