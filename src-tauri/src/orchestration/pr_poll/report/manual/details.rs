//! Only the original owner may read a previously approved, complete
//! observation. No follow-up page makes another network call.
use super::*;
use std::sync::Weak;

impl Engine {
    pub(super) fn expire(&self, owner: Weak<OrchestrationService>, ticket: String) {
        let remaining = {
            let Ok(slot) = self.session.lock() else {
                return;
            };
            let Some(Session {
                binding,
                stage: Stage::Available(outcome),
            }) = slot.as_ref()
            else {
                return;
            };
            if binding.ticket != ticket {
                return;
            }
            outcome.expires.saturating_sub(now_ms()).clamp(0, MAX_AGE) as u64
        };
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(remaining)).await;
            if let Some(owner) = owner.upgrade() {
                owner.pr_reports.1.retire(&ticket);
            }
        });
    }

    pub(super) fn retire(&self, ticket: &str) {
        if let Ok(mut slot) = self.session.lock()
            && slot.as_ref().is_some_and(|s| {
                s.binding.ticket == ticket && matches!(s.stage, Stage::Available(_))
            })
        {
            *slot = None;
        }
    }

    pub(super) fn details(
        &self,
        owner: &OrchestrationService,
        target: &Target,
        epoch: u64,
        ticket: &str,
        category: feedback::Kind,
        offset: usize,
        credential: &Credential,
    ) -> Result<Value> {
        let store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut state = self.session.lock().map_err(|_| stale())?;
        let now = now_ms();
        let Some(Session {
            binding,
            stage: Stage::Available(outcome),
        }) = state.as_ref()
        else {
            return Err(stale());
        };
        if !binding.feedback || !binding.matches(target, epoch, ticket) {
            return Err(stale());
        }
        let result = binding
            .current(&store, &outcome.route.choice, now)
            .and_then(|()| credential.check(binding))
            .and_then(|()| {
                outcome.route.while_current(|| {
                    let item = &outcome.item;
                    if now < item.at
                        || now >= outcome.expires
                        || item.epoch != epoch
                        || item.ticket != ticket
                        || item.head != binding.link.head
                        || item.revision != binding.link.revision
                    {
                        return Err(stale());
                    }
                    let data = item
                        .summary
                        .feedback
                        .as_ref()
                        .and_then(|v| v.page(category, offset))
                        .ok_or_else(stale)?;
                    Ok(
                        json!({"status":"feedback","target":target,"ticket":ticket,"head":item.head,
                    "observedAtMs":item.at,"expiresAtMs":outcome.expires,"feedback":data}),
                    )
                })?
            });
        if result.is_err() {
            *state = None;
        }
        result
    }
}
