//! Resolve only missing costs. Keep original, independently reported
//! amounts in TurnCosts and never add an entire gateway total to them.
#[cfg(target_os = "linux")]
use super::invalid_ledger;
use super::{OrchestrationError, OrchestrationStore, TurnCosts};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Pending(BTreeMap<String, BTreeSet<String>>);

impl Pending {
    pub(super) fn defer(&mut self, turn: String, key: String, costs: &mut TurnCosts) {
        let pending = self.0.entry(turn.clone()).or_default();
        // The gateway can supply at most sixteen distinct observations
        // per reservation. Keep a larger or inconsistent group on hold.
        if pending.len() >= 16 || key.is_empty() || !pending.insert(key) {
            costs.uncertain.insert(turn);
        }
    }

    // Only the Linux gateway can authenticate the account, dispatch and
    // response evidence. Restoring the ledger on a different platform
    // must retain the reservation for every unresolved turn.
    #[cfg(not(target_os = "linux"))]
    pub(super) fn reconcile(
        self,
        _store: &OrchestrationStore,
        _dispatch: &str,
        costs: &mut TurnCosts,
        _now: i64,
    ) -> Result<(), OrchestrationError> {
        costs.uncertain.extend(self.0.into_keys());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn reconcile(
        self,
        store: &OrchestrationStore,
        dispatch: &str,
        costs: &mut TurnCosts,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        for (turn, keys) in self.0 {
            if costs.untagged_unknown
                || costs.untagged.is_some()
                || costs.uncertain.contains(&turn)
                || costs.invalid_reported.contains(&turn)
                || costs.invoice_floor.contains_key(&turn)
                || store.has_statement(dispatch, &turn)?
            {
                costs.uncertain.insert(turn);
                continue;
            }
            let Some(amount) = store.unpriced_response_cost(dispatch, &turn, &keys, now) else {
                costs.uncertain.insert(turn);
                continue;
            };
            if turn == "turn-1" {
                costs.uses_initial_responses = true;
            }
            let known = costs.known.entry(turn).or_default();
            *known = known.checked_add(amount).ok_or_else(invalid_ledger)?;
        }
        Ok(())
    }
}
