//! Read-only navigation between two existing budgets. No budget approval
//! can consume this lease. Choosing an account forces another complete read.
use super::super::AccountMode;
use super::{
    COMMAND, Intent, Job, Lease, MAX, OrchestrationService, Result, Stamp, Subject, changed,
    fingerprint, invalid, now_ms,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

// A separate writer workflow has its own scan, review and one-use approval.
// Neither a read-only ticket nor a navigation reference is a mutation permit.
#[path = "independent_funding.rs"]
mod funding;
#[path = "independent_limits.rs"]
pub(in crate::orchestration::billing_receipts::entitlement) mod limits;
#[path = "restricted_renewal.rs"]
pub(in crate::orchestration::billing_receipts::entitlement) mod renewal;
#[path = "independent_reports.rs"]
mod reports;
pub(super) use funding::Funding;
use reports::Snapshot;
#[path = "joint_predecessor.rs"]
mod joint;
use joint::Previous;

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
    },
    Recheck {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
    },
    RecheckUnused {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
    },
    RecheckInactive {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
    },
    RecheckExpiredRoster {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        #[serde(default, deserialize_with = "joint::include_ended")]
        include_ended_subscriptions: Option<bool>,
    },
    RecheckExpiredPayers {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        #[serde(default, deserialize_with = "joint::include_ended")]
        include_ended_subscriptions: Option<bool>,
    },
    RecheckLapsed {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
    },
    RecheckGroup {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
    },
    Advance {
        ticket: String,
        checked: usize,
    },
    Select {
        ticket: String,
        account_alias: String,
        reference: String,
        confirmed: bool,
    },
    Cancel {
        ticket: String,
    },
}

pub(in super::super) enum Phase {
    Scanning(Box<Batch>),
    Ready(Box<Choices>),
}

pub(in super::super) struct Choices {
    intent: Intent,
    proof: [u8; 32],
    references: BTreeMap<String, String>,
}

pub(in super::super) struct Batch {
    job: Job,
    funding: Funding,
    predecessor: Option<Previous>,
    direct: [u8; 32],
    selection: Option<(String, [u8; 32])>,
}

impl Batch {
    fn start(
        owner: &OrchestrationService,
        lease: &Lease,
        intent: Intent,
        selection: Option<(String, [u8; 32])>,
    ) -> Result<Box<Self>> {
        let job = Job::start(owner, lease, intent)?;
        let Subject::Run { run_id } = &job.intent.subject else {
            return Err(invalid());
        };
        let direct = {
            let s = owner.store_guard()?;
            lease.check(owner)?;
            funding::direct(&s, run_id)?
        };
        Ok(Box::new(Self {
            direct,
            job,
            selection,
            funding: Funding::default(),
            predecessor: None,
        }))
    }

    fn review(
        owner: &OrchestrationService,
        lease: &Lease,
        intent: Intent,
        predecessor: Option<Previous>,
    ) -> Result<Box<Self>> {
        let mut batch = Self::start(owner, lease, intent, None)?;
        batch.predecessor = predecessor;
        Ok(batch)
    }

    fn valid_total(&self) -> bool {
        let min = if self.predecessor.is_some() { 1 } else { 2 };
        (min..=MAX).contains(&self.job.total)
    }

    fn advance(&mut self, owner: &OrchestrationService, lease: &Lease) -> Result<bool> {
        self.job
            .advance_tracked(owner, lease, Some(&mut self.funding))
    }

    // A write anywhere in the profile invalidates the fast path. Re-read
    // only this run and its account evidence outside the writer transaction.
    fn verify(
        self,
        owner: &OrchestrationService,
        lease: &Lease,
        intent: &Intent,
    ) -> Result<Snapshot> {
        let mut view = Snapshot::capture(
            self.job,
            self.funding,
            self.direct,
            owner,
            lease,
            self.predecessor.as_ref(),
        )?;
        for _ in 0..2 {
            if view.initial == view.version {
                return Ok(view);
            }
            let mut replay = Self::review(owner, lease, intent.clone(), self.predecessor.clone())?;
            if !replay.valid_total() || replay.job.initial.authorities != view.initial.authorities {
                return Err(changed());
            }
            while replay.job.checked < replay.job.total {
                if !replay.advance(owner, lease)? {
                    return Err(changed());
                }
            }
            let fresh = Snapshot::capture(
                replay.job,
                replay.funding,
                replay.direct,
                owner,
                lease,
                replay.predecessor.as_ref(),
            )?;
            if fresh.proof != view.proof {
                return Err(changed());
            }
            view = fresh;
        }
        if view.initial != view.version {
            return Err(changed());
        }
        Ok(view)
    }
}

fn reference(lease: &Lease, proof: &[u8; 32], alias: &str) -> String {
    hex::encode(fingerprint(&json!([
        "taomni.subscription.open-account.v1",
        lease.id,
        proof,
        alias
    ])))
}

