//! Offer/decision expiry, removal deltas and window-owner re-homing (R08
//! split from `offers`; behaviour unchanged plus engine-capture cleanup).

use super::DownloadManager;
use super::state::{DecisionEntry, Inner, now_ms, owner_label};
use crate::browser::model::DownloadDelta;
use std::sync::Arc;

pub(crate) fn removal_delta(
    removed_offer: Option<String>,
    removed_decision: Option<String>,
) -> DownloadDelta {
    DownloadDelta {
        removed_offer_id: removed_offer,
        removed_decision_id: removed_decision,
        ..Default::default()
    }
}

/// Remove an expired offer (and any decisions bound to it), emitting one
/// removal delta to the owner window. Returns the removed offer ids.
pub(crate) fn prune_expired(inner: &Arc<Inner>) -> Vec<String> {
    let now = now_ms();
    let (ids, expired_engines) = {
        let mut state = inner.lock_state();
        // A task-bound route challenge has an independent lifetime and cannot
        // survive expiry, record removal or transfer to another owner.
        let stale: Vec<_> = state
            .decisions
            .iter()
            .filter(|d| {
                d.publish.is_some_and(|(version, until)| {
                    until <= now
                        || !d
                            .decision
                            .task_id
                            .as_deref()
                            .and_then(|id| state.task(id))
                            .is_some_and(|t| {
                                t.owner_window == d.owner_window
                                    && t.record.version == version
                                    && t.record.publish_pending
                            })
                }) || d.route.as_ref().is_some_and(|(_, _, until)| {
                    *until <= now
                        || !d
                            .decision
                            .task_id
                            .as_deref()
                            .and_then(|id| state.task(id))
                            .is_some_and(|t| t.owner_window == d.owner_window)
                })
            })
            .map(|d| (d.decision.decision_id.clone(), d.owner_window.clone()))
            .collect();
        if !stale.is_empty() {
            state
                .decisions
                .retain(|d| !stale.iter().any(|(id, _)| *id == d.decision.decision_id));
            for (id, owner) in stale {
                inner.emit(removal_delta(None, Some(id)), Some(&owner));
            }
        }
        let mut expired = Vec::new();
        let mut remaining = Vec::new();
        for offer in state.offers.drain(..) {
            if offer.offer.expires_at <= now {
                expired.push(offer);
            } else {
                remaining.push(offer);
            }
        }
        state.offers = remaining;
        if expired.is_empty() {
            return Vec::new();
        }
        let expired_ids: Vec<&str> = expired
            .iter()
            .map(|entry| entry.offer.offer_id.as_str())
            .collect();
        let mut removed_decisions: Vec<DecisionEntry> = Vec::new();
        let mut keep = Vec::with_capacity(state.decisions.len());
        for decision in state.decisions.drain(..) {
            if expired_ids.contains(&decision.offer_id.as_str()) {
                removed_decisions.push(decision);
            } else {
                keep.push(decision);
            }
        }
        state.decisions = keep;
        let mut ids = Vec::with_capacity(expired.len());
        let mut expired_engines = Vec::new();
        for offer in &expired {
            if let Some(transfer_id) = &offer.prepared.engine_transfer_id {
                expired_engines.push(transfer_id.clone());
            }
            let decision_ids: Vec<String> = removed_decisions
                .iter()
                .filter(|decision| decision.offer_id == offer.offer.offer_id)
                .map(|decision| decision.decision.decision_id.clone())
                .collect();
            let first = decision_ids.first().cloned();
            inner.emit(
                removal_delta(Some(offer.offer.offer_id.clone()), first),
                Some(&offer.owner_window),
            );
            for extra in decision_ids.iter().skip(1) {
                inner.emit(
                    removal_delta(None, Some(extra.clone())),
                    Some(&offer.owner_window),
                );
            }
            ids.push(offer.offer.offer_id.clone());
        }
        (ids, expired_engines)
    };
    // An expired engine-managed offer must abort its native capture and remove
    // the private temp file; a managed GET offer has no engine work to stop.
    for transfer_id in expired_engines {
        inner.cancel_engine(Some(&transfer_id));
    }
    ids
}

/// Emit removal deltas for an offer and any decisions that were bound to it.
pub(crate) fn emit_removals(
    inner: &Arc<Inner>,
    owner: &str,
    offer_id: Option<String>,
    decision_ids: Vec<String>,
) {
    let mut first = Some(decision_ids.first().cloned()).flatten();
    inner.emit(removal_delta(offer_id, first.take()), Some(owner));
    for extra in decision_ids.into_iter().skip(1) {
        inner.emit(removal_delta(None, Some(extra)), Some(owner));
    }
}

impl DownloadManager {
    pub fn owner_for_offer(&self, offer_id: &str) -> Option<String> {
        let state = self.inner.lock_state();
        state
            .offer(offer_id)
            .map(|entry| entry.owner_window.clone())
    }

    pub fn owner_for_task(&self, task_id: &str) -> Option<String> {
        let state = self.inner.lock_state();
        state.task(task_id).map(|entry| entry.owner_window.clone())
    }

    pub fn owner_for_decision(&self, decision_id: &str) -> Option<String> {
        let state = self.inner.lock_state();
        state
            .decision(decision_id)
            .map(|entry| entry.owner_window.clone())
    }

    /// Re-home pending offers/decisions and tasks when a window is closed or
    /// merged into another window. Returns the number of re-homed records.
    pub fn transfer_owner(&self, from_window: &str, to_window: &str) -> usize {
        let from = owner_label(Some(from_window));
        let to = owner_label(Some(to_window));
        if from == to {
            return 0;
        }
        let mut state = self.inner.lock_state();
        let mut moved = 0usize;
        for offer in &mut state.offers {
            if offer.owner_window == from {
                offer.owner_window = to.clone();
                offer.risk_consent = None;
                moved += 1;
            }
        }
        let revoked: Vec<_> = state
            .decisions
            .iter()
            .filter(|d| d.owner_window == from && (d.publish.is_some() || d.route.is_some()))
            .map(|d| d.decision.decision_id.clone())
            .collect();
        state
            .decisions
            .retain(|d| !revoked.contains(&d.decision.decision_id));
        if !revoked.is_empty() {
            emit_removals(&self.inner, &from, None, revoked);
        }
        for decision in &mut state.decisions {
            if decision.owner_window == from {
                decision.owner_window = to.clone();
                moved += 1;
            }
        }
        for task in &mut state.tasks {
            if task.owner_window == from {
                task.owner_window = to.clone();
                moved += 1;
            }
        }
        moved
    }
}
