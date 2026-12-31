//! A scheduled login may have expired without any managed dispatch. Only
//! bridge interior positions of a single, approved and applied series. A
//! missing invoice or claim is never converted into a zero charge.
use super::*;
use crate::orchestration::{
    billing_admission::proof_key,
    billing_identity::retired_series_proof,
    provider_accounts::{available, valid_slot},
    provider_private::private_directory,
};
use std::path::Path;

pub(super) fn locator(generation: &str, revision: &str, slot: &str) -> String {
    hash(&json!([
        "taomni.provider.retained-proof.v1",
        generation,
        revision,
        slot
    ]))
}

pub(super) fn matches_location(plan: &Plan, generation: &str, login: &Login) -> bool {
    match &plan.proof_location {
        None => true, // Legacy appointments cannot establish an idle window.
        Some(key) => {
            plan.series.is_some()
                && login.slot.as_deref().is_some_and(|slot| {
                    valid_slot(slot) && key == &locator(generation, &plan.scheduled_id, slot)
                })
        }
    }
}

#[derive(Clone)]
pub(super) struct Usage {
    pub first: i64,
    pub last: i64,
    pub first_claim: i64,
    pub last_claim: i64,
}

#[derive(Clone)]
pub(super) struct Record {
    pub login: Login,
    pub usage: Option<Usage>,
}

#[derive(Clone)]
pub(in crate::orchestration) struct History(Vec<Record>);

impl History {
    pub(in crate::orchestration) fn paid(spans: &[Span<'_>]) -> Self {
        Self(
            spans
                .iter()
                .map(|item| Record {
                    login: item.login.clone(),
                    usage: Some(Usage {
                        first: item.first,
                        last: item.last,
                        first_claim: item.first_claim,
                        last_claim: item.last_claim,
                    }),
                })
                .collect(),
        )
    }

    pub(in crate::orchestration) fn generations(&self) -> impl Iterator<Item = i64> + '_ {
        self.0.iter().map(|r| r.login.identity.generation)
    }

    pub(in crate::orchestration) fn review(
        &self,
        store: &OrchestrationStore,
        now: i64,
    ) -> Result<Chain> {
        reconcile(store, &self.0, now)
    }

    pub(in crate::orchestration) fn verify_files(
        &self,
        profile: &Path,
        chain: &Chain,
        now: i64,
        reset: i64,
        check: impl Fn() -> Result<()>,
    ) -> Result<Guard> {
        files::verify_records(profile, &self.0, chain, now, reset, check)
    }
}

// No I/O while the writer is held. Collect only references from this
// selected series, never client-supplied generations or path components.
pub(in crate::orchestration) struct Probe {
    generation: String,
    provider: String,
    history: History,
    missing: Vec<Plan>,
}

