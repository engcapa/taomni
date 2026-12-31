//! The account view can preview a reference before a worker exits. Budget
//! reconciliation has additional finality and completeness requirements.
use super::{Identity, Key, OrchestrationStore, gateway, params, rows};
use std::collections::BTreeSet;

impl OrchestrationStore {
    // Use this only inside the original reservation transaction. A missing
    // proof leaves the affected turn on hold. No caller can supply a rate,
    // count, tier, identity, measurement or precomputed aggregate.
    pub(in crate::orchestration) fn unpriced_response_cost(
        &self,
        dispatch: &str,
        turn: &str,
        pending: &BTreeSet<String>,
        now: i64,
    ) -> Option<u128> {
        if pending.is_empty() || pending.len() > 16 {
            return None;
        }
        let key = Key {
            dispatch: dispatch.into(),
            turn: turn.into(),
        };
        // Each confirmed request needs a measurement from the same dispatch
        // and a completed effect. A missing result anywhere on this dispatch
        // cannot be assigned to an unrelated reservation by elimination.
        let raw: String = self.conn.query_row(
            "SELECT p.identity_json FROM dispatches d JOIN dispatch_billing_pins p
              ON p.dispatch_id=d.id AND p.epoch=1 AND p.profile_generation=?2
             WHERE d.id=?1 AND d.environment_id='local' AND d.state='settled'
               AND d.slot_held=0 AND d.submission='accepted'
               AND d.settled_at BETWEEN d.created_at AND ?3
               AND p.verified_at_ms BETWEEN 0 AND d.settled_at
               AND NOT EXISTS (
                 SELECT 1 FROM effects e LEFT JOIN model_response_usage m ON m.operation_id=e.operation_id
                 WHERE e.dispatch_id=d.id AND e.kind='model.request'
                   AND (e.state<>'confirmed' OR e.task_id<>d.task_id OR m.operation_id IS NULL
                     OR m.dispatch_id<>d.id OR m.provider<>'codex' OR m.profile_generation<>?2
                     OR m.epoch NOT BETWEEN 1 AND d.epoch
                     OR e.created_at NOT BETWEEN d.created_at AND e.updated_at
                     OR e.updated_at>d.settled_at))",
            params![dispatch, self.generation(), now],
            |r| r.get(0),
        ).ok()?;
        let selected: Identity = serde_json::from_str(&raw).ok()?;
        if selected.provider != "codex" {
            return None;
        }
        let (original, bound) = rows::original(self, &key, &selected, now).ok()?;
        if !bound || original != selected {
            return None;
        }
        let (records, unassigned) = rows::usage(self, &key).ok()?;
        if unassigned || !(1..=16).contains(&records) {
            return None;
        }
        let quote = gateway::read(self, &key, &original, gateway::Basis::ConfirmedLogs)
            .ok()??
            .quote?;
        if quote.observed_through > now || quote.amounts.len() != records as usize {
            return None;
        }
        pending.iter().try_fold(0_u128, |total, key| {
            total.checked_add(*quote.amounts.get(key)?)
        })
    }
}
