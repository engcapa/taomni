//! An explicit extension of the personal cross-project account check.
//! Each charged generation must have its own paid dispatch, signed invoice
//! and matching balance. Separately attested idle windows carry no credit.
#[cfg(target_os = "linux")]
use super::now_ms;
use super::{
    Lease, OrchestrationService, OrchestrationStore, Result, changed, fingerprint, invalid,
};
use crate::orchestration::{
    billing_admission::{Login, proof_key},
    billing_identity::reservation_witness,
    billing_receipts::{
        Statement, amount,
        entitlement::{Balance, ledger::Latest},
    },
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[cfg(target_os = "linux")]
use crate::orchestration::provider_accounts::lineage;

#[path = "shared_cycles.rs"]
mod shared_cycles;

const MAX_LOGINS: usize = 8;

struct Member {
    login: Login,
    first: i64,
    last: i64,
    first_claim: i64,
    last_claim: i64,
    turns: usize,
    reports: usize,
    net: u128,
    covered: u128,
    dispatches: BTreeMap<[u8; 32], i64>,
}

#[derive(Default)]
pub(in super::super) struct Book {
    logins: BTreeMap<i64, Member>,
    cycles: BTreeMap<String, i64>,
    history: Option<shared_cycles::History>,
    latest: Option<i64>,
}

struct Paid {
    login: Login,
    created: i64,
    last_pin: i64,
    verified: i64,
    claim: i64,
    proof: [u8; 32],
}

fn capture(s: &OrchestrationStore, bill: &Statement, claim: i64) -> Result<Paid> {
    let id = &bill.identity;
    let identity = serde_json::to_string(id).map_err(|_| invalid())?;
    let key = proof_key(id)?;
    let witness = reservation_witness(s, &bill.dispatch_id, id, bill.issued_at_ms, &key)?
        .ok_or_else(changed)?;
    let (created,verified,first,last,slot):(i64,i64,i64,i64,Option<String>)=s.conn.query_row(
       "SELECT d.created_at,b.verified_at_ms,MIN(p.verified_at_ms),MAX(p.verified_at_ms),l.value_json
          FROM dispatches d JOIN billing_identities b ON b.dispatch_id=d.id
          JOIN dispatch_billing_pins p ON p.dispatch_id=d.id
          LEFT JOIN settings l ON l.key='provider.slot.v1.'||d.id
         WHERE d.id=?2 AND b.identity_json=?3 AND b.profile_generation=?1
           AND b.native_session_ref=?4 AND d.environment_id='local'
         GROUP BY d.id,b.verified_at_ms,l.value_json
         HAVING COUNT(*)=SUM(CASE WHEN p.profile_generation=?1 AND p.identity_json=?3 AND p.epoch>0
             THEN 1 ELSE 0 END)",
       params![s.generation(),bill.dispatch_id,identity,bill.native_session],
       |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))
    ).map_err(|_|changed())?;
    if created != first || verified < created || verified > bill.metered_at_ms || last < first {
        return Err(changed());
    }
    let login = Login {
        identity: id.clone(),
        witness: witness[2].as_str().ok_or_else(changed)?.into(),
        slot: slot
            .map(|v| serde_json::from_str(&v).map_err(|_| changed()))
            .transpose()?,
        ceiling: None,
    };
    Ok(Paid {
        proof: fingerprint(&json!([
            "taomni.funded-dispatch.v1",
            login,
            witness,
            created,
            last,
            verified,
            claim
        ])),
        login,
        created,
        last_pin: last,
        verified,
        claim,
    })
}

fn dispatch(id: &str) -> [u8; 32] {
    fingerprint(&json!(["taomni.funded-dispatch-id.v1", id]))
}

impl Book {
    pub(in super::super) fn new(shared: bool) -> Self {
        Self {
            history: shared.then(shared_cycles::History::default),
            ..Self::default()
        }
    }

    pub(in super::super) fn shared_cycles(&self) -> bool {
        self.history.is_some()
    }

