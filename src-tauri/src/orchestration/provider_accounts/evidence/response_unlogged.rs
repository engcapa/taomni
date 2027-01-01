//! A preview for a held turn with no attributed log. This path never
//! emits settled record keys or substitutes a receipt for a missing log.
use super::{
    LIMIT, Observed, OrchestrationStore, Request, ResponseCounts, Value, Windows, json,
    pricing_authority,
};
use rusqlite::params;

impl Windows {
    pub(in super::super) fn estimate(
        store: &OrchestrationStore,
        dispatch: &str,
        observations: &[Observed],
        now: i64,
    ) -> Option<Value> {
        if !(1..=LIMIT).contains(&observations.len()) {
            return None;
        }
        // An unassigned or conflicting log may describe this very request.
        // Do not present a gateway-only estimate in its place. An aborted,
        // in-flight or lost response also rules out a whole-turn amount.
        let complete: bool = store
            .conn
            .query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM usage_records WHERE dispatch_id=?1)
                AND NOT EXISTS (
                    SELECT 1 FROM effects e
                    LEFT JOIN model_response_usage m ON m.operation_id=e.operation_id
                    LEFT JOIN dispatches d ON d.id=e.dispatch_id
                    WHERE e.dispatch_id=?1 AND e.kind='model.request'
                      AND (d.id IS NULL OR d.task_id<>e.task_id OR e.state<>'confirmed'
                        OR m.operation_id IS NULL OR m.provider<>'codex'
                        OR m.dispatch_id<>e.dispatch_id OR m.profile_generation<>?2
                        OR m.epoch NOT BETWEEN 1 AND d.epoch
                        OR e.created_at NOT BETWEEN d.created_at AND e.updated_at
                        OR e.updated_at>?3))",
                params![dispatch, store.generation(), now],
                |row| row.get(0),
            )
            .ok()?;
        if !complete
            || super::super::detached(store, dispatch, |_, id, _| {
                Ok(observations.iter().any(|m| m.reference == id))
            })
            .ok()?
        {
            return None;
        }
        let mut windows = Self::default();
        let mut lookup = store
            .conn
            .prepare_cached("SELECT pricing_version FROM usage_pricing_windows WHERE id=?1")
            .ok()?;
        for measured in observations {
            let id = measured.pinned.filter(|id| *id > 0)?;
            let version: String = lookup.query_row([id], |row| row.get(0)).ok()?;
            let request = Request::from_meter(measured, version, now)?;
            windows.0.entry(id).or_default().push(request);
        }
        let quote = windows.finish(store, observations.len())?;
        let mut view = json!({});
        quote.project(&mut view);
        Some(view)
    }
}

impl Request {
    fn from_meter(m: &Observed, version: String, now: i64) -> Option<Self> {
        if !pricing_authority::signed(&version)
            || m.sent < 0
            || m.received < m.sent
            || m.received > now
            || m.reasoning? > m.output?
        {
            return None;
        }
        // Responses includes reads and writes in total input and reasoning
        // inside output. Missing counter details cannot imply a zero.
        let cached = m.cached?;
        let writes = m.writes?;
        let ordinary = m.input?.checked_sub(cached)?.checked_sub(writes)?;
        let counts = ResponseCounts {
            tier: m.tier?,
            ordinary: ordinary.into(),
            cached: cached.into(),
            writes: writes.into(),
            lifetimes: m.lifetimes,
            output: m.output?.into(),
        };
        Some(Self {
            key: m.reference.clone(),
            pinned_at_dispatch: true,
            version,
            model: m.model.clone(),
            sent: m.sent,
            received: m.received,
            observed: m.received,
            counts,
        })
    }
}
