//! Owner-only future account ceilings for a run with disjoint reports.
//! Never reuse the read-only comparison lease or renew the expired run.
use super::{
    AccountMode, Batch, COMMAND, Intent, Lease, MAX, OrchestrationService, Result, Snapshot, Stamp,
    Subject, changed, fingerprint, invalid, now_ms,
};
use crate::orchestration::{
    billing_identity::Identity, budget_store::parse_nano, store::OrchestrationStore,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[path = "independent_limit_ledger.rs"]
mod ledger;
use ledger::Entry;
#[path = "expired_independent.rs"]
mod expired;
use expired::Previous;

#[cfg(test)]
pub(in crate::orchestration::billing_receipts) use expired::issue_test_limit;

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::billing_receipts::entitlement) struct Participant {
    account_alias: String,
    provider: String,
    plan_id: String,
    issuer_alias: String,
    revision: String,
    end_ms: i64,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(in crate::orchestration::billing_receipts::entitlement) enum Change {
    Set {
        limit_nano: String,
        reset_at_ms: i64,
    },
    Replace {
        limit_nano: String,
        reset_at_ms: i64,
    },
    Withdraw {},
}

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
        participant: Participant,
        change: Change,
    },
    Advance {
        ticket: String,
        checked: usize,
    },
    Confirm {
        ticket: String,
        review: String,
        participant: Participant,
        action: String,
        limit_nano: String,
        reset_at_ms: i64,
        confirmed: bool,
        preserve_run: bool,
        #[serde(default, deserialize_with = "expired::present")]
        previous: Option<Previous>,
    },
    Cancel {
        ticket: String,
    },
}

pub(in super::super::super) enum Phase {
    Page {
        batch: Box<Batch>,
        participant: Participant,
        change: Change,
    },
    Offer(Box<Offer>),
}

pub(in super::super::super) struct Offer {
    intent: Intent,
    participant: Participant,
    change: Change,
    entry: Entry,
    previous: Option<Previous>,
    initial: Stamp,
    proof: [u8; 32],
    review: String,
    until: i64,
}

pub(super) fn canonical_limit(amount: &str) -> Result<u128> {
    if amount.len() > 18 || amount.starts_with('0') {
        return Err(invalid());
    }
    parse_nano(amount).map_err(|_| invalid())
}

impl Participant {
    fn active(row: &Value) -> Result<Self> {
        Self::reported(row, true)
    }

    fn reported(row: &Value, active: bool) -> Result<Self> {
        let last = row["reports"]
            .as_array()
            .and_then(|r| r.last())
            .ok_or_else(changed)?;
        let text = |v: &Value| v.as_str().map(str::to_owned).ok_or_else(changed);
        let who = Self {
            account_alias: text(&row["accountAlias"])?,
            provider: text(&row["provider"])?,
            plan_id: text(&row["planId"])?,
            issuer_alias: text(&row["issuerAlias"])?,
            revision: text(&last["revision"])?,
            end_ms: last["endMs"].as_i64().ok_or_else(changed)?,
        };
        if !who.for_report(row, active) {
            return Err(changed());
        }
        Ok(who)
    }

    fn matches(&self, item: &Value) -> bool {
        self.for_report(item, true)
    }

    fn for_report(&self, item: &Value, active: bool) -> bool {
        item["accountAlias"] == self.account_alias
            && item["provider"] == self.provider
            && item["issuerAlias"] == self.issuer_alias
            && item["planId"] == self.plan_id
            && item["current"] == active
            && item["gap"] == false
            && item["reports"]
                .as_array()
                .and_then(|a| a.last())
                .is_some_and(|b| b["endMs"] == self.end_ms && b["revision"] == self.revision)
    }
}

/// Compare only this exact, unused original. Ordinary policies and
/// superseded receipts do not receive a historical actor exception.
pub(super) fn untouched_at(
    s: &OrchestrationStore,
    run: &str,
    identity: &Identity,
    row: &Value,
    now: i64,
) -> Option<i64> {
    let who = Participant::active(row).ok()?;
    if Entry::original_times(s, identity, run).ok()?.1 <= now {
        return Some(
            Previous::resolve(s, run, identity, row, now)
                .ok()?
                .1
                .issued(),
        );
    }
    Entry::inspect(s, run, identity.clone(), &who, &Change::Withdraw {}, now)
        .ok()?
        .issued_at()
}