    pub(in super::super) fn add(
        &mut self,
        s: &OrchestrationStore,
        bill: &Statement,
        claim: i64,
    ) -> Result<[u8; 32]> {
        let generation = bill.identity.generation;
        if generation <= 0
            || self.logins.len() >= MAX_LOGINS && !self.logins.contains_key(&generation)
        {
            return Err(changed());
        }
        let paid = capture(s, bill, claim)?;
        if let Some(history) = &mut self.history {
            history.add(bill)?;
        } else if self
            .cycles
            .insert(Balance::statement_cycle(bill)?, generation)
            .is_some_and(|old| old != generation)
        {
            return Err(changed());
        }
        let item = self.logins.entry(generation).or_insert_with(|| Member {
            login: paid.login.clone(),
            first: paid.created,
            last: paid.last_pin,
            first_claim: paid.claim,
            last_claim: paid.claim,
            turns: 0,
            reports: 0,
            net: 0,
            covered: 0,
            dispatches: BTreeMap::new(),
        });
        if item.login != paid.login
            || item
                .dispatches
                .insert(dispatch(&bill.dispatch_id), paid.verified)
                .is_some_and(|v| v != paid.verified)
        {
            return Err(changed());
        }
        item.first = item.first.min(paid.created);
        item.last = item.last.max(paid.last_pin).max(bill.issued_at_ms);
        item.first_claim = item.first_claim.min(paid.claim);
        item.last_claim = item.last_claim.max(paid.claim);
        item.turns += 1;
        item.net = item
            .net
            .checked_add(amount(&bill.total_nano)?)
            .ok_or_else(invalid)?;
        item.covered = item
            .covered
            .checked_add(amount(
                &bill.subscription.as_ref().ok_or_else(invalid)?.covered_nano,
            )?)
            .ok_or_else(invalid)?;
        Ok(paid.proof)
    }

    pub(in super::super) fn report(
        &mut self,
        owner: &OrchestrationService,
        lease: &Lease,
        report: &Latest,
    ) -> Result<[u8; 32]> {
        if self.shared_cycles() {
            return self.shared_report(owner, lease, report);
        }
        let b = &report.balance;
        if self
            .cycles
            .remove(&b.cycle())
            .is_some_and(|n| n != b.identity.generation)
        {
            return Err(changed());
        }
        let s = owner.store_guard()?;
        lease.check(owner)?;
        self.attest(&s, b, true)
    }

    fn attest(
        &mut self,
        s: &OrchestrationStore,
        b: &Balance,
        count_period: bool,
    ) -> Result<[u8; 32]> {
        let generation = b.identity.generation;
        let item = self.logins.get_mut(&generation).ok_or_else(changed)?;
        if item.login.identity != b.identity
            || self.latest.is_some_and(|prior| prior > generation)
            || item
                .dispatches
                .get(&dispatch(&b.dispatch_id))
                .is_none_or(|verified| *verified > b.observed_at_ms)
        {
            return Err(changed());
        }
        let key = proof_key(&b.identity)?;
        let witness = reservation_witness(s, &b.dispatch_id, &b.identity, b.issued_at_ms, &key)?
            .ok_or_else(changed)?;
        if witness[2] != item.login.witness {
            return Err(changed());
        }
        item.last = item.last.max(b.issued_at_ms);
        item.reports += usize::from(count_period);
        self.latest = Some(generation);
        Ok(fingerprint(&witness))
    }

    #[cfg(target_os = "linux")]
    pub(in super::super) fn seal(
        &self,
        owner: &OrchestrationService,
        lease: &Lease,
        reset: i64,
        idle: bool,
    ) -> Result<Review> {
        if !self.cycles.is_empty()
            || self.logins.values().any(|v| v.turns == 0 || v.reports == 0)
            || self.latest != self.logins.keys().next_back().copied()
        {
            return Err(changed());
        }
        let spans = self
            .logins
            .values()
            .map(|m| lineage::Span {
                login: &m.login,
                first: m.first,
                last: m.last,
                first_claim: m.first_claim,
                last_claim: m.last_claim,
            })
            .collect::<Vec<_>>();
        let now = now_ms();
        let root = owner.data_dir().ok_or_else(invalid)?;
        let history = if idle {
            let probe = {
                let s = owner.store_guard()?;
                lease.check(owner)?;
                lineage::Probe::collect(&s, &spans, now)?
            };
            probe.open(root, now, || lease.check(owner))?
        } else {
            lineage::History::paid(&spans)
        };
        let chain = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            history.review(&s, now)?
        };
        let guard = history.verify_files(root, &chain, now, reset, || lease.check(owner))?;
        let mut rows = Vec::new();
        for (generation, p) in history.generations().zip(&chain.periods) {
            let mut row = json!({"credentialGeneration":generation.to_string(),
                "scheduledAtMs":p.scheduled,"activatedAtMs":p.activated,"expiresAtMs":p.expires,
                "active":Some(generation)==self.latest});
            let amounts = if let Some(m) = self.logins.get(&generation) {
                json!({"firstUseMs":m.first,"lastEvidenceMs":m.last,
                    "dispatches":m.dispatches.len(),"turns":m.turns,"reports":m.reports,
                    "netNano":m.net.to_string(),"coveredNano":m.covered.to_string()})
            } else if idle && p.approval.is_some() && p.window_start.is_some() {
                json!({"localIdle":true,"otherClaims":p.other_claims.ok_or_else(changed)?, "firstUseMs":null, "lastEvidenceMs":null,
                    "dispatches":0,"turns":0,"reports":0,"netNano":null,"coveredNano":null})
            } else {
                return Err(changed());
            };
            row.as_object_mut()
                .ok_or_else(changed)?
                .extend(amounts.as_object().ok_or_else(changed)?.clone());
            if let Some(start) = p.window_start {
                row["approvedStartMs"] = json!(start);
            }
            if let Some(approval) = &p.approval {
                row["seriesApproval"] = json!(approval);
            }
            rows.push(row);
        }
        if rows.len() != chain.periods.len() || idle != (rows.len() > self.logins.len()) {
            return Err(changed());
        }
        let periods = self
            .history
            .as_ref()
            .map(shared_cycles::History::complete)
            .transpose()?;
        let proof = fingerprint(&json!([chain.digest, guard.proof(), rows]));
        Ok(Review {
            periods,
            proof,
            rows,
            gate: Gate {
                guard,
                remaining: chain.remaining,
                idle: idle.then_some((history, chain.digest)),
            },
        })
    }

    #[cfg(not(target_os = "linux"))]
    pub(in super::super) fn seal(
        &self,
        _owner: &OrchestrationService,
        _lease: &Lease,
        _reset: i64,
        _idle: bool,
    ) -> Result<Review> {
        Err(changed())
    }
}

