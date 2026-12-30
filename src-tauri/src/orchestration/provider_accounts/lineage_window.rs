//! Require a matching review and event for deferred activations.
//! Older immediate plans retain their original serialization and rules.
use super::{
    Event, OrchestrationStore, PLAN, Pending, Plan, Result, hash, history, invalid, json, read,
    uuid,
};

impl Plan {
    // Detect a mismatched local schedule before freezing its contents
    // into the activation record. The private proof is checked separately.
    pub(super) fn reviewed_window(&self) -> Option<String> {
        self.window_start.map(|start| {
            hash(&json!([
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
            ]))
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
    ) -> Result<bool> {
        let Some(start) = self.window_start else {
            return Ok(true);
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
            || plan.scheduled_seq <= 0
        {
            return Ok(false);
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
