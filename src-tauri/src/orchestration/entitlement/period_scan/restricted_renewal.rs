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
use payers::Consent;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(in crate::orchestration::billing_receipts::entitlement) enum Operation {
    Begin {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
    },
    Recheck {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        terms: Terms,
    },
    RecheckUnused {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    RecheckInactive {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    RecheckGroup {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    RecheckMixed {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        exiting_accounts: Vec<String>,
        retire: super::joint::Retirement,
        terms: Terms,
    },
    RecheckSubset {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        exiting_accounts: Vec<String>,
        terms: Terms,
    },
    Advance {
        ticket: String,
        checked: usize,
    },
    Cancel {
        ticket: String,
    },
    Confirm {
        ticket: String,
        review: String,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
        #[serde(default, deserialize_with = "present_review")]
        previous_funding: Option<String>,
        #[serde(default, deserialize_with = "present_count")]
        previous_accounts: Option<usize>,
        #[serde(default, deserialize_with = "present_exits")]
        exiting_accounts: Option<Vec<String>>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        retire_unused: Option<bool>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        retire_inactive: Option<bool>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        combined_exit: Option<bool>,
        consents: Vec<Consent>,
        confirmed: bool,
        restrict_dispatch: bool,
    },
}

// An explicitly null approval must not be treated as a new review.
fn present_review<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

fn explicit_retirement<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<bool>, D::Error> {
    if bool::deserialize(d)? {
        Ok(Some(true))
    } else {
        Err(serde::de::Error::custom("expected explicit retirement"))
    }
}

fn present_exits<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Vec<String>>, D::Error> {
    Vec::<String>::deserialize(d).map(Some)
}

fn present_count<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    let number = usize::deserialize(d)?;
    if !(2..=7).contains(&number) {
        return Err(serde::de::Error::custom(
            "expected two to seven original payers",
        ));
    }
    Ok(Some(number))
}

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
        if snapshot.version != snapshot.initial
            || view["ambiguous"] != false
            || view["gap"] != false
            || view["frozen"] != false
            || view["allCurrent"] != predecessor.is_some()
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
        let mut members = Vec::new();
        let mut scopes = Vec::new();
        let mut consents = Vec::new();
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
            if row["current"] == false && row["state"] == "ended" {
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
            )?;
            let available = member.capacity()?;
            let leaving = predecessor
                .as_ref()
                .is_some_and(|p| p.leaving(&account_alias));
            if !leaving {
                total = total.checked_add(available).ok_or_else(invalid)?;
            }
            until = until.min(reset_at_ms);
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
        let unused = if predecessor.as_ref().is_some_and(Previous::retiring) {
            let inactive = predecessor.as_ref().is_some_and(Previous::inactive);
            let unused = original
                .as_ref()
                .ok_or_else(changed)?
                .retiring(&s, &scopes, &members, inactive, now)?;
            if view[if inactive {
                "inactiveAccounts"
            } else {
                "unusedAccounts"
            }] != json!(unused)
            {
                return Err(changed());
            }
            for account in &unused {
                until = until.min(account.reset_at_ms);
                let reference = hex::encode(fingerprint(&json!([
                    if inactive {
                        "taomni.renewal.inactive.v1"
                    } else {
                        "taomni.renewal.unused.v1"
                    },
                    lease.id,
                    snapshot.proof,
                    account,
                    terms
                ])));
                consents.push(if inactive {
                    Consent::Inactive {
                        original: account.clone(),
                        reference,
                    }
                } else {
                    Consent::Unused {
                        original: account.clone(),
                        reference,
                    }
                });
            }
            unused
        } else {
            Vec::new()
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
        Ok(Self {
            intent,
            initial: snapshot.initial,
            terms,
            previous,
            predecessor,
            until,
            unused,
            members,
            scopes,
            consents,
            review,
        })
    }

    fn inactive(&self) -> bool {
        self.predecessor.as_ref().is_some_and(Previous::inactive)
    }

    fn approved(&self, op: &Operation) -> bool {
        matches!(op,Operation::Confirm{scope_key,renewal_review,terms,consents,confirmed:true,
              restrict_dispatch:true,review, previous_funding,previous_accounts,exiting_accounts,retire_unused,retire_inactive,combined_exit,..}
              if previous_funding.as_ref()==self.predecessor.as_ref().map(|p|&p.review)
              && *previous_accounts==self.predecessor.as_ref().and_then(Previous::group)
              && *retire_unused==(!self.unused.is_empty() && !self.inactive()).then_some(true)
              && *retire_inactive==(!self.unused.is_empty() && self.inactive()).then_some(true)
              && exiting_accounts.as_ref()==self.predecessor.as_ref().and_then(Previous::exits)
              && *combined_exit==(!self.unused.is_empty() && exiting_accounts.is_some()).then_some(true)
              && scope_key==&self.intent.scope && renewal_review==&self.intent.renewal
              && terms==&self.terms && consents==&self.consents && review==&self.review)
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
            if let Some(prior) = &original {
                if fresh.unused.is_empty() {
                    prior.verify_members(s,&fresh.scopes,&fresh.members)?;
                } else if prior.retiring(s,&fresh.scopes,&fresh.members,fresh.inactive(),now)?!=fresh.unused {
                    return Err(changed());
                }
            }
            let (approved_members, approved_scopes)=fresh.retained()?;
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
                && original.as_ref().ok_or_else(changed)?.retiring(s,&fresh.scopes,&fresh.members,fresh.inactive(),now)?!=fresh.unused {
                return Err(changed());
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
            if !fresh.unused.is_empty(){receipt[if fresh.inactive(){"retireInactive"}else{"retireUnused"}]=json!(true);}
            if let Some(previous) = fresh.predecessor {
                previous.publish_selection(&mut receipt);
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
        | Operation::RecheckGroup {
            run_id,
            scope_key,
            renewal_review,
            terms,
            ..
        } => {
            let previous = match operation {
                Operation::Recheck {
                    previous_funding, ..
                } => Some(Previous::confirmed(previous_funding, None)?),
                Operation::RecheckMixed {
                    previous_funding,
                    previous_accounts,
                    exiting_accounts,
                    retire,
                    ..
                } => Some(Previous::combined(
                    previous_funding,
                    *previous_accounts,
                    exiting_accounts,
                    *retire,
                )?),
                Operation::RecheckSubset {
                    previous_funding,
                    previous_accounts,
                    exiting_accounts,
                    ..
                } => Some(Previous::narrower(
                    previous_funding,
                    *previous_accounts,
                    exiting_accounts,
                )?),
                Operation::RecheckUnused {
                    previous_funding,
                    previous_accounts,
                    ..
                } => Some(Previous::remove_unused(
                    previous_funding,
                    *previous_accounts,
                )?),
                Operation::RecheckInactive {
                    previous_funding,
                    previous_accounts,
                    ..
                } => Some(Previous::remove_inactive(
                    previous_funding,
                    *previous_accounts,
                )?),
                Operation::RecheckGroup {
                    previous_funding,
                    previous_accounts,
                    ..
                } => Some(Previous::confirmed(
                    previous_funding,
                    Some(*previous_accounts),
                )?),
                _ => None,
            };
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
