//! A provider-only event does not identify either login. Tie the personal
//! schedule and the actual successful substitution to their original
//! selection revisions in the same transactions. Never retain credentials,
//! signed documents, account names or slot names in this private history.
use super::{Rollover, Selection, hash, instance_key, invalid, series::Series};
use crate::orchestration::{
    billing_admission::Login, contract::OrchestrationError, store::OrchestrationStore,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

#[path = "lineage_remainder.rs"]
mod remainder;
pub(in crate::orchestration) use remainder::Remainder;

#[path = "lineage_files.rs"]
mod files;
#[path = "lineage_idle.rs"]
mod idle;
#[path = "lineage_window.rs"]
mod window;
use idle::Record;
pub(in crate::orchestration) use idle::{History, Probe};
#[path = "lineage_checks.rs"]
mod checks;
use checks::{distinct, unambiguous};
pub(in crate::orchestration) use files::Guard;
#[cfg(test)]
pub(in crate::orchestration) use files::verify_files;

type Result<T> = std::result::Result<T, OrchestrationError>;
const PLAN: &str = "provider.rotation.schedule.v1.";
const APPLIED: &str = "provider.rotation.applied.v1.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    previous: Option<String>,
    approval: String,
    scheduled_id: String,
    scheduled_seq: i64,
    scheduled_at: i64,
    deadline: i64,
    expires: i64,
    selection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_start: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_review: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    series: Option<Series>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proof_location: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Applied {
    scheduled_id: String,
    seq: i64,
    at: i64,
    seal: String,
}

fn read<T: serde::de::DeserializeOwned>(
    s: &OrchestrationStore,
    key: &str,
) -> Result<Option<(T, i64)>> {
    let row: Option<(String, i64)> = s
        .conn
        .query_row(
            "SELECT CASE WHEN length(CAST(value_json AS BLOB))<=4096 THEN value_json END,updated_at
         FROM settings WHERE key=?1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|_| invalid())?;
    row.map(|(raw, time)| Ok((serde_json::from_str(&raw).map_err(|_| invalid())?, time)))
        .transpose()
}

fn put(s: &OrchestrationStore, key: &str, value: &impl Serialize, when: i64) -> Result<()> {
    if s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![
                key,
                serde_json::to_string(value).map_err(|_| invalid())?,
                when
            ],
        )
        .map_err(|_| invalid())?
        != 1
    {
        return Err(invalid());
    }
    Ok(())
}

fn selection_hash(selection: &Selection) -> String {
    hash(&json!(["taomni.provider.scheduled-login.v1", selection]))
}

pub(in super::super) fn scheduled(
    s: &OrchestrationStore,
    selection: &Selection,
    previous: Option<String>,
    approval: &str,
    now: i64,
    seq: u64,
) -> Result<()> {
    let next = selection.rotation.as_ref().ok_or_else(invalid)?;
    if next
        .window_start
        .is_some_and(|start| start != next.at_ms || start <= now || start >= next.expires)
    {
        return Err(invalid());
    }
    let mut row = Plan {
        previous,
        approval: hash(&json!(["taomni.provider.rotation-approval.v1", approval])),
        scheduled_id: selection.revision.clone(),
        scheduled_seq: i64::try_from(seq).map_err(|_| invalid())?,
        scheduled_at: now,
        deadline: next.at_ms,
        expires: next.expires,
        selection: selection_hash(selection),
        window_start: next.window_start,
        window_review: None,
        series: next.series.clone(),
        proof_location: next
            .series
            .as_ref()
            .map(|_| {
                let slot = next.next.slot.as_deref().ok_or_else(invalid)?;
                Ok::<_, OrchestrationError>(idle::locator(
                    s.generation(),
                    &selection.revision,
                    slot,
                ))
            })
            .transpose()?,
    };
    row.window_review = row.reviewed_window();
    put(s, &format!("{PLAN}{}", selection.revision), &row, now)
}

fn seal(plan: &Plan, result: &Selection, seq: i64, at: i64) -> String {
    hash(&json!([
        "taomni.provider.login-applied.v1",
        plan,
        result,
        seq,
        at
    ]))
}

pub(super) struct Pending {
    scheduled_id: String,
    hash: String,
    window_start: Option<i64>,
}

impl Pending {
    pub(super) fn from_selection(selection: &Selection) -> Self {
        Self {
            scheduled_id: selection.revision.clone(),
            hash: selection_hash(selection),
            window_start: selection.rotation.as_ref().and_then(|r| r.window_start),
        }
    }

