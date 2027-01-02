//! An independent owner-requested observation. It does not advance a branch,
//! prove a historical merge, or grant authority to retry an interrupted write.
use super::*;

impl Plan<'_> {
    pub(super) fn branch_result(&self, usage: &str) -> Result<Value> {
        let service = self.ctx.service;
        let epoch = self.ctx.epoch;
        let read = || -> Result<Receipt> {
            let s = service.store_guard()?;
            self.verify(&s)?;
            self.slot.proven(&s)
        };
        let observation = (|| {
            let original = read()?;
            let name = publication::observe_branch(
                &self.repo,
                &self.entry,
                &self.branch,
                &self.candidate,
                &|| self.check(),
                &|| {
                    // Exact current artifact plus original parent/tree are
                    // rescanned under the same file and secret policy. Return
                    // no filenames, contents, other tip or checkout details.
                    objects::compare(&self.repo, &self.entry, None, View::Receipt, epoch, || {
                        self.check()
                    })?;
                    Ok(())
                },
                &|finish| {
                    let s = service.store_guard()?;
                    self.verify(&s)?;
                    if self.slot.proven(&s)? != original {
                        return Err(changed());
                    }
                    let _vault = service.authority_guard(COMMAND, epoch)?;
                    service.with_winner_review(&self.target.subscription_id, epoch, |_| {
                        if self.start.elapsed() >= Duration::from_secs(12) {
                            return Err(changed());
                        }
                        finish()
                    })
                },
            )?;
            if read()? != original {
                return Err(changed());
            }
            Ok::<_, OrchestrationError>(name)
        })();
        // Revocation is an error, not permission to release even a degraded
        // response. An inconclusive disk/ledger check cannot claim a result.
        self.check()?;
        Ok(self.response(observation.unwrap_or("uncertain"), usage))
    }
}
