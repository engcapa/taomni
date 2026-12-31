//! Only a confirmed, live operation can publish or consume a selection. The
//! proof remains in memory. A lost response after COMMIT is not replayed.
use super::*;
use crate::orchestration::{
    admission,
    contract::{AuthenticatedPrincipal, OrchestrationRequest},
};

impl Operation {
    pub(in crate::orchestration::worker_sessions) fn publish_selected(
        &self,
        owner: &OrchestrationService,
        store: &OrchestrationStore,
        data: &mut Option<Projection>,
        projection: Projection,
    ) -> Result<()> {
        let input = self.approval.selected()?;
        let Projection::WorktreeSelection(proof) = &projection else {
            return Err(denied());
        };
        input.operation(&self.id)?;
        if proof.digest != input.digest
            || proof.operation != self.id
            || self.stop.is_cancelled()
            || data.is_some()
            || now_ms() >= self.expires
        {
            return Err(denied());
        }
        owner.with_owner_subscription(input.subscriber(), || {
            self.transition(store, "ready")?;
            *data = Some(projection);
            Ok(())
        })
    }

    pub(in crate::orchestration::worker_sessions) fn release_selected(
        &self,
        owner: &OrchestrationService,
        actor: &AuthenticatedPrincipal,
        request: &OrchestrationRequest,
        response: (u64, Value),
        consumed: bool,
    ) -> Result<(u64, Value)> {
        let approval = &self.approval;
        let input = approval.selected()?;
        // Recheck the on-disk observations after the receipt commit, then
        // the live authority, in that order. No file I/O under the write lock.
        approval.while_current(|| {
            let store = owner.store_guard()?;
            admission::authorize(&store, actor, request)?;
            approval.verify(owner, &store)?;
            approval.access.worker(actor)?;
            input.operation(&self.id)?;
            if consumed {
                self.consumed_selection(&store)?;
            } else {
                let has_data = self.data.lock().map_err(|_| denied())?.is_some();
                self.verify_bound_receipt(&store, has_data)?;
            }
            let _guard = owner.authority_guard(workspace::COMMAND, approval.access.vault)?;
            owner.with_owner_subscription(input.subscriber(), || Ok(response))
        })
    }
}

// Drop pending material promptly on window closure or replacement.
// Do not hold a manager lock while cancelling an operation in progress.
impl crate::orchestration::worker_sessions::Manager {
    pub(in crate::orchestration) fn unsubscribe_selected(&self, subscriber: &str) {
        let owned = |review: &Review| {
            review
                .selected()
                .is_ok_and(|input| input.subscriber() == subscriber)
        };
        if let Ok(mut waiting) = self.reviews.lock() {
            waiting.retain(|_, review| !owned(review));
        }
        let Ok(active) = self.active.lock() else {
            return;
        };
        let affected = active
            .values()
            .filter(|op| owned(&op.approval))
            .cloned()
            .collect::<Vec<_>>();
        drop(active);
        for operation in affected {
            operation.cancel();
        }
    }
}
