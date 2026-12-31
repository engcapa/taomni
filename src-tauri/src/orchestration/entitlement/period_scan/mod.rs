//! Large closing periods. The client receives counts until the entire
//! budget is attributed. The service owns one revocable, short-lived job.
use super::super::{
    comparison_scan,
    scan::{Lease, MAX, PAGE, Queue, Stamp},
};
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
use verify::{Candidate, Job, Start};
use windows::local::{Scan, Terms};

pub(super) mod account;
pub(super) mod rotation;
mod verify;
pub(in crate::orchestration::billing_receipts::entitlement) mod windows;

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
    BeginSources {
        target: Subject,
        scope_key: String,
        renewal_review: String,
    },
    BeginAccountIdleWindows {
        target: Subject,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
        all_projects: bool,
        all_rotations: bool,
        include_idle_windows: bool,
        include_shared_cycles: bool,
    },
    BeginAccountSharedCycles {
        target: Subject,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
        all_projects: bool,
        all_rotations: bool,
        include_shared_cycles: bool,
    },
    BeginAccountProjectRotations {
        target: Subject,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
        all_projects: bool,
        all_rotations: bool,
    },
    BeginAccountProjects {
        target: Subject,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
        all_projects: bool,
    },
    BeginAccountRuns {
        target: Subject,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
    },
    BeginAccount {
        target: Subject,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
    },
    BeginLocal {
        target: Subject,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
    },
    Advance {
        ticket: String,
        checked: usize,
    },
    Cancel {
        ticket: String,
    },
}

use account::AccountMode;

#[derive(Clone)]
struct Intent {
    account_mode: AccountMode,
    separate: bool,
    subject: Subject,
    scope: String,
    renewal: String,
}

enum Work {
    Standard(Box<Job>),
    Local(Box<Scan>),
}

impl Work {
    fn checked(&self) -> usize {
        match self {
            Self::Standard(job) => job.checked,
            Self::Local(scan) => scan.checked(),
        }
    }
    fn progress(&self, lease: &Lease) -> Value {
        match self {
            Self::Standard(job) => job.progress(lease),
            Self::Local(scan) => scan.progress(lease),
        }
    }
}

enum Phase {
    Page(Work),
    Complete(Box<Candidate>),
}

#[derive(Default)]
pub(in crate::orchestration) struct Manager {
    periods: Queue<Phase>,
    windows: Queue<Box<windows::Job>>,
    independent: Queue<windows::independent::Phase>,
    limits: Queue<windows::independent::limits::Phase>,
    restricted: Queue<windows::independent::renewal::Phase>,
    pub(in crate::orchestration::billing_receipts::entitlement) comparisons:
        Queue<Box<comparison_scan::Job>>,
}

impl Manager {
    pub(in crate::orchestration) fn revoke(&self) {
        self.periods.revoke();
        self.windows.revoke();
        self.independent.revoke();
        self.limits.revoke();
        self.restricted.revoke();
        self.comparisons.revoke();
    }

    fn resume(&self, ticket: &str, epoch: u64, checked: usize) -> Result<(Lease, Work)> {
        let (lease, Phase::Page(job)) = self.periods.take(
            ticket,
            epoch,
            |state| matches!(state,Phase::Page(job) if job.checked()==checked),
        )?
        else {
            return Err(changed());
        };
        Ok((lease, job))
    }

