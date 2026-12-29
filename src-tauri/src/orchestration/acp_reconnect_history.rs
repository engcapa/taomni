//! Bind every preceding aggregate receipt to this accepted foreground.
//! Detailed object identities and outcomes never leave the live actor.
use super::*;

fn count(data: &AcpActivity) -> Option<u64> {
    let n = u64::from(data.terminals) + u64::from(data.tool_calls) + u64::from(data.subagents);
    (data.reported && data.other == 0 && (1..=32).contains(&n)).then_some(n)
}

pub(super) fn projection(raw: &str) -> Result<Option<AcpActivity>> {
    let value = serde_json::from_str::<Option<AcpActivity>>(raw).map_err(|_| stale())?;
    if value
        .as_ref()
        .is_some_and(|item| count(item).is_none_or(|n| n > 31))
    {
        return Err(stale());
    }
    Ok(value)
}

impl Binding {
    pub(in super::super) fn retired(&self) -> Result<Option<AcpActivity>> {
        let Some(first) = self.prior_activity.first() else {
            return Ok(None);
        };
        if !(self.pin.background_history_resume()
            || self.pin.background_tree_history_resume() && self.closed_tree.is_some())
            || self.prior_activity.len() > 31
        {
            return Err(stale());
        }
        let live = self.waiting.as_ref().ok_or_else(stale)?;
        let mut last = first;
        for next in self
            .prior_activity
            .iter()
            .skip(1)
            .chain(std::iter::once(live))
        {
            if count(next).ok_or_else(stale)? >= count(last).ok_or_else(stale)?
                || next.terminals > last.terminals
                || next.tool_calls > last.tool_calls
                || next.subagents > last.subagents
            {
                return Err(stale());
            }
            last = next;
        }
        Ok(Some(AcpActivity {
            reported: true,
            terminals: first.terminals - live.terminals,
            tool_calls: first.tool_calls - live.tool_calls,
            subagents: first.subagents - live.subagents,
            other: 0,
        }))
    }

    pub(super) fn prior_sequences(
        &self,
        s: &OrchestrationStore,
        began: i64,
        latest: i64,
    ) -> Result<Vec<i64>> {
        if self.retired()?.is_none() && self.closed_tree.is_none() {
            return Ok(Vec::new());
        }
        let c = &self.claim;
        let mut query = s
            .conn
            .prepare(
                "SELECT seq,projection_json FROM events
             WHERE generation=?1 AND run_id=?2 AND entity_id=?3 AND revision=?4
               AND event_type='dispatch.acp_background' AND seq>?5 AND seq<?6
             ORDER BY seq LIMIT 32",
            )
            .map_err(|_| stale())?;
        let mut rows = query
            .query(params![
                s.generation(),
                c.run_id,
                c.dispatch_id,
                c.epoch,
                began,
                latest
            ])
            .map_err(|_| stale())?;
        let mut sequences = Vec::with_capacity(self.prior_activity.len());
        for expected in &self.prior_activity {
            let item = rows.next().map_err(|_| stale())?.ok_or_else(stale)?;
            let seq = item.get::<_, i64>(0).map_err(|_| stale())?;
            let raw = item
                .get_ref(1)
                .map_err(|_| stale())?
                .as_str()
                .map_err(|_| stale())?;
            if serde_json::from_str::<AcpActivity>(raw).map_err(|_| stale())? != *expected {
                return Err(stale());
            }
            sequences.push(seq);
        }
        if rows.next().map_err(|_| stale())?.is_some() {
            return Err(stale());
        }
        Ok(sequences)
    }
}

impl OrchestrationStore {
    // A historical receipt can inform a fresh decision, never revive the
    // old token. Re-check the committed registration at selection and send.
    pub(in crate::orchestration) fn verify_background_history(
        &self,
        claim: &ClaimedDispatch,
        expected: Option<AcpActivity>,
    ) -> Result<Option<i64>> {
        if self.acp_recovered_tree(&claim.task_id)?.is_some() {
            return Err(stale());
        }
        let Some(counts) = expected else {
            return match self.acp_recovery_status(&claim.task_id)? {
                None | Some(("reconnected", None)) => Ok(None),
                _ => Err(stale()),
            };
        };
        let (seq, raw, attempts, successes, failures): (i64, String, i64, i64, i64) = self
            .conn
            .query_row(
                "WITH receipt AS (
                SELECT max(seq) AS latest,sum(event_type=?5) AS attempts,
                       sum(event_type=?6) AS successes,sum(event_type=?7) AS failures
                  FROM events WHERE generation=?1 AND run_id=?2 AND entity_id=?3 AND revision=?4
                    AND event_type IN (?5,?6,?7))
               SELECT e.seq,e.projection_json,r.attempts,r.successes,r.failures
                 FROM receipt r JOIN events e ON e.seq=r.latest AND e.event_type=?6",
                params![
                    self.generation(),
                    claim.run_id,
                    claim.dispatch_id,
                    claim.epoch,
                    ATTEMPT,
                    RESUMED,
                    FAILED
                ],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .map_err(|_| stale())?;
        if (attempts, successes, failures) != (1, 1, 0)
            || projection(&raw)? != Some(counts)
            || self.acp_recovery_status(&claim.task_id)? != Some(("reconnected", Some(counts)))
        {
            return Err(stale());
        }
        Ok(Some(seq))
    }
}
