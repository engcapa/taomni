//! Exit, network-change and pending engine-offer cleanup (R08 split from the
//! manager's lifecycle entry points; behaviour preserved).

use super::state::OfferEntry;
use super::{DownloadManager, offers, transfer};
use crate::browser::model::{BrowserError, DownloadTransport};
use std::sync::atomic::Ordering;

impl DownloadManager {
    /// Pause every active task and flush the journal, waiting for workers to
    /// confirm (and for any in-flight verify/publish to finish). Called before
    /// process exit; does not cancel or delete partials.
    pub fn prepare_exit(&self) -> Result<(), BrowserError> {
        transfer::pause_all_active(&self.inner, false);
        self.cancel_engine_offers();
        let state = self.inner.lock_state();
        self.inner.persist(&state)
    }

    /// Network settings changed: pause active tasks, mark `routeChanged` on
    /// tasks that will resume on the new route and write the journal. Nothing
    /// is resumed automatically.
    pub fn on_network_changed(&self) -> Result<(), BrowserError> {
        transfer::pause_all_active(&self.inner, true);
        // Pending engine captures may still be fetching on the old egress:
        // abort and remove them (and their decisions) so the user re-initiates
        // under the new policy. Managed GET offers have sent nothing yet.
        self.cancel_engine_offers();
        let state = self.inner.lock_state();
        self.inner.persist(&state)
    }

    /// Stop the service: in-flight workers are paused (network stopped, partial
    /// retained and journaled), no partial is deleted and no new task may be
    /// created afterwards.
    pub fn shutdown(&self) {
        self.inner.shutdown.store(true, Ordering::Release);
        transfer::pause_all_active(&self.inner, false);
        self.cancel_engine_offers();
        let state = self.inner.lock_state();
        self.inner.persist_best_effort(&state);
    }

    /// Abort every engine-managed capture still waiting for a save-path
    /// choice. Engine offers are removed with their overwrite decisions; a
    /// managed GET offer is kept (it has no live native transfer).
    fn cancel_engine_offers(&self) {
        let mut transfers = Vec::new();
        {
            let mut state = self.inner.lock_state();
            let mut kept = Vec::with_capacity(state.offers.len());
            let mut removed: Vec<OfferEntry> = Vec::new();
            for offer in state.offers.drain(..) {
                if offer.prepared.transport == DownloadTransport::EngineManaged {
                    removed.push(offer);
                } else {
                    kept.push(offer);
                }
            }
            state.offers = kept;
            if removed.is_empty() {
                return;
            }
            let removed_ids: Vec<String> = removed
                .iter()
                .map(|offer| offer.offer.offer_id.clone())
                .collect();
            let mut removed_decisions = Vec::new();
            let mut keep_decisions = Vec::with_capacity(state.decisions.len());
            for decision in state.decisions.drain(..) {
                if removed_ids.iter().any(|id| id == &decision.offer_id) {
                    removed_decisions.push(decision);
                } else {
                    keep_decisions.push(decision);
                }
            }
            state.decisions = keep_decisions;
            for offer in &removed {
                if let Some(transfer_id) = offer.prepared.engine_transfer_id.clone() {
                    transfers.push(transfer_id);
                }
                let decision_ids: Vec<String> = removed_decisions
                    .iter()
                    .filter(|decision| decision.offer_id == offer.offer.offer_id)
                    .map(|decision| decision.decision.decision_id.clone())
                    .collect();
                offers::emit_removals(
                    &self.inner,
                    &offer.owner_window,
                    Some(offer.offer.offer_id.clone()),
                    decision_ids,
                );
            }
        }
        for transfer_id in transfers {
            self.inner.cancel_engine(Some(&transfer_id));
        }
    }
}
