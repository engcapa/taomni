//! Rebuild a single, local run cycle when a former contributor no longer
//! has a current issuer report. No participant may be silently dropped.
use super::{
    AccountMode, Batch, COMMAND, Intent, Lease, OrchestrationService, Previous, Result, Snapshot,
    Stamp, Subject, changed, fingerprint, invalid, limits, now_ms,
};
use crate::orchestration::{
    budget_cycles::restricted::{Funding, Member, Unused},
    contract::AuthenticatedPrincipal,
    run_budget,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, Serialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::billing_receipts::entitlement) struct Terms {
    limit_nano: String,
    reset_at_ms: i64,
}

impl Terms {
    fn check(&self, now: i64) -> Result<u128> {
        if self.reset_at_ms <= now || self.reset_at_ms > 8_640_000_000_000_000 {
            return Err(invalid());
        }
        limits::canonical_limit(&self.limit_nano)
    }
}

#[path = "renewal_payers.rs"]
mod payers;
use super::joint::Retirement;
use payers::Consent;

#[path = "renewal_request.rs"]
mod request;
pub(in crate::orchestration::billing_receipts::entitlement) use request::Operation;

pub(in super::super::super) enum Phase {
    Page(Box<Batch>, Terms),
    Review(Box<Offer>),
}

pub(in super::super::super) struct Offer {
    intent: Intent,
    initial: Stamp,
    terms: Terms,
    previous: i64,
    predecessor: Option<Previous>,
    until: i64,
    unused: Vec<Unused>,
    returning: Option<(Unused, Member, String)>,
    ended: Option<Vec<String>>,
    exhausted: Vec<Value>,
    members: Vec<Member>,
    scopes: Vec<String>,
    consents: Vec<Consent>,
    review: String,
}