pub(in super::super) struct Review {
    proof: [u8; 32],
    rows: Vec<Value>,
    periods: Option<shared_cycles::Periods>,
    gate: Gate,
}

impl Review {
    pub(super) fn extend(&self, prior: &str) -> String {
        if let Some(periods) = &self.periods {
            return periods.extend(prior, &self.proof);
        }
        hex::encode(fingerprint(&json!([
            "taomni.subscription.account-project-rotations.v1",
            prior,
            self.proof
        ])))
    }

    pub(super) fn bind(
        mut self,
        review: &str,
        choice: &mut Value,
        response: &mut Value,
        audit: &mut Value,
    ) -> Gate {
        let mut consents = Vec::new();
        let mut digests = Vec::new();
        for item in &mut self.rows {
            let digest = hex::encode(fingerprint(&json!([
                "taomni.subscription.login-consent.v1",
                review,
                item
            ])));
            item["review"] = json!(digest);
            digests.push(digest.clone());
            let mut consent = json!({"credentialGeneration":item["credentialGeneration"],"review":digest,"confirmed":true});
            if let Some(start) = item.get("approvedStartMs") {
                consent["approvedStartMs"] = start.clone();
            }
            if let Some(series) = item.get("seriesApproval") {
                consent["seriesApproval"] = series.clone();
            }
            if item.get("localIdle") == Some(&Value::Bool(true)) {
                consent["localIdle"] = json!(true);
                consent["otherClaims"] = item["otherClaims"].clone();
            }
            consents.push(consent);
        }
        let idle = self
            .rows
            .iter()
            .filter(|row| row["localIdle"] == true)
            .count();
        if idle > 0 {
            choice["includeIdleWindows"] = json!(true);
            response["boundary"]["receipt"]["idleWindows"] = json!(idle);
        }
        choice["allRotations"] = json!(true);
        choice["rotationConsents"] = json!(consents);
        response["boundary"]["receipt"]["logins"] = json!(self.rows.len());
        response["boundary"]["logins"] = json!(self.rows);
        if let Some(periods) = self.periods {
            periods.bind(review, choice, response, audit);
        }
        audit["loginReviews"] = json!(digests);
        audit["receipt"] = response["boundary"]["receipt"].clone();
        self.gate
    }
}

#[derive(Clone)]
pub(super) struct Gate {
    #[cfg(target_os = "linux")]
    guard: lineage::Guard,
    #[cfg(target_os = "linux")]
    remaining: Option<lineage::Remainder>,
    #[cfg(target_os = "linux")]
    idle: Option<(lineage::History, String)>,
}

impl Gate {
    #[cfg(target_os = "linux")]
    pub(super) fn current(
        &self,
        store: &OrchestrationStore,
        profile: Option<&Path>,
        now: i64,
    ) -> bool {
        profile.is_some_and(|p| self.guard.current(p, now))
            && self.idle.as_ref().is_none_or(|(history, digest)| {
                history
                    .review(store, now)
                    .is_ok_and(|chain| chain.digest == *digest)
            })
            && self
                .remaining
                .as_ref()
                .is_none_or(|item| item.current(store, now))
    }
    #[cfg(not(target_os = "linux"))]
    pub(super) fn current(
        &self,
        _store: &OrchestrationStore,
        _profile: Option<&Path>,
        _now: i64,
    ) -> bool {
        false
    }

    #[cfg(target_os = "linux")]
    pub(super) fn refresh(&self, owner: &OrchestrationService) -> Result<()> {
        self.guard
            .refresh(owner.data_dir().ok_or_else(changed)?, now_ms())
    }
    #[cfg(not(target_os = "linux"))]
    pub(super) fn refresh(&self, _owner: &OrchestrationService) -> Result<()> {
        Err(changed())
    }
}