    fn claim(
        &self,
        ticket: &str,
        epoch: u64,
        project_owner: bool,
    ) -> Option<(Lease, Box<Candidate>)> {
        let (lease, Phase::Complete(proposal)) = self
            .periods
            .take(ticket, epoch, |state| {
                matches!(state, Phase::Complete(candidate)
                if !candidate.scope.projects() || project_owner)
            })
            .ok()?
        else {
            return None;
        };
        Some((lease, proposal))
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
            || (request.params["subscriptionBoundary"]
                .get("localPeriod")
                .is_some()
                && principal.device_id.as_deref() != Some("local-desktop"))
        {
            return None;
        }
        let raw = request.params.get("subscriptionBoundary")?;
        let id = raw.get("batch")?.get("ticket")?.as_str()?;
        // Cross-project history and its ticket belong to the local main
        // desktop owner. Never consume a ticket under a narrower principal.
        let project_owner = principal.subject == "desktop-human"
            && principal.device_id.as_deref() == Some("local-desktop")
            && principal.run_id.is_none()
            && principal.epoch.is_none()
            && owner.is_primary_writer()
            && !owner.is_vault_locked();
        let (lease, candidate) = self.claim(id, epoch, project_owner)?;
        let checked = (|| {
            if !candidate.scope.inherited(&request.params)
                || raw != &candidate.choice
                || candidate
                    .local
                    .as_ref()
                    .is_some_and(|terms| !terms.matches(&request.params))
                || request.params["scopeKey"] != candidate.scope.scope
                || request.params["renewalReview"] != candidate.scope.renewal
            {
                return None;
            }
            let candidate = candidate.recheck(owner, &lease).ok()?;
            Some(Prepared { lease, candidate })
        })();
        if checked.is_none() {
            self.periods.remove(id, epoch);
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
        if !owner
            .period_scans
            .periods
            .remove(&self.lease.id, self.lease.epoch)
            || !self.lease.fresh(self.lease.epoch, now_ms())
            || s.conn.is_autocommit()
            || s.generation() != owner.generation()
            || self
                .candidate
                .rotation
                .as_ref()
                .is_some_and(|gate| !gate.current(s, owner.data_dir(), now_ms()))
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
    ) -> Option<(String, String, Option<Value>)> {
        let expected = &self.candidate;
        let time = s.authorization_now(now);
        if !self.lease.fresh(host.vault_epoch, time)
            || next <= time
            || scope != expected.scope.scope
            || !expected.scope.inherited(p)
            || expected
                .rotation
                .as_ref()
                .is_some_and(|gate| !gate.current(s, host.data_dir.as_deref(), time))
            || expected.reset != reset
            || expected.end != next
            || p["renewalReview"] != expected.scope.renewal
            || p["subscriptionBoundary"] != expected.choice
            || expected.local.as_ref().is_some_and(|t| !t.matches(p))
            || Stamp::current(s).ok()?.authorities != expected.version.authorities
        {
            return None;
        }
        Some((
            expected.choice["review"].as_str()?.into(),
            expected.audit.clone(),
            expected
                .local
                .as_ref()
                .map(|_| expected.response["boundary"]["receipt"].clone()),
        ))
    }
}

enum Step {
    Direct(Value),
    Page(Work),
    Ready(Box<Candidate>),
}

fn advance(owner: &OrchestrationService, lease: &Lease, work: Work) -> Result<Step> {
    let mut job = match work {
        Work::Standard(job) => job,
        Work::Local(scan) => return scan.advance(owner, lease),
    };
    if !job.advance(owner, lease)? {
        return Ok(Step::Direct(job.intent.response("absent", job.total)));
    }
    if job.checked < job.total {
        return Ok(Step::Page(Work::Standard(job)));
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
        }
        | Operation::BeginSources {
            target,
            scope_key,
            renewal_review,
        } => {
            let intent = Intent {
                account_mode: AccountMode::Unbound,
                separate: matches!(operation, Operation::BeginSources { .. }),
                subject: target.clone(),
                scope: scope_key.clone(),
                renewal: renewal_review.clone(),
            };
            let lease = {
                let _access = owner.authority_guard(COMMAND, epoch)?;
                manager.periods.begin(epoch)?
            };
            let step = Job::start(owner, &lease, intent).map(|start| match start {
                Start::Scan(job) => Step::Page(Work::Standard(job)),
                Start::Immediate(value) => Step::Direct(value),
            });
            (lease, step)
        }
        Operation::BeginAccountIdleWindows {
            target,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::BeginAccountSharedCycles {
            target,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::BeginAccountProjectRotations {
            target,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::BeginAccountProjects {
            target,
            scope_key,
            renewal_review,
            terms,
            ..
        }
        | Operation::BeginAccountRuns {
            target,
            scope_key,
            renewal_review,
            terms,
        }
        | Operation::BeginAccount {
            target,
            scope_key,
            renewal_review,
            terms,
        }
        | Operation::BeginLocal {
            target,
            scope_key,
            renewal_review,
            terms,
        } => {
            let intent = Intent::local(operation, target, scope_key, renewal_review)?;
            let lease = {
                let _guard = owner.authority_guard(COMMAND, epoch)?;
                manager.periods.begin(epoch)?
            };
            let start = Scan::start(owner, &lease, intent, terms.clone());
            (lease, start)
        }
        Operation::Advance { ticket, checked } => {
            let (lease, job) = manager.resume(ticket, epoch, *checked)?;
            let next = advance(owner, &lease, job);
            (lease, next)
        }
        Operation::Cancel { ticket } => {
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if !manager.periods.remove(ticket, epoch) {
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
                if !manager.periods.remove(&lease.id, epoch) {
                    return Err(changed());
                }
                Ok(view)
            }
            Step::Page(job) => {
                let view = job.progress(&lease);
                manager.periods.publish(&lease, Phase::Page(job))?;
                Ok(view)
            }
            Step::Ready(proposal) => {
                let s = stored.ok_or_else(changed)?;
                if proposal
                    .rotation
                    .as_ref()
                    .is_some_and(|gate| !gate.current(&s, owner.data_dir(), now_ms()))
                {
                    return Err(changed());
                }
                if Stamp::current(&s)? != proposal.version || proposal.end <= now_ms() {
                    return Err(changed());
                }
                let view = proposal.response.clone();
                manager.periods.publish(&lease, Phase::Complete(proposal))?;
                Ok(view)
            }
        }
    })();
    if result.is_err() {
        manager.periods.remove(&lease.id, epoch);
    }
    result
}
