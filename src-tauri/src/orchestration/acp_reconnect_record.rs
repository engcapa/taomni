//! Keep the active dispatch reserved and suppress CLI commands during
//! synchronization. Never persist replayed text, session IDs or message IDs.
use super::*;
use rusqlite::{OptionalExtension, params};

pub(super) const PENDING: &str = "reconnecting";
const ATTEMPT: &str = "dispatch.acp_reconnecting";
const RESUMED: &str = "dispatch.acp_reconnected";
const FAILED: &str = "dispatch.acp_reconnect_failed";

impl Binding {
    pub(super) fn revision(
        &self,
        s: &OrchestrationStore,
        pending: bool,
        now: i64,
    ) -> Result<(i64, String)> {
        let c = &self.claim;
        let state = if pending { PENDING } else { "running" };
        let row:i64=s.conn.query_row(
            "SELECT t.revision FROM tasks t JOIN dispatches d ON d.task_id=t.id AND d.id=t.active_dispatch_id
             JOIN runs r ON r.id=t.run_id
             JOIN sessions a ON a.id='sess-'||d.id AND a.dispatch_id=d.id AND a.context_generation=d.epoch
             JOIN grants g ON g.dispatch_id=d.id AND g.id=d.grant_set_id AND g.run_id=r.id
             WHERE t.id=?1 AND t.run_id=?2 AND d.id=?3 AND d.epoch=?4 AND d.attempt_seq=?5
               AND d.attempt_seq=t.attempt_count AND t.role='worker' AND t.parent_task_id IS NULL
               AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL AND t.state='running'
               AND r.state='active' AND r.coordinator_principal='desktop-human' AND r.lead_agent='acp-v2'
               AND d.agent_id='acp-v2' AND t.agent_id=d.agent_id
               AND json_type(t.spec_json,'$.approvedAtMs')='integer'
               AND json_extract(t.spec_json,'$.approvedBy')='desktop-human'
               AND json_extract(t.spec_json,'$.planOnly')=0
               AND json_type(t.spec_json,'$.modelId') IS NULL
               AND json_extract(t.spec_json,'$.acpPeerRef')=?6
               AND json_array_length(t.requested_scope_json)=1
               AND json_extract(t.requested_scope_json,'$[0]')='worktree:read'
               AND json(g.actions_json)=json(t.requested_scope_json)
               AND a.provider='acp' AND a.version=?7 AND a.native_session_ref=?8 AND a.submission='accepted'
               AND a.foreground_state=?9 AND a.liveness='live'
               AND NOT EXISTS(SELECT 1 FROM approvals WHERE dispatch_id=d.id AND state IN ('open','allowed')
                   AND consumed_at IS NULL)
               AND NOT EXISTS(SELECT 1 FROM questions WHERE dispatch_id=d.id AND status='open')
               AND NOT EXISTS(SELECT 1 FROM events e WHERE e.generation=?10 AND e.run_id=r.id AND e.entity_id=d.id
                   AND e.revision=d.epoch AND e.event_type IN (?11,?12,'dispatch.acp_interrupt'))
               AND (SELECT count(*) FROM events e WHERE e.generation=?10 AND e.run_id=r.id AND e.entity_id=d.id
                   AND e.revision=d.epoch AND e.event_type=?13)=?14",
            params![c.task_id,c.run_id,c.dispatch_id,c.epoch,c.attempt_seq,self.pin.binding(),self.pin.version,
                self.session,state,s.generation(),RESUMED,FAILED,ATTEMPT,i64::from(pending)],
            |r|r.get(0)
        ).map_err(|_|stale())?;
        if c.epoch != 1
            || !self.pin.active_resume()
            || (!pending && !s.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch, None)?)
        {
            return Err(stale());
        }
        let budget = worker_authority::budget(s, &c.dispatch_id, "turn-1", now, None)?;
        Ok((row, budget))
    }

    pub(super) fn transition(&self, s: &OrchestrationStore, pending: bool, now: i64) -> Result<()> {
        let c = &self.claim;
        let (before, after, event) = if pending {
            ("running", PENDING, ATTEMPT)
        } else {
            (PENDING, "running", RESUMED)
        };
        let count=s.conn.execute(
            "UPDATE sessions SET foreground_state=?1,updated_at=?2
             WHERE id='sess-'||?3 AND dispatch_id=?3 AND context_generation=?4 AND foreground_state=?5
               AND native_session_ref=?6 AND liveness='live'",
            params![after,now,c.dispatch_id,c.epoch,before,self.session]
        ).map_err(|_|stale())?;
        if count != 1 {
            return Err(stale());
        }
        s.append_event(
            Some(&c.run_id),
            &c.dispatch_id,
            c.epoch,
            event,
            &Value::Null,
            now,
        )
        .map_err(|_| stale())?;
        Ok(())
    }

    pub(super) fn mark_failed(&self, s: &OrchestrationStore) -> Result<()> {
        let c = &self.claim;
        // Failure belongs to the original durable intent, including when a
        // stale or missing session is the very reason reattachment failed.
        let unresolved: bool = s
            .conn
            .query_row(
                "SELECT COALESCE((SELECT event_type=?5 FROM events
                WHERE generation=?1 AND run_id=?2 AND entity_id=?3 AND revision=?4
                  AND event_type IN (?5,?6,?7) ORDER BY seq DESC LIMIT 1),0)",
                params![
                    s.generation(),
                    c.run_id,
                    c.dispatch_id,
                    c.epoch,
                    ATTEMPT,
                    RESUMED,
                    FAILED
                ],
                |r| r.get(0),
            )
            .map_err(|_| stale())?;
        if unresolved {
            // The normal abnormal-exit path owns the fence. Do not enable
            // worker commands or return the slot on this failure path.
            s.append_event(
                Some(&c.run_id),
                &c.dispatch_id,
                c.epoch,
                FAILED,
                &Value::Null,
                now_ms(),
            )
            .map_err(|_| stale())?;
        }
        Ok(())
    }
}

impl OrchestrationStore {
    pub(in crate::orchestration) fn acp_recovery_status(
        &self,
        task: &str,
    ) -> Result<Option<&'static str>> {
        let row:Option<(String,bool)>=self.conn.query_row(
            "SELECT e.event_type, COALESCE((d.id IS t.active_dispatch_id AND d.state='active' AND d.slot_held=1
                AND d.fenced_at IS NULL AND a.foreground_state=?3 AND a.liveness='live'),0)
             FROM tasks t JOIN dispatches d ON d.task_id=t.id AND d.attempt_seq=t.attempt_count
             LEFT JOIN sessions a ON a.dispatch_id=d.id AND a.context_generation=d.epoch
                AND a.id='sess-'||d.id AND a.provider='acp'
             JOIN events e ON e.run_id=t.run_id AND e.entity_id=d.id AND e.revision=d.epoch AND e.generation=?2
             WHERE t.id=?1 AND t.agent_id='acp-v2' AND d.agent_id=t.agent_id AND e.event_type IN (?4,?5,?6)
             ORDER BY e.seq DESC LIMIT 1",
            params![task,self.generation(),PENDING,ATTEMPT,RESUMED,FAILED],|r|Ok((r.get(0)?,r.get(1)?))
        ).optional().map_err(|_|stale())?;
        Ok(row.map(|(event, pending)| match event.as_str() {
            RESUMED => "reconnected",
            ATTEMPT if pending => "reconnecting",
            _ => "unverified",
        }))
    }
}
