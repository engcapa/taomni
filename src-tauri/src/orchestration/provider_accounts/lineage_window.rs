//! Require a matching review and event for deferred activations.
//! Older immediate plans retain their original serialization and rules.
use super::{
    APPLIED, Applied, Event, OrchestrationStore, PLAN, Pending, Plan, Result, Series, hash,
    history, invalid, json, read, uuid,
};

impl Plan {
    // Detect a mismatched local schedule before freezing its contents
    // into the activation record. The private proof is checked separately.
    pub(super) fn reviewed_window(&self) -> Option<String> {
        self.window_start.map(|start| {
            let base = hash(&json!([
                "taomni.provider.reviewed-window.v1",
                start,
                self.previous,
                self.approval,
                self.scheduled_id,
                self.scheduled_seq,
                self.scheduled_at,
                self.deadline,
                self.expires,
                self.selection,
            ]));
            match &self.series {
                None => base,
                Some(series) => {
                    let reviewed = hash(&json!(["taomni.provider.series.v1", base, series]));
                    match &self.proof_location {
                        None => reviewed,
                        Some(location) => hash(&json!([
                            "taomni.provider.series.location.v1",
                            reviewed,
                            location
                        ])),
                    }
                }
            }
        })
    }
}

impl Pending {
    // A future login is ineligible until its signed start. Neither
    // the current file nor a similarly named slot proves an old review.
    pub(in super::super) fn verified_window(
        &self,
        s: &OrchestrationStore,
        provider: &str,
        now: i64,
        sequence: Option<&Series>,
    ) -> Result<bool> {
        let Some(start) = self.window_start else {
            return Ok(sequence.is_none());
        };
        let (plan, when) =
            read::<Plan>(s, &format!("{PLAN}{}", self.scheduled_id))?.ok_or_else(invalid)?;
        if plan.scheduled_id != self.scheduled_id
            || plan.selection != self.hash
            || !uuid(&self.scheduled_id)
            || plan.window_start != Some(start)
            || plan.window_review != plan.reviewed_window()
            || plan.deadline != start
            || plan.scheduled_at != when
            || when < 0
            || when >= start
            || !(start..plan.expires).contains(&now)
            || plan.series.as_ref() != sequence
            || plan.scheduled_seq <= 0
        {
            return Ok(false);
        }
        if sequence.is_some() {
            return plan.verify_series(s, provider).map(|_| true);
        }
        history(
            s,
            provider,
            plan.scheduled_seq,
            &[Event(
                plan.scheduled_seq,
                "provider.rotation_scheduled".into(),
                when,
            )],
        )?;
        Ok(true)
    }
}

// Follow only the original series, retaining the exact order of every
// appointment and actual activation. current() bounds recursion to seven.
impl Plan {
    pub(super) fn preceding(
        &self,
        store: &OrchestrationStore,
        expected: &mut Vec<Event>,
    ) -> Result<()> {
        let series = self.series.as_ref().ok_or_else(invalid)?;
        let row = series.current()?;
        if self.approval
            != hash(&json!([
                "taomni.provider.rotation-approval.v1",
                series.review
            ]))
            || !uuid(&self.scheduled_id)
            || self.scheduled_seq <= 0
            || self.window_start != Some(row.starts_at_ms)
            || self.deadline != row.starts_at_ms
            || self.expires != row.expires_at_ms
            || self.scheduled_at < series.approved_at
            || self.scheduled_at >= self.deadline
            || self.window_review != self.reviewed_window()
        {
            return Err(invalid());
        }
        if series.index == 0 {
            if series.origin != self.scheduled_id || self.scheduled_at != series.approved_at {
                return Err(invalid());
            }
        } else {
            let prior = self
                .previous
                .as_deref()
                .filter(|id| uuid(id))
                .ok_or_else(invalid)?;
            let (step, at) =
                read::<Applied>(store, &format!("{APPLIED}{prior}"))?.ok_or_else(invalid)?;
            if step.at != at
                || at != self.scheduled_at
                || step.seq >= self.scheduled_seq
                || !uuid(&step.scheduled_id)
            {
                return Err(invalid());
            }
            let (parent, when) = read::<Plan>(store, &format!("{PLAN}{}", step.scheduled_id))?
                .ok_or_else(invalid)?;
            let before = parent.series.as_ref().ok_or_else(invalid)?;
            if !series.follows(before, &step.seal)
                || parent.scheduled_id != step.scheduled_id
                || when != parent.scheduled_at
                || parent.scheduled_seq >= step.seq
                || !(parent.deadline..parent.expires).contains(&at)
                || parent.expires != self.deadline
            {
                return Err(invalid());
            }
            parent.preceding(store, expected)?;
            expected.push(Event(step.seq, "provider.rotation_applied".into(), at));
        }
        expected.push(Event(
            self.scheduled_seq,
            "provider.rotation_scheduled".into(),
            self.scheduled_at,
        ));
        Ok(())
    }

    pub(super) fn verify_series(&self, store: &OrchestrationStore, provider: &str) -> Result<()> {
        let mut expected = Vec::new();
        self.preceding(store, &mut expected)?;
        history(
            store,
            provider,
            expected.first().ok_or_else(invalid)?.0,
            &expected,
        )
    }
}