// The original withdrawal path still requires an entirely unused limit.
// A used entry has no mutation privilege. Its full signed opening ledger
// is available only to the separate, explicit run renewal.
pub(super) fn current_member(
    s: &OrchestrationStore,
    run: &str,
    closing: i64,
    contribution: &super::funding::Contributions,
    row: &Value,
    now: i64,
    predecessor: Option<&crate::orchestration::budget_cycles::restricted::OriginalFunding>,
    inspect_expired: bool,
    signed_ends: bool,
) -> Result<(
    crate::orchestration::budget_cycles::restricted::Member,
    String,
    i64,
    String,
)> {
    let ended = signed_ends && row["state"] == "ended";
    let who = Participant::reported(row, !ended)?;
    let identity = &contribution.identity;
    if (signed_ends && (!inspect_expired || predecessor.is_none()))
        || (ended && !(closing..=now).contains(&who.end_ms))
        || row["state"]
            != (if ended {
                "ended"
            } else if predecessor.is_some() {
                "current"
            } else {
                "running"
            })
    {
        return Err(changed());
    }
    let baseline = predecessor
        .map(|original| original.payer(identity))
        .transpose()?;
    let earlier = baseline.as_ref().map_or(Ok(0), |(m, _)| m.billed_turns())?;
    let count = contribution
        .turns
        .len()
        .checked_add(earlier)
        .ok_or_else(changed)?;
    let (entry, paid) = if ended {
        // Closed statements cannot enter the live limit editor. Only the
        // original, demonstrably paid member can use this historical leg.
        (
            Entry::settled(s, run, identity, &who, now, count, Some(closing))?,
            true,
        )
    } else {
        match Entry::inspect(s, run, identity.clone(), &who, &Change::Withdraw {}, now) {
            Ok(original) => (original, false),
            Err(_) => (
                Entry::settled(s, run, identity, &who, now, count, None)?,
                true,
            ),
        }
    };
    let expired = entry.reset <= now;
    if (expired && !inspect_expired)
        || (inspect_expired && (!paid || baseline.is_none() || entry.reset < closing))
    {
        return Err(changed());
    }
    let mut member = crate::orchestration::budget_cycles::restricted::Member::bind(
        s,
        identity,
        run,
        entry.reset,
        &entry.amount,
        entry.original_operation()?,
    )?;
    if paid {
        let issued = entry.issued_at().ok_or_else(changed)?;
        let start = row["reports"]
            .as_array()
            .and_then(|r| r.last())
            .and_then(|r| r["startMs"].as_i64())
            .ok_or_else(changed)?;
        if issued < start || contribution.earliest < issued || contribution.latest >= closing {
            return Err(changed());
        }
        let attach = if expired {
            crate::orchestration::budget_cycles::restricted::Member::attach_expired_exit
        } else {
            crate::orchestration::budget_cycles::restricted::Member::attach_paid
        };
        attach(
            &mut member,
            s,
            entry.scope(),
            &format!("run:{run}"),
            closing,
            &contribution.turns,
            baseline.as_ref(),
            issued,
            now,
        )?;
    }
    if let Some(original) = predecessor {
        original.verify_member(s, entry.scope(), &member)?;
    } else {
        member.capacity()?;
    }
    let scope = entry.scope().to_owned();
    Ok((member, entry.amount, entry.reset, scope))
}