impl Offer {
    fn prepare(
        owner: &OrchestrationService,
        lease: &Lease,
        intent: Intent,
        terms: Terms,
        snapshot: &Snapshot,
    ) -> Result<Self> {
        let now = now_ms();
        let limit = terms.check(now)?;
        let Subject::Run { ref run_id } = intent.subject else {
            return Err(changed());
        };
        let view = &snapshot.view;
        let previous = view["resetAtMs"]
            .as_i64()
            .filter(|t| *t > 0 && *t <= now)
            .ok_or_else(changed)?;
        let predecessor = snapshot.predecessor.clone();
        let closed = predecessor.as_ref().is_some_and(|p| p.signed_ends);
        let ended: Option<Vec<String>> = view
            .get("endedPayers")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| changed())?;
        if snapshot.version != snapshot.initial
            || view["ambiguous"] != false
            || view["gap"] != false
            || view["frozen"] != false
            || view["allCurrent"] != (predecessor.is_some() && !closed)
            || closed != ended.is_some()
            || ended.as_ref().is_some_and(Vec::is_empty)
            || view["asOfMs"].as_i64().is_none_or(|at| at > now)
        {
            return Err(changed());
        }
        let rows = view["accounts"]
            .as_array()
            .filter(|a| {
                if let Some(original) = &predecessor {
                    original.accepts(a.len())
                } else {
                    (2..=8).contains(&a.len())
                }
            })
            .ok_or_else(changed)?;
        let s = owner.store_guard()?;
        lease.check(owner)?;
        if Stamp::current(&s)? != snapshot.initial {
            return Err(changed());
        }
        let original = predecessor
            .as_ref()
            .map(|p| p.read(&s, &intent.scope, previous, now))
            .transpose()?;
        let mut until = snapshot.live.ok_or_else(changed)?;
        let paid_expiry = predecessor.as_ref().is_some_and(|p| p.paid_expiry);
        if paid_expiry && predecessor.as_ref().and_then(Previous::exits).is_none() {
            return Err(changed());
        }
        let mut members = Vec::new();
        let mut scopes = Vec::new();
        let mut consents = Vec::new();
        let mut exhausted = Vec::new();
        let mut total = 0u128;
        for row in rows {
            let account_alias = row["accountAlias"].as_str().ok_or_else(changed)?.to_owned();
            let contribution = snapshot.funds.get(&account_alias)?;
            let reference = hex::encode(fingerprint(&json!([
                "taomni.renewal.participant.v1",
                lease.id,
                snapshot.proof,
                row,
                terms
            ])));
            if ended
                .as_ref()
                .is_some_and(|ids| ids.contains(&account_alias) != (row["state"] == "ended"))
            {
                return Err(changed());
            }
            if !closed && row["current"] == false && row["state"] == "ended" {
                consents.push(Consent::Exclude {
                    account_alias,
                    reference,
                });
                continue;
            }
            let (member, limit_nano, reset_at_ms, account_scope) = limits::current_member(
                &s,
                run_id,
                previous,
                contribution,
                row,
                now,
                original.as_ref(),
                paid_expiry,
                closed,
            )?;
            let available = member.closing_balance()?;
            let leaving = predecessor
                .as_ref()
                .is_some_and(|p| p.leaving(&account_alias));
            if available == 0 {
                if !leaving || member.paid_summary().is_none() {
                    return Err(changed());
                }
                exhausted.push(json!({
                    "accountAlias": account_alias, "limitNano": limit_nano, "resetAtMs": reset_at_ms
                }));
            }
            if !leaving {
                total = total.checked_add(available).ok_or_else(invalid)?;
            }
            let forced = predecessor
                .as_ref()
                .is_some_and(|p| p.forced(&account_alias));
            if paid_expiry && forced != (reset_at_ms <= now || available == 0) {
                return Err(changed());
            }
            // A spent policy may also be expired. A still live boundary
            // must not elapse unnoticed between inspection and approval.
            if reset_at_ms > now {
                until = until.min(reset_at_ms);
            }
            let decision = if let Some((settled_nano, turns)) = member.paid_summary() {
                if leaving {
                    let (earlier_nano, earlier_turns, earlier_periods) = member
                        .prior_summary()?
                        .unwrap_or_else(|| ("0".to_owned(), 0, 0));
                    Consent::Leave {
                        account_alias,
                        limit_nano,
                        settled_nano,
                        remaining_nano: available.to_string(),
                        turns,
                        earlier_nano,
                        earlier_turns,
                        earlier_periods,
                        reset_at_ms,
                        reference,
                    }
                } else if let Some((earlier_nano, earlier_turns, earlier_periods)) =
                    member.prior_summary()?
                {
                    if predecessor.is_none() {
                        return Err(changed());
                    }
                    Consent::Carry {
                        account_alias,
                        limit_nano,
                        settled_nano,
                        remaining_nano: available.to_string(),
                        turns,
                        earlier_nano,
                        earlier_turns,
                        earlier_periods,
                        reset_at_ms,
                        reference,
                    }
                } else {
                    Consent::Continue {
                        account_alias,
                        limit_nano,
                        settled_nano,
                        remaining_nano: available.to_string(),
                        turns,
                        reset_at_ms,
                        reference,
                    }
                }
            } else {
                if leaving {
                    return Err(changed());
                }
                Consent::Include {
                    account_alias,
                    limit_nano,
                    reset_at_ms,
                    reference,
                }
            };
            consents.push(decision);
            scopes.push(account_scope);
            members.push(member);
        }
        if view.get("exhaustedPayers") != (!exhausted.is_empty()).then(|| json!(exhausted)).as_ref()
        {
            return Err(changed());
        }
        let unused = if let Some(kind) = predecessor.as_ref().and_then(Previous::retirement) {
            let unused = original.as_ref().ok_or_else(changed)?.retiring(
                &s,
                &scopes,
                &members,
                kind,
                now,
                paid_expiry,
            )?;
            if view[super::joint::account_field(kind)] != json!(unused) {
                return Err(changed());
            }
            for entry in &unused {
                if entry.lapsed != Some(true) {
                    until = until.min(entry.reset_at_ms);
                }
                consents.push(Consent::retire(
                    kind,
                    entry.clone(),
                    lease,
                    snapshot,
                    &terms,
                ));
            }
            unused
        } else {
            Vec::new()
        };
        let returning = if let Some(kind) = predecessor.as_ref().and_then(|p| p.readmit) {
            let candidate = original
                .as_ref()
                .ok_or_else(changed)?
                .readmit(&s, now, kind)?;
            let (record, member, scope) = &candidate;
            if !unused.is_empty()
                || !exhausted.is_empty()
                || scopes.contains(scope)
                || rows
                    .iter()
                    .any(|row| row["accountAlias"] == record.account_alias)
                || members.iter().any(|m| m.paid_summary().is_none())
            {
                return Err(changed());
            }
            members
                .iter()
                .try_fold(member.billed_turns()?, |count, current| {
                    count
                        .checked_add(current.billed_turns()?)
                        .filter(|turns| *turns <= 1024)
                        .ok_or_else(changed)
                })?;
            total = total.checked_add(member.capacity()?).ok_or_else(invalid)?;
            until = until.min(record.reset_at_ms);
            consents.push(Consent::readmit(
                kind, record, member, lease, snapshot, &terms,
            )?);
            Some(candidate)
        } else {
            None
        };
        if members.is_empty()
            || (members.len() == rows.len()) != predecessor.is_some()
            || limit > total
            || terms.reset_at_ms > until
        {
            return Err(changed());
        }
        let review = hex::encode(fingerprint(&json!([
            "taomni.restricted.renewal.v1",
            owner.instance_id(),
            s.generation(),
            lease.epoch,
            lease.id,
            intent.scope,
            intent.renewal,
            previous,
            terms,
            consents,
            members,
            snapshot.proof
        ])));
        let review = match predecessor.as_ref().and_then(Previous::voluntary) {
            Some(aliases) => hex::encode(fingerprint(&json!([
                "taomni.restricted.voluntary-payers.v1",
                review,
                aliases
            ]))),
            None => review,
        };
        Ok(Self {
            intent,
            initial: snapshot.initial,
            terms,
            previous,
            predecessor,
            until,
            ended,
            exhausted,
            unused,
            returning,
            members,
            scopes,
            consents,
            review,
        })
    }

    fn readmission(&self) -> Result<Retirement> {
        self.predecessor
            .as_ref()
            .and_then(|p| p.readmit)
            .ok_or_else(changed)
    }

    fn retirement(&self) -> Result<Retirement> {
        self.predecessor
            .as_ref()
            .and_then(Previous::retirement)
            .ok_or_else(changed)
    }

    fn publish(&self, view: &mut Value) {
        view["status"] = json!("review");
        view["review"] = json!(self.review);
        view["terms"] = json!(self.terms);
        view["consents"] = json!(self.consents);
        view["validUntilMs"] = json!(self.until);
    }

    fn commit(self, owner: &OrchestrationService, lease: &Lease) -> Result<Value> {
        let mut scan = Batch::review(owner, lease, self.intent.clone(), self.predecessor.clone())?;
        if !scan.valid_total() {
            return Err(changed());
        }
        while scan.job.checked < scan.job.total {
            if !scan.advance(owner, lease)? {
                return Err(changed());
            }
        }
        let snapshot = scan.verify(owner, lease, &self.intent)?;
        let fresh = Self::prepare(
            owner,
            lease,
            self.intent.clone(),
            self.terms.clone(),
            &snapshot,
        )?;
        if fresh.review != self.review
            || self.predecessor != fresh.predecessor
            || self.members != fresh.members
            || self.unused != fresh.unused
            || self.returning != fresh.returning
            || self.ended != fresh.ended
            || self.exhausted != fresh.exhausted
            || self.scopes != fresh.scopes
            || self.consents != fresh.consents
        {
            return Err(changed());
        }
        owner.commit_admitted(COMMAND, lease.epoch, |s| {
            lease.check(owner)?;
            let now = now_ms();
            let limit = fresh.terms.check(now)?;
            if s.conn.is_autocommit() || now >= fresh.until || Stamp::current(s)? != fresh.initial {
                return Err(changed());
            }
            let scope = &fresh.intent.scope;
            // Re-read the ledger inside the same transaction as the close.
            // Signature verification and file access stay outside the writer.
            let prior = s.query_budget_status(scope)?;
            if run_budget::renewal_review(s, &prior)? != fresh.intent.renewal
                || prior.reset_at_ms != Some(fresh.previous)
                || super::funding::held(s, scope)?
                || fresh.intent.context(owner, lease).resolve(s)?.0 != fresh.previous
            {
                return Err(changed());
            }
            let original = fresh.predecessor.as_ref().map(|p|p.read(s,scope,fresh.previous,now)).transpose()?;
            let paid_expiry=fresh.predecessor.as_ref().is_some_and(|p|p.paid_expiry);
            if let Some(prior) = &original {
                if fresh.unused.is_empty() {
                    prior.verify_members(s,&fresh.scopes,&fresh.members)?;
                } else if prior.retiring(s,&fresh.scopes,&fresh.members,fresh.retirement()?,now,paid_expiry)?!=fresh.unused {
                    return Err(changed());
                }
            }
            let (mut approved_members, mut approved_scopes)=fresh.retained()?;
            if let Some(candidate) = &fresh.returning {
                if &original.as_ref().ok_or_else(changed)?.readmit(s,now,fresh.readmission()?)? != candidate {
                    return Err(changed());
                }
                approved_members.push(candidate.1.clone());
                approved_scopes.push(candidate.2.clone());
            }
            let human = AuthenticatedPrincipal::desktop_human("main", now);
            let funding = Funding::new(
                s,
                fresh.review.clone(),
                scope,
                fresh.previous,
                fresh.terms.reset_at_ms,
                fresh.terms.limit_nano.clone(),
                approved_members,
            );
            funding.check_openings(s, scope, &approved_scopes)?;
            s.renew_funded_cycle(
                &human,
                scope,
                fresh.previous,
                fresh.terms.reset_at_ms,
                limit,
                now,
                None,
                Some(&funding),
            )?;
            let operation = funding.record(s, scope, now)?;
            funding.check_openings(s, scope, &approved_scopes)?;
            // For a mixed reduction retiring() below already verifies
            // all paid rows including voluntary exits, plus every other
            // original identity. A paid-only subset has no absent rows.
            if fresh.unused.is_empty() && fresh.predecessor.as_ref().and_then(Previous::exits).is_some() {
                // Refuse a write-side change even to the payer who is leaving.
                original.as_ref().ok_or_else(changed)?.verify_members(s, &fresh.scopes, &fresh.members)?;
            }
            if !fresh.unused.is_empty()
                && original.as_ref().ok_or_else(changed)?.retiring(s,&fresh.scopes,&fresh.members,fresh.retirement()?,now,paid_expiry)?!=fresh.unused {
                return Err(changed());
            }
            if let Some(candidate) = &fresh.returning {
                if &original.as_ref().ok_or_else(changed)?.readmit(s,now_ms(),fresh.readmission()?)? != candidate {
                    return Err(changed());
                }
            }
            let current = run_budget::status(s, scope)?;
            lease.check(owner)?;
            if now_ms() >= fresh.terms.reset_at_ms
                || current["restrictedFunding"]["review"] != fresh.review
                || current["restrictedFunding"]["accounts"] != approved_scopes.len()
                || current["resetAtMs"] != fresh.terms.reset_at_ms
                || current["limitNano"] != fresh.terms.limit_nano
                || !owner.period_scans.restricted.remove(&lease.id, lease.epoch)
            {
                return Err(changed());
            }
            let mut receipt = json!({"status":"applied","ticket":lease.id,"review":fresh.review,"scopeKey":scope,
                "renewalReview":fresh.intent.renewal,"terms":fresh.terms,"consents":fresh.consents,
                "operationId":operation,"budget":current});
            if !fresh.unused.is_empty() {
                let flag = match fresh.retirement()? {
                    Retirement::Unused => "retireUnused",
                    Retirement::Inactive => "retireInactive",
                    Retirement::Lapsed => "retireLapsed",
                };
                receipt[flag] = json!(true);
            }
            if let Some((record,_,_)) = &fresh.returning {
                receipt["readmittedAccount"] = json!(record.account_alias);
            }
            if !fresh.exhausted.is_empty() {
                receipt["exhaustedPayers"] = json!(fresh.exhausted);
            }
            if let Some(ended)=fresh.ended {receipt["endedPayers"]=json!(ended);}
            if let Some(previous) = fresh.predecessor {
                previous.publish_selection(&mut receipt);
                if previous.paid_expiry { receipt["retireExpiredPayers"]=json!(true); }
                receipt["previousFunding"] = json!(previous.review);
                if let Some(count) = previous.group() {
                    receipt["previousAccounts"] = json!(count);
                }
            }
            Ok(receipt)
        })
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
    let queue = &owner.period_scans.restricted;
    let (lease, result) = match operation {
        Operation::Cancel { ticket } => {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if !queue.remove(ticket, epoch) {
                return Err(changed());
            }
            return Ok(json!({"status":"cancelled","ticket":ticket}));
        }
        Operation::Confirm { ticket, .. } => {
            let (lease, Phase::Review(offer)) = queue.take(
                ticket,
                epoch,
                |phase| matches!(phase,Phase::Review(o) if o.approved(operation)),
            )?
            else {
                return Err(changed());
            };
            let result = offer.commit(owner, &lease);
            if result.is_err() {
                queue.remove(ticket, epoch);
            }
            return result;
        }
        Operation::Begin {
            run_id,
            scope_key,
            renewal_review,
            terms,
        }
        | Operation::Recheck {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckMixed {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckExpiredRoster {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckExpiredPayers {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckSubset {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckUnused {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckInactive {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckLapsed {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::ReadmitUnused {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::ReadmitInactive {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::RecheckGroup {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        } => {
            let previous = operation.previous()?;
            if scope_key != &format!("run:{run_id}") || run_id.contains('|') || run_id == "*" {
                return Err(invalid());
            }
            terms.check(now_ms())?;
            let intent = Intent {
                account_mode: AccountMode::Unbound,
                separate: false,
                subject: Subject::Run {
                    run_id: run_id.clone(),
                },
                scope: scope_key.clone(),
                renewal: renewal_review.clone(),
            };
            let lease = {
                let _guard = owner.authority_guard(COMMAND, epoch)?;
                queue.begin(epoch)?
            };
            let batch = Batch::review(owner, &lease, intent, previous).map(|b| (b, terms.clone()));
            (lease, batch)
        }
        Operation::Advance { ticket, checked } => {
            let (lease, Phase::Page(mut batch, terms)) = queue.take(
                ticket,
                epoch,
                |phase| matches!(phase,Phase::Page(b,_) if b.job.checked==*checked),
            )?
            else {
                return Err(changed());
            };
            let next = batch
                .advance(owner, &lease)
                .and_then(|ok| ok.then_some((batch, terms)).ok_or_else(changed));
            (lease, next)
        }
    };
    let result = (|| {
        let (batch, terms) = result?;
        lease.check(owner)?;
        terms.check(now_ms())?;
        if !batch.valid_total() {
            return Err(changed());
        }
        // The account count and prior grant identify a readmission. Do not
        // issue even a scanning ticket for a different group. Full membership
        // and account evidence are checked again at review and at settlement.
        if batch.job.checked == 0
            && let Some(prior) = batch.predecessor.as_ref().filter(|p| p.readmit.is_some())
        {
            let store = owner.store_guard()?;
            lease.check(owner)?;
            if Stamp::current(&store)? != batch.job.initial {
                return Err(changed());
            }
            prior.read(&store, &batch.job.intent.scope, batch.job.reset, now_ms())?;
        }
        if batch.job.checked < batch.job.total {
            let mut view = batch.job.response("scanning", Some(&lease));
            view["terms"] = json!(terms);
            if let Some(prior) = &batch.predecessor {
                prior.publish_selection(&mut view);
            }
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            queue.publish(&lease, Phase::Page(batch, terms))?;
            return Ok(view);
        }
        let intent = batch.job.intent.clone();
        let mut snapshot = batch.verify(owner, &lease, &intent)?;
        let offer = Offer::prepare(owner, &lease, intent, terms, &snapshot)?;
        offer.publish(&mut snapshot.view);
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        queue.publish(&lease, Phase::Review(Box::new(offer)))?;
        Ok(snapshot.view)
    })();
    if result.is_err() {
        queue.remove(&lease.id, epoch);
    }
    result
}