impl Snapshot {
    fn publish(
        mut self,
        owner: &OrchestrationService,
        lease: &Lease,
        intent: Intent,
        selection: Option<(String, [u8; 32])>,
    ) -> Result<Value> {
        let mut choices = None;
        if let Some((alias, expected)) = selection {
            if self.proof != expected {
                return Err(changed());
            }
            let route = self.routes.remove(&alias).ok_or_else(changed)?;
            self.view
                .as_object_mut()
                .ok_or_else(invalid)?
                .retain(|key, _| {
                    matches!(
                        key.as_str(),
                        "scopeKey"
                            | "renewalReview"
                            | "target"
                            | "turns"
                            | "limit"
                            | "resetAtMs"
                            | "ticket"
                            | "checked"
                            | "expiresAtMs"
                            | "asOfMs"
                    )
                });
            self.view["status"] = json!("selected");
            self.view["route"] = route;
            self.view["route"]["reference"] = json!(reference(lease, &self.proof, &alias));
        } else if !self.routes.is_empty() {
            let mut references = BTreeMap::new();
            for row in self.view["accounts"].as_array_mut().ok_or_else(changed)? {
                let alias = row["accountAlias"].as_str().ok_or_else(changed)?.to_owned();
                if self.routes.contains_key(&alias) {
                    let reference = reference(lease, &self.proof, &alias);
                    row["reference"] = json!(reference);
                    references.insert(alias, reference);
                }
            }
            choices = Some(Phase::Ready(Box::new(Choices {
                intent,
                proof: self.proof,
                references,
            })));
        }
        let queue = &owner.period_scans.independent;
        let s = owner.store_guard()?;
        lease.check(owner)?;
        let _guard = owner.authority_guard(COMMAND, lease.epoch)?;
        let now = now_ms();
        if Stamp::current(&s)? != self.version
            || self.live.is_some_and(|end| now >= end)
            || self.view["asOfMs"]
                .as_i64()
                .is_none_or(|checked| checked > now)
            || !lease.fresh(lease.epoch, now)
        {
            return Err(changed());
        }
        if let Some(next) = choices {
            queue.publish(lease, next)?;
        } else if !queue.remove(&lease.id, lease.epoch) {
            return Err(changed());
        }
        Ok(self.view)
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
    let queue = &owner.period_scans.independent;
    let (lease, current) = match operation {
        Operation::Begin {
            run_id,
            scope_key,
            renewal_review,
        }
        | Operation::Recheck {
            run_id,
            scope_key,
            renewal_review,
            ..
        }
        | Operation::RecheckUnused {
            run_id,
            scope_key,
            renewal_review,
            ..
        }
        | Operation::RecheckInactive {
            run_id,
            scope_key,
            renewal_review,
            ..
        }
        | Operation::RecheckExpiredRoster {
            run_id,
            scope_key,
            renewal_review,
            ..
        }
        | Operation::RecheckExpiredPayers {
            run_id,
            scope_key,
            renewal_review,
            ..
        }
        | Operation::RecheckLapsed {
            run_id,
            scope_key,
            renewal_review,
            ..
        }
        | Operation::RecheckGroup {
            run_id,
            scope_key,
            renewal_review,
            ..
        } => {
            let previous = match operation {
                Operation::Recheck {
                    previous_funding, ..
                } => Some(Previous::confirmed(previous_funding, None)?),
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
                Operation::RecheckExpiredRoster {
                    previous_funding,
                    previous_accounts,
                    include_ended_subscriptions,
                    ..
                } => Some(
                    Previous::expired_roster(previous_funding, *previous_accounts, None)?
                        .signed_ends(*include_ended_subscriptions)?,
                ),
                Operation::RecheckExpiredPayers {
                    previous_funding,
                    previous_accounts,
                    include_ended_subscriptions,
                    ..
                } => Some(
                    Previous::expired_payers(previous_funding, *previous_accounts, None)?
                        .signed_ends(*include_ended_subscriptions)?,
                ),
                Operation::RecheckLapsed {
                    previous_funding,
                    previous_accounts,
                    ..
                } => Some(Previous::remove_lapsed(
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
            if scope_key != &format!("run:{run_id}") {
                return Err(invalid());
            }
            let lease = {
                let _guard = owner.authority_guard(COMMAND, epoch)?;
                queue.begin(epoch)?
            };
            let intent = Intent {
                account_mode: AccountMode::Unbound,
                separate: false,
                subject: Subject::Run {
                    run_id: run_id.clone(),
                },
                scope: scope_key.clone(),
                renewal: renewal_review.clone(),
            };
            let batch = Batch::review(owner, &lease, intent, previous).map(|job| (job, true));
            (lease, batch)
        }
        Operation::Advance { ticket, checked } => {
            let (lease, Phase::Scanning(mut batch)) = queue.take(
                ticket,
                epoch,
                |state| matches!(state, Phase::Scanning(b) if b.job.checked == *checked),
            )?
            else {
                return Err(changed());
            };
            let result = batch.advance(owner, &lease).map(|ok| (batch, ok));
            (lease, result)
        }
        Operation::Select {
            ticket,
            account_alias,
            reference,
            confirmed,
        } => {
            if !*confirmed {
                return Err(invalid());
            }
            let approved = |state: &Phase| matches!(state, Phase::Ready(c) if c.references.get(account_alias) == Some(reference));
            let (lease, Phase::Ready(card)) = queue.take(ticket, epoch, approved)? else {
                return Err(changed());
            };
            let result = Batch::start(
                owner,
                &lease,
                card.intent,
                Some((account_alias.clone(), card.proof)),
            )
            .map(|job| (job, true));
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
        let (batch, available) = current?;
        lease.check(owner)?;
        let job = &batch.job;
        if !available
            || !batch.valid_total()
            || job.checked == job.total && batch.predecessor.is_none() && !batch.funding.multiple()
        {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if batch.selection.is_some() || !queue.remove(&lease.id, epoch) {
                return Err(changed());
            }
            return Ok(job.response(if job.total > MAX { "limit" } else { "absent" }, None));
        }
        if job.checked < job.total {
            let mut view = job.response("scanning", Some(&lease));
            view["selecting"] = json!(batch.selection.is_some());
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            queue.publish(&lease, Phase::Scanning(batch))?;
            return Ok(view);
        }
        let intent = job.intent.clone();
        let selected = batch.selection.clone();
        batch
            .verify(owner, &lease, &intent)?
            .publish(owner, &lease, intent, selected)
    })();
    if result.is_err() {
        queue.remove(&lease.id, epoch);
    }
    result
}