impl Offer {
    fn build(
        owner: &OrchestrationService,
        lease: &Lease,
        intent: Intent,
        participant: Participant,
        change: Change,
        mut snapshot: Snapshot,
    ) -> Result<Self> {
        let now = now_ms();
        let until = snapshot
            .live
            .filter(|time| *time > now)
            .ok_or_else(changed)?;
        if snapshot.view["ambiguous"] != false
            || snapshot.view["frozen"] != false
            || snapshot.view["gap"] != false
            || snapshot.view["allCurrent"] != false
            || snapshot.view["asOfMs"].as_i64().is_none_or(|at| at > now)
            || snapshot.initial != snapshot.version
        {
            return Err(changed());
        }
        let rows = snapshot.view["accounts"].as_array().ok_or_else(changed)?;
        let mut selected = rows.iter().filter(|row| participant.matches(row));
        let row = selected.next().ok_or_else(changed)?;
        if selected.next().is_some() {
            return Err(changed());
        }
        match change {
            Change::Set { .. } if row["state"] != "missing" => return Err(changed()),
            Change::Replace { .. } if row["state"] != "expiredUnused" => return Err(changed()),
            Change::Withdraw {}
                if row["state"] != "running"
                    && row["state"] != "mismatch"
                    && row["state"] != "expiredUnused" =>
            {
                return Err(changed());
            }
            _ => {}
        }
        let identity = snapshot
            .identities
            .remove(&participant.account_alias)
            .ok_or_else(changed)?;
        let s = owner.store_guard()?;
        lease.check(owner)?;
        if Stamp::current(&s)? != snapshot.version {
            return Err(changed());
        }
        let Subject::Run { ref run_id } = intent.subject else {
            return Err(changed());
        };
        let (entry, previous) = if row["state"] == "expiredUnused" {
            let (original, prior) = Previous::resolve(&s, run_id, &identity, row, now)?;
            if let Change::Replace {
                limit_nano,
                reset_at_ms,
            } = &change
            {
                canonical_limit(limit_nano)?;
                if *reset_at_ms <= now || *reset_at_ms > participant.end_ms {
                    return Err(changed());
                }
                original.vacancy(&s, *reset_at_ms)?;
            }
            (original, Some(prior))
        } else {
            (
                Entry::inspect(&s, run_id, identity, &participant, &change, now)?,
                None,
            )
        };
        let review = hex::encode(fingerprint(&json!([
            "taomni.independent.limit.review.v1",
            owner.instance_id(),
            owner.generation(),
            lease.id,
            lease.epoch,
            intent.scope,
            intent.renewal,
            snapshot.proof,
            participant,
            change,
            entry,
            previous,
            until
        ])));
        Ok(Self {
            intent,
            participant,
            change,
            entry,
            previous,
            initial: snapshot.version,
            proof: snapshot.proof,
            review,
            until,
        })
    }

