//! Creating a private candidate is separate from choosing a winner,
//! previewing it and advancing the run branch. There is no caller-selected
//! path, author, Git command or destination in this protocol.
use super::*;
use candidate::Candidate;
use receipt::{Receipt, Slot};

#[path = "branch_result.rs"]
mod branch_result;
#[path = "recovery.rs"]
mod recovery;

pub(in crate::orchestration::checkpoint_publication::artifacts) enum Step<'a> {
    Review(&'a str),
    Save(&'a str, &'a str),
    ReviewRecovery(&'a str),
    Recover(&'a str, &'a str),
    Check,
    CheckBranchResult,
}

/// Exactly one outstanding offer per main-window subscription. Locking,
/// unsubscribe, service restart and replacement invalidate the old offer.
pub(in crate::orchestration) struct WinnerReview {
    id: String,
    scope: String,
    created: i64,
    expires: i64,
    start: Instant,
}

impl WinnerReview {
    fn issue(scope: String, now: i64) -> Result<Self> {
        let expires = now
            .checked_add(TTL)
            .filter(|_| now > 0)
            .ok_or_else(changed)?;
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            scope,
            created: now,
            expires,
            start: Instant::now(),
        })
    }

    fn current(&self, scope: &str, now: i64) -> Result<()> {
        if self.scope != scope
            || !(self.created..self.expires).contains(&now)
            || self.start.elapsed() >= Duration::from_millis(TTL as u64)
        {
            return Err(changed());
        }
        Ok(())
    }

    fn take(slot: &mut Option<Self>, supplied: &str) -> Result<Self> {
        if !valid_token(supplied) || !slot.as_ref().is_some_and(|review| review.id == supplied) {
            return Err(changed());
        }
        slot.take().ok_or_else(changed)
    }
}

struct Plan<'a> {
    ctx: &'a Context<'a>,
    target: &'a Target,
    base: &'a str,
    branch: String,
    repo: Repo,
    entry: Entry,
    seal: Value,
    candidate: Candidate,
    slot: Slot,
    scope: String,
    start: Instant,
}

impl<'a> Plan<'a> {
    fn open(ctx: &'a Context<'a>, target: &'a Target, base: &'a str) -> Result<Self> {
        let start = Instant::now();
        target.validate()?;
        let branch = branch::local_ref(base)?;
        let (entry, seal) = {
            let store = ctx.service.store_guard()?;
            ctx.service
                .check_race_review(&target.subscription_id, ctx.epoch)?;
            branch::verify_run(&store, ctx.run, base)?;
            target.ledger(&store, ctx.run)?
        };
        let repo = objects::repository(&entry.root)?;
        let candidate = Candidate::for_entry(&entry)?;
        // This binding is stable across a new owner subscription. The
        // approval scope below is deliberately local to a single unlock.
        let binding = digest(&(
            "race.commit.v1",
            ctx.service.generation(),
            ctx.run,
            base,
            &target.race_id,
            &target.revision,
            &target.event_seq,
            &entry,
            &seal,
            &repo,
            &candidate,
        ))?;
        let scope = digest(&(ctx.target()?, &target.subscription_id, &binding))?;
        let slot = Slot::new(&entry.dispatch, binding)?;
        let plan = Self {
            ctx,
            target,
            base,
            branch,
            repo,
            entry,
            seal,
            candidate,
            slot,
            scope,
            start,
        };
        plan.read_receipt()?;
        Ok(plan)
    }

    fn check(&self) -> Result<()> {
        if self.start.elapsed() >= Duration::from_secs(12) {
            return Err(changed());
        }
        self.ctx
            .service
            .check_race_review(&self.target.subscription_id, self.ctx.epoch)
    }

    fn verify(&self, store: &OrchestrationStore) -> Result<()> {
        self.check()?;
        branch::verify_run(store, self.ctx.run, self.base)?;
        let (entry, seal) = self.target.ledger(store, self.ctx.run)?;
        if entry != self.entry
            || seal != self.seal
            || entry.seal(store, &self.repo)? != seal
            || journal::load(store, &self.repo)?.is_some()
        {
            return Err(changed());
        }
        Ok(())
    }

    fn read_receipt(&self) -> Result<Option<Receipt>> {
        let store = self.ctx.service.store_guard()?;
        self.verify(&store)?;
        self.slot.load(&store)
    }

    fn inspect(&self, object: &str) -> Result<()> {
        if self.read_receipt()?.is_some() {
            return Err(changed());
        }
        self.inspect_sources(object)
    }

    fn inspect_sources(&self, object: &str) -> Result<()> {
        if object != self.candidate.object {
            return Err(changed());
        }
        // Reject known layout and namespace conflicts before reserving a
        // durable operation. The writer checks the same names under lock.
        publication::sources(
            &self.repo,
            &self.entry,
            &self.branch,
            &self.candidate,
            &|| self.check(),
        )?;
        // Repeat the entire file policy before each approval and save.
        let verified = objects::compare(
            &self.repo,
            &self.entry,
            Some(&self.branch),
            View::Candidate,
            self.ctx.epoch,
            || self.check(),
        )?;
        if verified.candidate.as_ref() != Some(&self.candidate) {
            return Err(changed());
        }
        Ok(())
    }

    fn response(&self, status: &str, usage: &str) -> Value {
        json!({"status":status, "candidate":self.candidate, "branchUse":usage,
            "raceId":self.target.race_id, "taskId":self.entry.task,
            "dispatchId":self.entry.dispatch, "revision":self.target.revision,
            "eventSeq":self.target.event_seq, "againstRunBase":self.base})
    }

