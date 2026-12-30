//! A prepared next step must be the unmodified continuation of an actual
//! switch, not a second vote or a new login. Renewal cannot reach into it.
//! This file reads only the ledger. It never opens a future credential.
use super::*;

#[derive(Clone)]
pub(in crate::orchestration) struct Remainder {
    provider: String,
    digest: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration) struct Approval {
    pub approved_at_ms: i64,
    pub position: usize,
    pub total: usize,
}

struct Previous {
    selection: Selection,
    stamp: Remainder,
    event: Event,
    series: Series,
}

fn inspect(s: &OrchestrationStore, mut current: Selection, at: i64, now: i64) -> Result<Previous> {
    let provider = current.login.identity.provider.clone();
    let (plan, created) =
        read::<Plan>(s, &format!("{PLAN}{}", current.revision))?.ok_or_else(invalid)?;
    let series = plan.series.as_ref().ok_or_else(invalid)?;
    let row = series.current()?;
    let change = current.rotation.as_ref().ok_or_else(invalid)?;
    if series.index == 0
        || !uuid(&current.revision)
        || current.profile != s.generation()
        || current.suspended
        || plan.scheduled_id != current.revision
        || plan.selection != selection_hash(&current)
        || change.series.as_ref() != Some(series)
        || change.at_ms != row.starts_at_ms
        || change.window_start != Some(row.starts_at_ms)
        || change.expires != row.expires_at_ms
        || row.slot_ref != super::super::reference(s.generation(), &change.next)
        || row.credential_generation != change.next.identity.generation.to_string()
        || at != created
        || !(at..plan.deadline).contains(&now)
    {
        return Err(invalid());
    }
    plan.verify_series(s, &provider)?;
    let earlier = &series.windows[series.index - 1];
    if earlier.slot_ref != super::super::reference(s.generation(), &current.login)
        || earlier.credential_generation != current.login.identity.generation.to_string()
        || earlier.expires_at_ms != plan.deadline
    {
        return Err(invalid());
    }
    let (latest, updated) = read::<crate::orchestration::billing_identity::Identity>(
        s,
        &instance_key(&current.login.identity),
    )?
    .ok_or_else(invalid)?;
    if latest != current.login.identity || updated != at {
        return Err(invalid());
    }
    s.check_login_generation(&latest)?;
    let prior = plan.previous.as_ref().ok_or_else(invalid)?;
    current.revision = prior.clone();
    current.rotation = None;
    let (applied, observed) =
        read::<Applied>(s, &format!("{APPLIED}{prior}"))?.ok_or_else(invalid)?;
    let (original, _) =
        read::<Plan>(s, &format!("{PLAN}{}", applied.scheduled_id))?.ok_or_else(invalid)?;
    if observed != at || applied.seal != seal(&original, &current, applied.seq, applied.at) {
        return Err(invalid());
    }
    Ok(Previous {
        selection: current,
        stamp: Remainder {
            provider,
            digest: hash(&json!([
                "taomni.provider.reserved-series.v1",
                s.generation(),
                plan,
                applied
            ])),
        },
        event: Event(
            plan.scheduled_seq,
            "provider.rotation_scheduled".into(),
            created,
        ),
        series: series.clone(),
    })
}

impl Remainder {
    // Recheck in the existing admission and commit transactions. The
    // comparison does not rely on a global database version alone.
    pub(in crate::orchestration) fn current(&self, s: &OrchestrationStore, now: i64) -> bool {
        let Ok(Some((selected, at))) =
            read::<Selection>(s, &super::super::super::key(&self.provider))
        else {
            return false;
        };
        inspect(s, selected, at, now)
            .is_ok_and(|p| p.stamp.digest == self.digest && p.stamp.provider == self.provider)
    }
}

pub(super) struct Sequence {
    pub remaining: Option<Remainder>,
    later: Option<Series>,
}

impl Sequence {
    pub(super) fn from_selected(
        s: &OrchestrationStore,
        current: &mut Selection,
        at: i64,
        now: i64,
        expected: &mut Vec<Event>,
        bindings: &mut Vec<String>,
    ) -> Result<Self> {
        if current.rotation.is_none() {
            return Ok(Self {
                remaining: None,
                later: None,
            });
        }
        let previous = inspect(
            s,
            Selection {
                profile: current.profile.clone(),
                revision: current.revision.clone(),
                login: current.login.clone(),
                suspended: current.suspended,
                rotation: current.rotation.take(),
            },
            at,
            now,
        )?;
        expected.push(previous.event);
        bindings.push(previous.stamp.digest.clone());
        *current = previous.selection;
        Ok(Self {
            remaining: Some(previous.stamp),
            later: Some(previous.series),
        })
    }

    // The first paid login in a new local period may itself have been
    // activated by the same series. Require the original appointment and
    // all previous events without billing an earlier period a second time.
    pub(super) fn include_origin(
        &self,
        s: &OrchestrationStore,
        plan: &Plan,
        events: &mut Vec<Event>,
        first: i64,
    ) -> Result<i64> {
        if self.later.as_ref().is_none_or(|seq| seq.index == 0) {
            return Ok(first);
        }
        let mut prefix = Vec::new();
        plan.preceding(s, &mut prefix)?;
        if prefix.pop().as_ref() != events.last() {
            return Err(invalid());
        }
        let start = prefix.first().ok_or_else(invalid)?.0;
        events.extend(prefix.into_iter().rev());
        Ok(first.min(start))
    }

    pub(super) fn check(
        &mut self,
        store: &OrchestrationStore,
        plan: &Plan,
        step: &Applied,
        login: &Login,
    ) -> Result<Option<Approval>> {
        let later = self.later.take();
        let Some(series) = plan.series.as_ref() else {
            if later.is_some_and(|s| s.index != 0) {
                return Err(invalid());
            }
            return Ok(None);
        };
        let row = series.current()?;
        if row.slot_ref != super::super::reference(store.generation(), login)
            || row.credential_generation != login.identity.generation.to_string()
            || plan.window_start != Some(row.starts_at_ms)
            || plan.expires != row.expires_at_ms
            || series.approved_at > plan.scheduled_at
            || (series.index == 0
                && (series.approved_at != plan.scheduled_at || series.origin != plan.scheduled_id))
        {
            return Err(invalid());
        }
        let next = later.as_ref().filter(|s| s.index > 0);
        if series.index + 1 < series.windows.len() {
            if !next.is_some_and(|s| s.follows(series, &step.seal)) {
                return Err(invalid());
            }
        } else if next.is_some() {
            return Err(invalid());
        }
        self.later = Some(series.clone());
        Ok(Some(Approval {
            approved_at_ms: series.approved_at,
            position: series.index + 1,
            total: series.windows.len(),
        }))
    }
}
