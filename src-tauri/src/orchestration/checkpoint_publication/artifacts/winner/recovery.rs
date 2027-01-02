//! Close one expired, interrupted private publication only after proving
//! its ref is absent. Never replay an old approval, delete an object, write a
//! Git reference, or automatically submit the original save.
use super::*;

/// Keep both live permissions until SQLite COMMIT (or ROLLBACK), including on
/// Windows while the database identity is rechecked. This narrow transition
/// only touches private settings and audit_log; there is no public event.
/// Never hold these locks while acquiring the SQLite writer or waiting on Git.
pub(super) fn commit_receipt<T>(
    service: &OrchestrationService,
    subscription: &str,
    epoch: u64,
    verify: impl FnOnce(&OrchestrationStore) -> Result<()>,
    current: impl Fn() -> Result<()>,
    write: impl FnOnce(&OrchestrationStore) -> Result<T>,
) -> Result<T> {
    let mut store = service.store_guard()?;
    let mut authority = None;
    let mut owner = None;
    let outcome = store.atomic(|s| {
        // May briefly check the subscription; do not call it again once held.
        verify(s)?;
        authority = Some(service.authority_guard(COMMAND, epoch)?);
        owner = Some(service.winner_subscription_guard(subscription, epoch)?);
        current()?;
        let result = write(s)?;
        current()?; // Check again at the commit boundary, not just before SQL.
        Ok(result)
    });
    drop(owner);
    drop(authority);
    outcome
}

impl Plan<'_> {
    pub(super) fn recoverable(&self) -> Result<Receipt> {
        let s = self.ctx.service.store_guard()?;
        self.verify(&s)?;
        self.slot.interrupted(&s, now_ms())
    }

    fn recovery_scope(&self, receipt: &Receipt) -> Result<String> {
        digest(&("race.commit.v1.reconcile-absence", &self.scope, receipt))
    }

    pub(super) fn review_absence(&self, object: &str, usage: &str) -> Result<Value> {
        let prior = self.recoverable()?;
        self.inspect_sources(object)?;
        let service = self.ctx.service;
        let s = service.store_guard()?;
        self.verify(&s)?;
        let now = now_ms();
        if self.slot.interrupted(&s, now)? != prior {
            return Err(changed());
        }
        let _guard = service.authority_guard(COMMAND, self.ctx.epoch)?;
        service.with_winner_review(&self.target.subscription_id, self.ctx.epoch, |pending| {
            let offer = WinnerReview::issue(self.recovery_scope(&prior)?, now)?;
            let mut out = self.response("recoveryReady", usage);
            out["review"] = json!(offer.id);
            out["expiresAtMs"] = json!(offer.expires);
            *pending = Some(offer);
            Ok(out)
        })
    }

    pub(super) fn settle_absence(
        &self,
        object: &str,
        ticket: WinnerReview,
        usage: &str,
    ) -> Result<Value> {
        let prior = self.recoverable()?;
        let scope = self.recovery_scope(&prior)?;
        ticket.current(&scope, now_ms())?;
        self.inspect_sources(object)?;
        let service = self.ctx.service;
        let epoch = self.ctx.epoch;
        let result = publication::settle_absence(
            &self.repo,
            &self.entry,
            &self.branch,
            &self.candidate,
            &|| self.check(),
            &|finish| {
                // Git acquired all three name locks BEFORE this SQLite commit.
                // An earlier writer cannot publish while we close its receipt.
                // Store → authority → subscription is the ordinary save order;
                // never wait for a Git acknowledgement under these locks.
                commit_receipt(
                    service,
                    &self.target.subscription_id,
                    epoch,
                    |s| self.verify(s),
                    || {
                        if self.start.elapsed() >= Duration::from_secs(12) {
                            return Err(changed());
                        }
                        ticket.current(&scope, now_ms())
                    },
                    |s| self.slot.close_absent(s, &prior, now_ms()),
                )?;
                finish()
            },
        );
        self.check()?;
        if result.is_err() {
            return Ok(self.response("uncertain", usage));
        }
        // Race-free settlement does not prove continuing absence. Report
        // only a new independent observation and never repeat the operation.
        let out = self.reconcile(usage)?;
        if out["status"] == "absent" {
            Ok(self.response("recoveryClosed", usage))
        } else {
            Ok(self.response("uncertain", usage))
        }
    }
}
