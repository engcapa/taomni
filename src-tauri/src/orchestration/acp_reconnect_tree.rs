//! Keep a count-only receipt next to the successful recovery. The live
//! actor supplies the real identities and current review on every request.
use super::*;
use crate::orchestration::acp_activity::AcpTreeSummary;
use rusqlite::{OptionalExtension, params};

const TREE: &str = "dispatch.acp_tree_verified";

struct Receipt {
    dispatch: String,
    epoch: i64,
    sequence: i64,
    summary: AcpTreeSummary,
}

impl Binding {
    pub(super) fn confirm_tree(
        &self,
        store: &OrchestrationStore,
        summary: Option<AcpTreeSummary>,
        now: i64,
    ) -> Result<()> {
        if summary.is_some() != (self.waiting.is_some() && self.pin.background_tree_resume()) {
            return Err(stale());
        }
        let Some(summary) = summary else {
            return Ok(());
        };
        let c = &self.claim;
        if !summary.valid()
            || Some(summary.root) != self.waiting
            || !self.prior_activity.is_empty()
            || self.pin.background_history_resume()
            || store.acp_recovery_status(&c.task_id)? != Some(("reconnected", None))
            || store.tree_registration(&c.task_id)?.is_some()
        {
            return Err(stale());
        }
        store
            .append_event(
                Some(&c.run_id),
                &c.dispatch_id,
                c.epoch,
                TREE,
                &json!(summary),
                now,
            )
            .map_err(|_| stale())?;
        store
            .verify_background_tree(c, Some(summary))?
            .ok_or_else(stale)?;
        Ok(())
    }
}

impl OrchestrationStore {
    fn tree_registration(&self, task: &str) -> Result<Option<Receipt>> {
        type Row = (String, i64, i64, String, i64, Option<i64>, Option<i64>);
        let row:Option<Row>=self.conn.query_row(
            "WITH registrations AS (
              SELECT e.event_type,e.seq,e.projection_json,d.id,d.epoch
              FROM tasks t JOIN dispatches d ON d.task_id=t.id AND d.id=t.active_dispatch_id
              JOIN events e ON e.entity_id=d.id AND e.run_id=t.run_id AND e.revision=d.epoch
              WHERE t.id=?1 AND d.agent_id=t.agent_id AND t.agent_id='acp-v2'
                AND d.attempt_seq=t.attempt_count AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
                AND e.generation=?2 AND e.event_type IN (?3,'dispatch.acp_reconnecting',
                    'dispatch.acp_reconnected','dispatch.acp_reconnect_failed'))
             SELECT id,epoch,seq,projection_json,
                (SELECT count(*) FROM registrations),
                (SELECT min(seq) FROM registrations WHERE event_type='dispatch.acp_reconnecting'),
                (SELECT min(seq) FROM registrations WHERE event_type='dispatch.acp_reconnected')
             FROM registrations WHERE event_type=?3 ORDER BY seq DESC LIMIT 1",
            params![task,self.generation(),TREE],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))
        ).optional().map_err(|_|stale())?;
        let Some((dispatch, epoch, sequence, raw, count, start, confirmed)) = row else {
            return Ok(None);
        };
        let summary: AcpTreeSummary = serde_json::from_str(&raw).map_err(|_| stale())?;
        if !summary.valid()
            || count != 3
            || !start
                .zip(confirmed)
                .is_some_and(|(a, b)| a < b && b < sequence)
        {
            return Err(stale());
        }
        Ok(Some(Receipt {
            dispatch,
            epoch,
            sequence,
            summary,
        }))
    }

    pub(in crate::orchestration) fn acp_recovered_tree(
        &self,
        task: &str,
    ) -> Result<Option<AcpTreeSummary>> {
        Ok(self.tree_registration(task)?.map(|receipt| receipt.summary))
    }

    pub(in crate::orchestration) fn verify_background_tree(
        &self,
        claim: &ClaimedDispatch,
        expected: Option<AcpTreeSummary>,
    ) -> Result<Option<i64>> {
        let recovery = self.acp_recovery_status(&claim.task_id)?;
        match (self.tree_registration(&claim.task_id)?, expected, recovery) {
            (None, None, None | Some(("reconnected", None))) => Ok(None),
            (Some(receipt), Some(expected), Some(("reconnected", None)))
                if receipt.dispatch == claim.dispatch_id
                    && receipt.epoch == claim.epoch
                    && receipt.summary == expected =>
            {
                Ok(Some(receipt.sequence))
            }
            _ => Err(stale()),
        }
    }
}
