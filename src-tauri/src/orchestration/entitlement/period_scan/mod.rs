//! Large closing periods. The client receives counts until the entire
//! budget is attributed. The service owns one revocable, short-lived job.
use super::{
    Context, Coverage, OrchestrationService, OrchestrationStore, Result, Selection, Target,
    Trigger, changed, fingerprint, invalid, scope_evidence,
};
use crate::orchestration::{
    billing_receipts::entitlement::COMMAND,
    contract::{AuthenticatedPrincipal, OrchestrationRequest},
    dispatch_cmd::DispatchHostContext,
    domain_auth,
    store::now_ms,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::time::Instant;
use verify::{Candidate, Job, Stamp, Start};

mod verify;

const MAX: usize = 1024;
const PAGE: usize = 16;
const TTL_MS: i64 = 300_000;

#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::billing_receipts::entitlement) enum Subject {
    Run { run_id: String },
    Trigger { trigger: Trigger },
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

#[derive(Clone)]
struct Intent {
    subject: Subject,
    scope: String,
    renewal: String,
}

#[derive(Clone)]
struct Lease {
    id: String,
    epoch: u64,
    issued: i64,
    since: Instant,
}

impl Lease {
    fn fresh(&self, epoch: u64, now: i64) -> bool {
        epoch == self.epoch
            && (self.issued..self.issued + TTL_MS).contains(&now)
            && self.since.elapsed().as_millis() < TTL_MS as u128
    }

    fn check(&self, owner: &OrchestrationService) -> Result<()> {
        if !self.fresh(self.epoch, now_ms()) || !owner.period_scans.current(&self.id, self.epoch) {
            return Err(changed());
        }
        let _access = owner.authority_guard(COMMAND, self.epoch)?;
        Ok(())
    }

    fn attach(&self, view: &mut Value, checked: usize) {
        view["ticket"] = json!(self.id);
        view["checked"] = json!(checked);
        view["expiresAtMs"] = json!(self.issued + TTL_MS);
    }
}

enum Phase {
    Working,
    Page(Box<Job>),
    Complete(Box<Candidate>),
}

struct Slot {
    lease: Lease,
    phase: Phase,
}

#[derive(Default)]
pub(in crate::orchestration) struct Manager(Mutex<Option<Slot>>);

impl Manager {
    pub(in crate::orchestration) fn revoke(&self) {
        if let Ok(mut slot) = self.0.lock() {
            slot.take();
        }
    }

    fn current(&self, id: &str, epoch: u64) -> bool {
        self.0.lock().is_ok_and(|slot| {
            slot.as_ref()
                .is_some_and(|active| active.lease.id == id && active.lease.epoch == epoch)
        })
    }

    fn remove(&self, id: &str, epoch: u64) -> bool {
        self.0.lock().is_ok_and(|mut slot| {
            if slot
                .as_ref()
                .is_some_and(|v| v.lease.id == id && v.lease.epoch == epoch)
            {
                slot.take();
                true
            } else {
                false
            }
        })
    }

    fn replace(&self, lease: &Lease, phase: Phase) -> Result<()> {
        let mut slot = self.0.lock().map_err(|_| changed())?;
        let active = slot
            .as_mut()
            .filter(|v| v.lease.id == lease.id && matches!(v.phase, Phase::Working))
            .ok_or_else(changed)?;
        active.phase = phase;
        Ok(())
    }

    fn begin(&self, epoch: u64) -> Result<Lease> {
        let lease = Lease {
            id: uuid::Uuid::new_v4().to_string(),
            epoch,
            issued: now_ms(),
            since: Instant::now(),
        };
        *self.0.lock().map_err(|_| changed())? = Some(Slot {
            lease: lease.clone(),
            phase: Phase::Working,
        });
        Ok(lease)
    }

    fn resume(&self, ticket: &str, epoch: u64, checked: usize) -> Result<(Lease, Box<Job>)> {
        let mut slot = self.0.lock().map_err(|_| changed())?;
        let active = slot
            .as_mut()
            .filter(|v| {
                v.lease.id == ticket
                    && v.lease.epoch == epoch
                    && matches!(&v.phase,Phase::Page(job) if job.checked==checked)
            })
            .ok_or_else(changed)?;
        let Phase::Page(job) = std::mem::replace(&mut active.phase, Phase::Working) else {
            return Err(changed());
        };
        Ok((active.lease.clone(), job))
    }

    fn claim(&self, ticket: &str, epoch: u64) -> Option<(Lease, Box<Candidate>)> {
        let mut slot = self.0.lock().ok()?;
        let active = slot.as_mut().filter(|v| {
            v.lease.id == ticket && v.lease.epoch == epoch && matches!(v.phase, Phase::Complete(_))
        })?;
        let Phase::Complete(proposal) = std::mem::replace(&mut active.phase, Phase::Working) else {
            return None;
        };
        Some((active.lease.clone(), proposal))
    }

    // Runs before the main writer transaction. No other command, window or
    // user may acquire or invalidate a ticket by guessing its payload shape.
    pub(in crate::orchestration) fn prepare(
        &self,
        owner: &OrchestrationService,
        principal: &AuthenticatedPrincipal,
        request: &OrchestrationRequest,
        epoch: u64,
    ) -> Option<Prepared> {
        if request.command != "budget.set"
            || !domain_auth::is_desktop_human(principal)
            || principal.channel != "desktop:main"
            || principal.audience != "taomni.orchestration.desktop"
        {
            return None;
        }
        let raw = request.params.get("subscriptionBoundary")?;
        let id = raw.get("batch")?.get("ticket")?.as_str()?;
        let (lease, candidate) = self.claim(id, epoch)?;
        let checked = (|| {
            if raw != &candidate.choice
                || request.params["scopeKey"] != candidate.scope.scope
                || request.params["renewalReview"] != candidate.scope.renewal
            {
                return None;
            }
            let candidate = candidate.recheck(owner, &lease).ok()?;
            Some(Prepared { lease, candidate })
        })();
        if checked.is_none() {
            self.remove(id, epoch);
        }
        checked
    }
}

pub(in crate::orchestration) struct Prepared {
    lease: Lease,
    candidate: Candidate,
}

#[derive(Clone)]
pub(in crate::orchestration) struct Approval {
    lease: Lease,
    candidate: Candidate,
}

impl Prepared {
    // Compare the final marker under the actual SQLite transaction before
    // recording this command's own idempotency row. Cancellation can win
    // until this point. No signatures are verified under the writer here.
    pub(in crate::orchestration) fn admit(
        self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
    ) -> Option<Approval> {
        if !owner.period_scans.remove(&self.lease.id, self.lease.epoch)
            || !self.lease.fresh(self.lease.epoch, now_ms())
            || s.conn.is_autocommit()
            || s.generation() != owner.generation()
            || Stamp::current(s).ok()? != self.candidate.version
        {
            return None;
        }
        Some(Approval {
            lease: self.lease,
            candidate: self.candidate,
        })
    }
}

impl Approval {
    pub(super) fn accept(
        &self,
        s: &OrchestrationStore,
        host: &DispatchHostContext,
        p: &Value,
        scope: &str,
        reset: i64,
        next: i64,
        now: i64,
    ) -> Option<(String, String)> {
        let expected = &self.candidate;
        let time = s.authorization_now(now);
        if !self.lease.fresh(host.vault_epoch, time)
            || next <= time
            || scope != expected.scope.scope
            || expected.reset != reset
            || expected.end != next
            || p["renewalReview"] != expected.scope.renewal
            || p["subscriptionBoundary"] != expected.choice
        {
            return None;
        }
        Some((
            expected.choice["review"].as_str()?.into(),
            expected.audit.clone(),
        ))
    }
}

enum Step {
    Direct(Value),
    Page(Box<Job>),
    Ready(Box<Candidate>),
}

fn advance(owner: &OrchestrationService, lease: &Lease, mut job: Box<Job>) -> Result<Step> {
    if !job.advance(owner, lease)? {
        return Ok(Step::Direct(job.intent.response("absent", job.total)));
    }
    if job.checked < job.total {
        return Ok(Step::Page(job));
    }
    let proposal = job.finish(owner, lease)?.recheck(owner, lease)?;
    Ok(Step::Ready(Box::new(proposal)))
}

pub(in crate::orchestration::billing_receipts::entitlement) fn execute(
    owner: &OrchestrationService,
    epoch: u64,
    operation: &Operation,
) -> Result<Value> {
    if owner.data_dir().is_none() {
        return Err(invalid());
    }
    let manager = &owner.period_scans;
    let (lease, step) = match operation {
        Operation::Begin {
            target,
            scope_key,
            renewal_review,
        } => {
            let intent = Intent {
                subject: target.clone(),
                scope: scope_key.clone(),
                renewal: renewal_review.clone(),
            };
            let lease = {
                let _access = owner.authority_guard(COMMAND, epoch)?;
                manager.begin(epoch)?
            };
            let step = Job::start(owner, &lease, intent).map(|start| match start {
                Start::Scan(job) => Step::Page(job),
                Start::Immediate(value) => Step::Direct(value),
            });
            (lease, step)
        }
        Operation::Advance { ticket, checked } => {
            let (lease, job) = manager.resume(ticket, epoch, *checked)?;
            let next = advance(owner, &lease, job);
            (lease, next)
        }
        Operation::Cancel { ticket } => {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if !manager.remove(ticket, epoch) {
                return Err(changed());
            }
            return Ok(json!({"status":"cancelled","ticket":ticket}));
        }
    };
    let result = (|| {
        let next = step?;
        let stored = if matches!(&next, Step::Ready(_)) {
            Some(owner.store_guard()?)
        } else {
            None
        };
        lease.check(owner)?;
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        match next {
            Step::Direct(view) => {
                if !manager.remove(&lease.id, epoch) {
                    return Err(changed());
                }
                Ok(view)
            }
            Step::Page(job) => {
                let view = job.progress(&lease);
                manager.replace(&lease, Phase::Page(job))?;
                Ok(view)
            }
            Step::Ready(proposal) => {
                let s = stored.ok_or_else(changed)?;
                if Stamp::current(&s)? != proposal.version || proposal.end <= now_ms() {
                    return Err(changed());
                }
                let view = proposal.response.clone();
                manager.replace(&lease, Phase::Complete(proposal))?;
                Ok(view)
            }
        }
    })();
    if result.is_err() {
        manager.remove(&lease.id, epoch);
    }
    result
}