    pub(super) fn complete(
        self,
        s: &OrchestrationStore,
        result: &Selection,
        now: i64,
        seq: u64,
    ) -> Result<Option<String>> {
        // A schedule made before this feature still activates normally.
        // It can never acquire a newly inferred historical witness.
        let Some((plan, when)) = read::<Plan>(s, &format!("{PLAN}{}", self.scheduled_id))? else {
            return if self.window_start.is_none() {
                Ok(None)
            } else {
                Err(invalid())
            };
        };
        let seq = i64::try_from(seq).map_err(|_| invalid())?;
        if plan.scheduled_id != self.scheduled_id
            || !idle::matches_location(&plan, s.generation(), &result.login)
            || plan.selection != self.hash
            || plan.window_start != self.window_start
            || plan.window_review != plan.reviewed_window()
            || when != plan.scheduled_at
            || seq <= plan.scheduled_seq
            || !(plan.deadline..plan.expires).contains(&now)
        {
            return Err(invalid());
        }
        let row = Applied {
            scheduled_id: self.scheduled_id,
            seq,
            at: now,
            seal: seal(&plan, result, seq, now),
        };
        put(s, &format!("{APPLIED}{}", result.revision), &row, now)?;
        Ok(Some(row.seal))
    }
}

// These times are derived from authenticated dispatch pins, turns and
// reports. Neither a client clock nor a displayed alias enters this check.
pub(in crate::orchestration) struct Span<'a> {
    pub login: &'a Login,
    pub first: i64,
    pub last: i64,
    pub first_claim: i64,
    pub last_claim: i64,
}

#[derive(Default)]
pub(in crate::orchestration) struct Range {
    pub scheduled: Option<i64>,
    pub activated: Option<i64>,
    pub expires: i64,
    pub window_start: Option<i64>,
    pub approval: Option<remainder::Approval>,
    pub other_claims: Option<usize>,
}

pub(in crate::orchestration) struct Chain {
    pub periods: Vec<Range>,
    pub remaining: Option<Remainder>,
    pub digest: String,
}

fn uuid(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok_and(|id| {
        id.get_version_num() == 4
            && id.get_variant() == uuid::Variant::RFC4122
            && id.to_string() == value
    })
}

fn selected(s: &OrchestrationStore, login: &Login) -> Result<(Selection, i64)> {
    let identity = &login.identity;
    let (current, at) =
        read::<Selection>(s, &super::super::key(&identity.provider))?.ok_or_else(invalid)?;
    let (latest, updated) =
        read::<crate::orchestration::billing_identity::Identity>(s, &instance_key(identity))?
            .ok_or_else(invalid)?;
    if current.profile != s.generation()
        || current.login != *login
        || current.suspended
        || !uuid(&current.revision)
        || &latest != identity
        || updated != at
    {
        return Err(invalid());
    }
    s.check_login_generation(identity)?;
    Ok((current, at))
}

#[derive(PartialEq, Eq)]
struct Event(i64, String, i64);

