//! Renderer-facing projections never use the process-wide maintenance snapshot.
use super::DownloadManager;
use crate::browser::model::{DownloadDecision, DownloadDelta, DownloadOffer, DownloadTask};

impl DownloadManager {
    pub(crate) fn snapshot_for_window(
        &self,
        window: &str,
    ) -> (Vec<DownloadTask>, Vec<DownloadOffer>, Vec<DownloadDecision>) {
        super::offers::prune_expired(&self.inner);
        let state = self.inner.lock_state();
        (
            state
                .tasks
                .iter()
                .filter(|v| v.owner_window == window)
                .map(|v| v.record.to_task())
                .collect(),
            state
                .offers
                .iter()
                .filter(|v| v.owner_window == window)
                .map(|v| v.offer.clone())
                .collect(),
            state
                .decisions
                .iter()
                .filter(|v| v.owner_window == window)
                .map(|v| v.decision.clone())
                .collect(),
        )
    }

    /// The worker's queued owner may predate a completed handoff. Do not
    /// serialize a result to the former owner (or resurrect a removed item).
    /// Removal-only messages contain opaque IDs and clear already-delivered UI.
    pub(crate) fn delta_belongs_to(&self, window: &str, delta: &DownloadDelta) -> bool {
        let state = self.inner.lock_state();
        delta
            .task
            .as_ref()
            .is_none_or(|v| state.task(&v.id).is_some_and(|e| e.owner_window == window))
            && delta.offer.as_ref().is_none_or(|v| {
                state
                    .offer(&v.offer_id)
                    .is_some_and(|e| e.owner_window == window)
            })
            && delta.decision.as_ref().is_none_or(|v| {
                state
                    .decision(&v.decision_id)
                    .is_some_and(|e| e.owner_window == window)
            })
    }
}
