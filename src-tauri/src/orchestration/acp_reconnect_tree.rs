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

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Handover {
    tree_history: AcpTreeSummary,
}

fn marked(raw: &str, expected: AcpTreeSummary) -> bool {
    expected.closed.is_some()
        && serde_json::from_str::<Handover>(raw).is_ok_and(|value| value.tree_history == expected)
}

impl Binding {
    // A mixed tree has an explicit versioned recovery marker. Missing
    // registration therefore cannot downgrade it to direct-only controls.
    pub(super) fn check_archive(&self) -> Result<Value> {
        let retired = self.retired()?;
        let Some(summary) = self.closed_tree else {
            return Ok(json!(retired));
        };
        if !self.pin.background_tree_history_resume()
            || !summary.valid()
            || summary.closed.is_none()
            || summary.retired_root() != retired
            || self.waiting != Some(summary.root)
        {
            return Err(stale());
        }
        Ok(json!({"treeHistory":summary}))
    }

    fn paired_marker(&self, s: &OrchestrationStore, summary: AcpTreeSummary) -> Result<()> {
        let c = &self.claim;
        let mut q = s
            .conn
            .prepare(
                "SELECT e.event_type,e.projection_json FROM tasks t
               JOIN dispatches d ON d.task_id=t.id AND d.id=t.active_dispatch_id
               JOIN events e ON e.run_id=t.run_id AND e.entity_id=d.id AND e.revision=d.epoch
             WHERE t.id=?1 AND t.run_id=?2 AND d.id=?3 AND d.epoch=?4 AND e.generation=?5
               AND t.agent_id='acp-v2' AND d.agent_id=t.agent_id AND d.attempt_seq=t.attempt_count
               AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL
               AND e.event_type IN ('dispatch.acp_reconnecting','dispatch.acp_reconnected',
                    'dispatch.acp_reconnect_failed','dispatch.acp_tree_verified')
             ORDER BY e.seq LIMIT 3",
            )
            .map_err(|_| stale())?;
        let values = q
            .query_map(
                params![c.task_id, c.run_id, c.dispatch_id, c.epoch, s.generation()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|_| stale())?;
        let [(start, empty), (success, raw)] = values.as_slice() else {
            return Err(stale());
        };
        if start != "dispatch.acp_reconnecting"
            || empty != "null"
            || success != "dispatch.acp_reconnected"
            || !marked(raw, summary)
        {
            return Err(stale());
        }
        Ok(())
    }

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
            || self.pin.background_history_resume()
            || if summary.closed.is_some() {
                self.closed_tree != Some(summary)
                    || self.check_archive().is_err()
                    || self.paired_marker(store, summary).is_err()
            } else {
                self.closed_tree.is_some()
                    || !self.prior_activity.is_empty()
                    || store.acp_recovery_status(&c.task_id)? != Some(("reconnected", None))
            }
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
        self.tree_record(task, false)
    }

    // After a verified exit the historic success remains displayable. The
    // actor control path always requires the strictly active registration.
    fn tree_record(&self, task: &str, include_settled: bool) -> Result<Option<Receipt>> {
        type Row = (
            String,
            i64,
            i64,
            String,
            i64,
            Option<i64>,
            Option<i64>,
            Option<String>,
        );
        let row:Option<Row>=self.conn.query_row(
            "WITH registrations AS (
              SELECT e.event_type,e.seq,e.projection_json,d.id,d.epoch
              FROM tasks t JOIN dispatches d ON d.task_id=t.id
              JOIN events e ON e.entity_id=d.id AND e.run_id=t.run_id AND e.revision=d.epoch
              WHERE t.id=?1 AND d.agent_id=t.agent_id AND t.agent_id='acp-v2'
                AND d.attempt_seq=t.attempt_count AND (
                  (d.id=t.active_dispatch_id AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL)
                  OR (?4=1 AND t.active_dispatch_id IS NULL AND d.state='settled' AND d.slot_held=0
                         AND d.settled_at IS NOT NULL))
                AND e.generation=?2 AND e.event_type IN (?3,'dispatch.acp_reconnecting',
                    'dispatch.acp_reconnected','dispatch.acp_reconnect_failed'))
             SELECT id,epoch,seq,projection_json,
                (SELECT count(*) FROM registrations),
                (SELECT min(seq) FROM registrations WHERE event_type='dispatch.acp_reconnecting'
                    AND projection_json='null'),
                (SELECT min(seq) FROM registrations WHERE event_type='dispatch.acp_reconnected'),
                (SELECT projection_json FROM registrations WHERE event_type='dispatch.acp_reconnected')
             FROM registrations WHERE event_type=?3 ORDER BY seq DESC LIMIT 1",
            params![task,self.generation(),TREE,include_settled],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?))
        ).optional().map_err(|_|stale())?;
        let Some((dispatch, epoch, sequence, raw, count, start, confirmed, marker)) = row else {
            return Ok(None);
        };
        let summary: AcpTreeSummary = serde_json::from_str(&raw).map_err(|_| stale())?;
        if !summary.valid()
            || count != 3
            || marker.is_none_or(|raw| {
                if summary.closed.is_some() {
                    !marked(&raw, summary)
                } else {
                    raw != "null"
                }
            })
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

    pub(super) fn confirmed_mixed_tree(&self, task: &str, raw: &str) -> bool {
        self.tree_record(task, true)
            .is_ok_and(|r| r.is_some_and(|receipt| marked(raw, receipt.summary)))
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