    fn action(&self) -> &'static str {
        match self.change {
            Change::Set { .. } => "set",
            Change::Replace { .. } => "replace",
            Change::Withdraw {} => "withdraw",
        }
    }

    fn view(&self, status: &str, ticket: &str) -> Value {
        let (amount, reset) = self.terms();
        let mut value = json!({"status":status,"target":{"runId":self.entry.run},"scopeKey":self.intent.scope,
           "renewalReview":self.intent.renewal,"ticket":ticket,"participant":self.participant,
           "action":self.action(),"limitNano":amount,"resetAtMs":reset,
           "review":self.review,"validUntilMs":self.until});
        if let Some(previous) = &self.previous {
            value["previous"] = json!(previous);
        }
        value
    }

    fn terms(&self) -> (&str, i64) {
        match &self.change {
            Change::Replace {
                limit_nano,
                reset_at_ms,
            } => (limit_nano, *reset_at_ms),
            _ => (&self.entry.amount, self.entry.reset),
        }
    }

    fn approves(&self, op: &Operation) -> bool {
        matches!(op,Operation::Confirm{review,participant,action,limit_nano,reset_at_ms,
            confirmed:true,preserve_run:true,previous,..} if review==&self.review && participant==&self.participant
             && previous==&self.previous && action==self.action() && (limit_nano.as_str(),*reset_at_ms)==self.terms())
    }

    fn commit(self, owner: &OrchestrationService, lease: &Lease) -> Result<Value> {
        // Verify every signed participant again outside the SQLite writer.
        // No stale or partial authorization survives the second pass.
        let mut scan = Batch::start(owner, lease, self.intent.clone(), None)?;
        if !(2..=MAX).contains(&scan.job.total) {
            return Err(changed());
        }
        while scan.job.checked < scan.job.total {
            if !scan.advance(owner, lease)? {
                return Err(changed());
            }
        }
        let snapshot = scan.verify(owner, lease, &self.intent)?;
        if snapshot.proof != self.proof {
            return Err(changed());
        }
        let fresh = Self::build(
            owner,
            lease,
            self.intent.clone(),
            self.participant.clone(),
            self.change.clone(),
            snapshot,
        )?;
        if fresh.review != self.review || fresh.entry != self.entry {
            return Err(changed());
        }
        let queue = &owner.period_scans.limits;
        owner.commit_admitted(COMMAND, lease.epoch, |s| {
            lease.check(owner)?;
            let now = now_ms();
            if now >= fresh.until || Stamp::current(s)? != fresh.initial {
                return Err(changed());
            }
            let result = match (&fresh.previous, &fresh.change) {
                (Some(p), Change::Replace { .. }) => {
                    p.replace(s, &fresh.entry, &fresh.participant, &fresh.change, now)?
                }
                (Some(p), Change::Withdraw {}) => {
                    fresh
                        .entry
                        .apply(s, &p.participant(&fresh.participant), &fresh.change, now)?
                }
                (None, _) => fresh
                    .entry
                    .apply(s, &fresh.participant, &fresh.change, now)?,
                _ => return Err(changed()),
            };
            let mut reply = fresh.view("applied", &lease.id);
            reply["operationId"] = json!(result);
            lease.check(owner)?;
            if now_ms() >= fresh.until || !queue.remove(&lease.id, lease.epoch) {
                return Err(changed());
            }
            Ok(reply)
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
    let queue = &owner.period_scans.limits;
    let (lease, result) = match operation {
        Operation::Begin {
            run_id,
            scope_key,
            renewal_review,
            participant,
            change,
        } => {
            if scope_key != &format!("run:{run_id}") || participant.end_ms <= now_ms() {
                return Err(invalid());
            }
            if let Change::Set {
                limit_nano,
                reset_at_ms,
            }
            | Change::Replace {
                limit_nano,
                reset_at_ms,
            } = change
            {
                canonical_limit(limit_nano)?;
                if *reset_at_ms <= now_ms() || *reset_at_ms > participant.end_ms {
                    return Err(invalid());
                }
            }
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
            let batch = Batch::start(owner, &lease, intent, None)
                .map(|b| (b, participant.clone(), change.clone()));
            (lease, batch)
        }
        Operation::Advance { ticket, checked } => {
            let (
                lease,
                Phase::Page {
                    mut batch,
                    participant,
                    change,
                },
            ) = queue.take(
                ticket,
                epoch,
                |p| matches!(p,Phase::Page{batch,..} if batch.job.checked==*checked),
            )?
            else {
                return Err(changed());
            };
            let next = batch.advance(owner, &lease).and_then(|ok| {
                ok.then_some((batch, participant, change))
                    .ok_or_else(changed)
            });
            (lease, next)
        }
        Operation::Confirm { ticket, .. } => {
            let (lease, Phase::Offer(offer)) = queue.take(
                ticket,
                epoch,
                |p| matches!(p,Phase::Offer(o) if o.approves(operation)),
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
        Operation::Cancel { ticket } => {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if !queue.remove(ticket, epoch) {
                return Err(changed());
            }
            return Ok(json!({"status":"cancelled","ticket":ticket}));
        }
    };
    let result = (|| {
        let (batch, participant, change) = result?;
        lease.check(owner)?;
        if !(2..=MAX).contains(&batch.job.total) {
            return Err(changed());
        }
        if batch.job.checked < batch.job.total {
            let progress = batch.job.response("scanning", Some(&lease));
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            queue.publish(
                &lease,
                Phase::Page {
                    batch,
                    participant,
                    change,
                },
            )?;
            return Ok(progress);
        }
        let intent = batch.job.intent.clone();
        let turns = batch.job.total;
        let snapshot = batch.verify(owner, &lease, &intent)?;
        let proposal = Offer::build(owner, &lease, intent, participant, change, snapshot)?;
        let mut view = proposal.view("review", &lease.id);
        view["turns"] = json!(turns);
        lease.attach(&mut view, turns);
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        queue.publish(&lease, Phase::Offer(Box::new(proposal)))?;
        Ok(view)
    })();
    if result.is_err() {
        queue.remove(&lease.id, epoch);
    }
    result
}