    fn review(&self, usage: &str) -> Result<Value> {
        let service = self.ctx.service;
        let store = service.store_guard()?;
        self.verify(&store)?;
        if self.slot.load(&store)?.is_some() {
            return Err(changed());
        }
        let _guard = service.authority_guard(COMMAND, self.ctx.epoch)?;
        service.with_winner_review(&self.target.subscription_id, self.ctx.epoch, |pending| {
            let offer = WinnerReview::issue(self.scope.clone(), now_ms())?;
            let mut result = self.response("ready", usage);
            result["review"] = json!(offer.id);
            result["expiresAtMs"] = json!(offer.expires);
            *pending = Some(offer);
            Ok(result)
        })
    }

    fn submit(&self, ticket: WinnerReview, usage: &str) -> Result<Value> {
        let service = self.ctx.service;
        let epoch = self.ctx.epoch;
        let current = || {
            if self.start.elapsed() >= Duration::from_secs(12) {
                return Err(changed());
            }
            ticket.current(&self.scope, now_ms())
        };
        let intent = recovery::commit_receipt(
            service,
            &self.target.subscription_id,
            epoch,
            |s| self.verify(s),
            current,
            |s| self.slot.reserve(s, now_ms()),
        )?;
        // Lock order is writer, authority, subscription. Hold these only
        // for each short stdin write. Never wait for Git under these locks.
        let authorize = |send: &mut dyn FnMut() -> Result<()>| {
            let store = service.store_guard()?;
            self.verify(&store)?;
            if self.slot.load(&store)?.as_ref() != Some(&intent) {
                return Err(changed());
            }
            let _guard = service.authority_guard(COMMAND, epoch)?;
            service.with_winner_review(&self.target.subscription_id, epoch, |_| {
                if self.start.elapsed() >= Duration::from_secs(12) {
                    return Err(changed());
                }
                ticket.current(&self.scope, now_ms())?;
                send()
            })
        };
        let written = publication::publish(
            &self.repo,
            &self.entry,
            &self.branch,
            &self.candidate,
            &|| self.check(),
            &authorize,
        );
        self.check()?;
        if written.is_err() {
            return Ok(self.response("uncertain", usage));
        }
        recovery::commit_receipt(
            service,
            &self.target.subscription_id,
            epoch,
            |s| self.verify(s),
            current,
            |s| self.slot.confirm(s, intent, now_ms()),
        )
        .map_err(|_| unknown())?;
        Ok(self.response("saved", usage))
    }

    fn reconcile(&self, usage: &str) -> Result<Value> {
        let before = self.read_receipt()?;
        objects::compare(
            &self.repo,
            &self.entry,
            None,
            View::Receipt,
            self.ctx.epoch,
            || self.check(),
        )?;
        let present = publication::present(&self.repo, &self.candidate, &|| self.check());
        let available = matches!(present, Ok(false))
            && before.is_some()
            && self.recoverable().is_ok()
            && self.inspect_sources(&self.candidate.object).is_ok();
        let s = self.ctx.service.store_guard()?;
        self.verify(&s)?;
        let observed = self.slot.observed_status(&s, before.as_ref(), present)?;
        let ready = available
            && before.as_ref().is_some_and(|prior| {
                self.slot.interrupted(&s, now_ms()).as_ref().ok() == Some(prior)
            });
        Ok(self.response(if ready { "recoveryAvailable" } else { observed }, usage))
    }
}

pub(in crate::orchestration::checkpoint_publication::artifacts) fn save(
    ctx: &Context<'_>,
    target: &Target,
    base: &str,
    step: Step<'_>,
) -> Result<Value> {
    // Take an explicit confirmation before any disk access. Failure to
    // reopen the original checkout must not resurrect this approval.
    let ticket = match &step {
        Step::Check | Step::CheckBranchResult => None,
        Step::Review(_) | Step::ReviewRecovery(_) => {
            ctx.service
                .with_winner_review(&target.subscription_id, ctx.epoch, |pending| {
                    *pending = None;
                    Ok(None)
                })?
        }
        Step::Save(_, id) | Step::Recover(_, id) => {
            ctx.service
                .with_winner_review(&target.subscription_id, ctx.epoch, |pending| {
                    WinnerReview::take(pending, id).map(Some)
                })?
        }
    };
    let plan = Plan::open(ctx, target, base)?;
    let usage = occupancy::inspect(&plan.repo, &plan.branch, plan.entry.base.len(), &|| {
        plan.check()
    })
    .unwrap_or("unknown");
    plan.check()?;
    match step {
        Step::Check => plan.reconcile(usage),
        Step::CheckBranchResult => plan.branch_result(usage),
        Step::ReviewRecovery(object) => plan.review_absence(object, usage),
        Step::Recover(object, _) => plan.settle_absence(object, ticket.ok_or_else(changed)?, usage),
        Step::Review(object) => {
            plan.inspect(object)?;
            plan.review(usage)
        }
        Step::Save(object, _) => {
            let ticket = ticket.ok_or_else(changed)?;
            ticket.current(&plan.scope, now_ms())?;
            plan.inspect(object)?;
            plan.submit(ticket, usage)
        }
    }
}

#[cfg(test)]
#[path = "save_tests.rs"]
mod tests;
