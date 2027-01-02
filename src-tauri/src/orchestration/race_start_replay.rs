//! Reconstruct a committed creation receipt without opening or inspecting a checkout.
use super::*;
use crate::orchestration::contract::AuthenticatedPrincipal;

impl Start {
    pub(in crate::orchestration) fn replay(
        &self,
        store: &OrchestrationStore,
        principal: &AuthenticatedPrincipal,
        request: &str,
        cached: &Value,
    ) -> Result<()> {
        let race = cached["raceId"].as_str().ok_or_else(stale)?;
        // The caller has already checked the original argument hash. Bind
        // the receipt to the entity and transaction that created it, even
        // when a second race has exactly the same inputs.
        let projection: String = store
            .conn
            .query_row(
                "SELECT e.projection_json FROM idempotency_keys k
             JOIN races r ON r.race_id=k.entity_ref AND r.created_at=k.created_at
             JOIN events e ON e.generation=k.generation AND e.run_id=r.run_id
               AND e.entity_id=r.race_id AND e.created_at=r.created_at
             WHERE k.generation=?1 AND k.principal_id=?2 AND k.request_id=?3
               AND k.command='race.create' AND k.state='committed' AND k.entity_ref=?4
               AND r.run_id=?5 AND r.objective=?6 AND e.event_type='race.created'
               AND e.revision=1 AND e.seq>0
               AND NOT EXISTS (SELECT 1 FROM events x WHERE x.generation=e.generation
                 AND x.entity_id=e.entity_id AND x.event_type=e.event_type AND x.seq<>e.seq)",
                params![
                    store.generation(),
                    format!("{}:{}", principal.channel, principal.subject),
                    request,
                    race,
                    self.run,
                    self.objective
                ],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| store_err("verify committed race creation", e))?
            .ok_or_else(stale)?;
        let event = serde_json::from_str::<Value>(&projection).map_err(|_| stale())?;
        if event != json!({"raceId":race,"contestantCount":self.models.len()}) {
            return Err(stale());
        }
        let contestants = load_race_contestants(store, race)?;
        let routes = models::resolve(&self.models)?;
        if contestants.len() != routes.len() {
            return Err(stale());
        }
        let limit = self.limit.to_string();
        for (member, model) in contestants.iter().zip(routes) {
            if member.model_id != model.label()
                || member.provider_default != model.is_default()
                || member.provider_instance != model.provider()
                || member.budget_limit_nano != limit
            {
                return Err(stale());
            }
        }
        selection::registered(store, race, &self.run, None, &contestants)?;
        let original = CreatedRace {
            race_id: race.to_owned(),
            run_id: self.run.clone(),
            contestants,
        };
        // Compare the complete wire object. Only legacy callers ever
        // received paths, and no cached object can introduce extra fields.
        if self.receipt(&original)? != *cached {
            return Err(stale());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "race_start_replay_tests.rs"]
mod tests;