fn history(s: &OrchestrationStore, provider: &str, first: i64, expected: &[Event]) -> Result<()> {
    // Reserve the last row for detecting an unexpected additional event.
    if expected.len() > 14 {
        return Err(invalid());
    }
    let mut q = s
        .conn
        .prepare(
            "SELECT seq,event_type,created_at,projection_json,run_id,revision FROM events
         WHERE generation=?1 AND entity_id=?2 AND seq>=?3 AND event_type IN (
         'provider.account_selected','provider.rotation_scheduled','provider.rotation_applied',
         'provider.rotation_cancelled','provider.rotation_blocked')
         ORDER BY seq LIMIT 15",
        )
        .map_err(|_| invalid())?;
    let mut rows = q
        .query(params![s.generation(), provider, first])
        .map_err(|_| invalid())?;
    for step in expected {
        let r = rows.next().map_err(|_| invalid())?.ok_or_else(invalid)?;
        let entry = Event(
            r.get(0).map_err(|_| invalid())?,
            r.get(1).map_err(|_| invalid())?,
            r.get(2).map_err(|_| invalid())?,
        );
        if entry != *step
            || r.get::<_, String>(3).map_err(|_| invalid())?
                != json!({"provider":provider}).to_string()
            || r.get::<_, Option<String>>(4)
                .map_err(|_| invalid())?
                .is_some()
            || r.get::<_, i64>(5).map_err(|_| invalid())? != 1
        {
            return Err(invalid());
        }
    }
    if rows.next().map_err(|_| invalid())?.is_some() {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
pub(in crate::orchestration) fn review(
    s: &OrchestrationStore,
    spans: &[Span<'_>],
    now: i64,
) -> Result<Chain> {
    History::paid(spans).review(s, now)
}

fn reconcile(s: &OrchestrationStore, spans: &[Record], now: i64) -> Result<Chain> {
    distinct(spans, now)?;
    let (mut current, activated) = selected(s, &spans.last().ok_or_else(invalid)?.login)?;
    unambiguous(s, spans)?;
    let mut periods = (0..spans.len())
        .map(|_| Range::default())
        .collect::<Vec<_>>();
    let mut expected = Vec::new();
    let mut bindings = Vec::new();
    let mut sequence = remainder::Sequence::from_selected(
        s,
        &mut current,
        activated,
        now,
        &mut expected,
        &mut bindings,
    )?;
    let mut revisions = BTreeSet::new();
    let mut first = spans[0].usage.as_ref().ok_or_else(invalid)?.first_claim;
    let mut subsequent = None;
    let mut upper = now;
    for i in (1..spans.len()).rev() {
        let old = &spans[i - 1];
        let next = &spans[i];
        let (step, when) =
            read::<Applied>(s, &format!("{APPLIED}{}", current.revision))?.ok_or_else(invalid)?;
        if !uuid(&step.scheduled_id)
            || step.at != when
            || i == spans.len() - 1 && step.at != activated
            || !revisions.insert(current.revision.clone())
            || !revisions.insert(step.scheduled_id.clone())
        {
            return Err(invalid());
        }
        let (plan, created) =
            read::<Plan>(s, &format!("{PLAN}{}", step.scheduled_id))?.ok_or_else(invalid)?;
        let pending = Selection {
            profile: s.generation().into(),
            revision: step.scheduled_id.clone(),
            login: old.login.clone(),
            suspended: false,
            rotation: Some(Rollover {
                at_ms: plan.deadline,
                next: next.login.clone(),
                expires: plan.expires,
                window_start: plan.window_start,
                series: plan.series.clone(),
            }),
        };
        if plan.scheduled_id != step.scheduled_id
            || plan.selection != selection_hash(&pending)
            || plan.window_review != plan.reviewed_window()
            || plan
                .window_start
                .is_some_and(|start| start != plan.deadline)
            || step.seal != seal(&plan, &current, step.seq, step.at)
            || plan.scheduled_at != created
            || created < 0
            || created >= plan.deadline
            || step.at > upper
            || plan.expires > 8_640_000_000_000_000
            || !(plan.deadline..plan.expires).contains(&step.at)
            || plan.scheduled_seq <= 0
            || plan.scheduled_seq >= step.seq
            || !idle::matches_location(&plan, s.generation(), &next.login)
            || old
                .usage
                .as_ref()
                .is_some_and(|used| step.seq <= used.last_claim || used.last >= plan.deadline)
            || next.usage.as_ref().is_some_and(|used| {
                step.seq >= used.first_claim || used.first < step.at || used.last >= plan.expires
            })
            || periods[i].expires != 0 && periods[i].expires != plan.expires
            || i == spans.len() - 1 && now >= plan.expires
        {
            return Err(invalid());
        }
        let other_claims = if next.usage.is_none() {
            let (count, binding) = idle::verify(
                s,
                &next.login,
                &plan,
                &step,
                subsequent.ok_or_else(invalid)?,
            )?;
            bindings.push(binding);
            Some(count)
        } else {
            None
        };
        subsequent = Some(step.seq);
        periods[i] = Range {
            other_claims,
            scheduled: Some(created),
            activated: Some(step.at),
            expires: plan.expires,
            window_start: plan.window_start,
            approval: sequence.check(s, &plan, &step, &next.login)?,
        };
        periods[i - 1].expires = plan.deadline;
        bindings.push(step.seal);
        first = first.min(plan.scheduled_seq);
        upper = created;
        expected.push(Event(step.seq, "provider.rotation_applied".into(), step.at));
        expected.push(Event(
            plan.scheduled_seq,
            "provider.rotation_scheduled".into(),
            created,
        ));
        if i == 1 {
            first = sequence.include_origin(s, &plan, &mut expected, first)?;
        }
        if let Some(previous) = plan.previous {
            if !uuid(&previous) || revisions.contains(&previous) {
                return Err(invalid());
            }
            current = Selection {
                profile: s.generation().into(),
                revision: previous,
                login: old.login.clone(),
                suspended: false,
                rotation: None,
            };
        } else if i != 1 || old.login.slot.is_some() {
            return Err(invalid());
        }
    }
    expected.reverse();
    history(s, &spans[0].login.identity.provider, first, &expected)?;
    Ok(Chain {
        periods,
        remaining: sequence.remaining,
        digest: hash(&json!([
            "taomni.provider.funded-lineage.v1",
            s.generation(),
            bindings
        ])),
    })
}

#[cfg(test)]
#[path = "lineage_tests.rs"]
mod tests;