impl Probe {
    pub(in crate::orchestration) fn collect(
        store: &OrchestrationStore,
        paid: &[Span<'_>],
        now: i64,
    ) -> Result<Self> {
        let history = History::paid(paid);
        distinct(&history.0, now)?;
        let first = &history.0[0].login.identity;
        let newest = &history.0.last().ok_or_else(invalid)?.login;
        let (mut active, at) = selected(store, newest)?;
        remainder::Sequence::from_selected(store, &mut active, at, now, &mut vec![], &mut vec![])?;
        let mut cursor = active.revision;
        let mut missing = Vec::new();
        let mut next = None;
        // Each approved operation has at most seven successor windows.
        for _ in 0..super::super::super::series::MAX_WINDOWS {
            if !uuid(&cursor) {
                return Err(invalid());
            }
            let (step, time) =
                read::<Applied>(store, &format!("{APPLIED}{cursor}"))?.ok_or_else(invalid)?;
            if step.at != time || time > now || !uuid(&step.scheduled_id) {
                return Err(invalid());
            }
            let (plan, created) = read::<Plan>(store, &format!("{PLAN}{}", step.scheduled_id))?
                .ok_or_else(invalid)?;
            let series = plan.series.as_ref().ok_or_else(invalid)?;
            let row = series.current()?;
            let id: i64 = row.credential_generation.parse().map_err(|_| invalid())?;
            if plan.scheduled_at != created
                || plan.scheduled_id != step.scheduled_id
                || plan.window_review != plan.reviewed_window()
                || plan.window_start != Some(row.starts_at_ms)
                || plan.deadline != row.starts_at_ms
                || plan.expires != row.expires_at_ms
                || !(plan.deadline..plan.expires).contains(&time)
                || row.credential_generation != id.to_string()
                || match next {
                    None => id != newest.identity.generation,
                    Some(later) => id >= later,
                }
            {
                return Err(invalid());
            }
            if id <= first.generation {
                break;
            }
            let initial = series.index == 0;
            next = Some(id);
            if !initial {
                cursor = plan.previous.clone().ok_or_else(invalid)?;
            }
            if !history.generations().any(|paid| paid == id) {
                if plan.proof_location.is_none() || plan.expires > now {
                    return Err(invalid());
                }
                missing.push(plan);
            }
            if initial {
                break;
            }
        }
        if missing.is_empty() || missing.len() + paid.len() > 8 {
            return Err(invalid());
        }
        Ok(Self {
            provider: first.provider.clone(),
            generation: store.generation().to_owned(),
            history,
            missing,
        })
    }

    // Read only a signed document that can be located by its original
    // schedule. The retired credential itself is neither read nor required.
    pub(in crate::orchestration) fn open(
        mut self,
        profile: &Path,
        now: i64,
        check: impl Fn() -> Result<()>,
    ) -> Result<History> {
        check()?;
        let slots = available(profile, &self.provider)?;
        for plan in self.missing {
            check()?;
            let key = plan.proof_location.as_deref().ok_or_else(invalid)?;
            let mut matches = slots
                .iter()
                .flatten()
                .filter(|slot| locator(&self.generation, &plan.scheduled_id, slot) == key);
            let slot = matches.next().ok_or_else(invalid)?;
            if matches.next().is_some()
                || !valid_slot(slot)
                || crate::orchestration::model_gateway::reserved_slot(Some(slot))
            {
                return Err(invalid());
            }
            let dir = profile
                .join("provider-login")
                .join(&self.provider)
                .join("accounts")
                .join(slot);
            private_directory(&dir)?;
            let (identity, witness) = retired_series_proof(
                &dir.join("credential.json"),
                plan.deadline,
                plan.expires,
                now,
            )?;
            let login = Login {
                identity,
                witness,
                slot: Some(slot.clone()),
                ceiling: None,
            };
            let row = plan.series.as_ref().ok_or_else(invalid)?.current()?;
            if row.slot_ref != super::super::reference(&self.generation, &login)
                || row.credential_generation != login.identity.generation.to_string()
            {
                return Err(invalid());
            }
            self.history.0.push(Record { login, usage: None });
        }
        check()?;
        self.history
            .0
            .sort_by_key(|item| item.login.identity.generation);
        distinct(&self.history.0, now)?;
        Ok(self.history)
    }
}

// Re-run at review, admission and commit. In addition to the exact slot
// witness and period boundaries, require either no claims in the interval
// or an independent, pinned dispatch belonging to a different login.
pub(super) fn verify(
    store: &OrchestrationStore,
    login: &Login,
    plan: &Plan,
    applied: &Applied,
    next: i64,
) -> Result<()> {
    if applied.seq >= next || plan.series.is_none() || plan.proof_location.is_none() {
        return Err(invalid());
    }
    let id = &login.identity;
    let key = proof_key(id)?;
    let clean: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3)
         AND NOT EXISTS(SELECT 1 FROM automation_billing_pins WHERE proof_key=?4)
         AND NOT EXISTS(
             SELECT 1 FROM (
                 SELECT identity_json FROM dispatch_billing_pins
                 UNION ALL SELECT identity_json FROM billing_identities
             )
             WHERE json_extract(identity_json,'$.provider')=?5
               AND json_extract(identity_json,'$.issuer')=?6
               AND json_extract(identity_json,'$.instance')=?7
               AND (json_type(identity_json,'$.generation') IS NOT 'integer'
                 OR json_extract(identity_json,'$.generation')=?8)
         )
         AND NOT EXISTS (
             SELECT 1 FROM events e
             WHERE e.generation=?9 AND e.seq>?10 AND e.seq<?11
               AND e.event_type IN ('dispatch.claimed','dispatch.resumed')
               AND NOT EXISTS (SELECT 1 FROM dispatch_billing_pins p
                   WHERE p.dispatch_id=e.entity_id AND p.profile_generation=?9
                     AND json_type(p.identity_json,'$.generation')='integer'
                     AND json_type(p.identity_json,'$.issuer')='text'
                     AND json_type(p.identity_json,'$.instance')='text'
                     AND json_type(p.identity_json,'$.provider')='text')
         )
         AND NOT EXISTS (
             SELECT 1 FROM dispatches d
             WHERE d.created_at>=?3 AND d.created_at<?12
               AND NOT EXISTS (SELECT 1 FROM dispatch_billing_pins p
                   WHERE p.dispatch_id=d.id AND p.profile_generation=?9)
         )",
            params![
                format!("provider.witness.v1.{key}"),
                json!(login.witness).to_string(),
                applied.at,
                key,
                id.provider,
                id.issuer,
                id.instance,
                id.generation,
                store.generation(),
                applied.seq,
                next,
                plan.expires
            ],
            |row| row.get(0),
        )
        .map_err(|_| invalid())?;
    if !clean {
        return Err(invalid());
    }
    Ok(())
}
