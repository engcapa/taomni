//! Keep the active dispatch reserved and suppress CLI commands during
//! synchronization. Never persist replayed text, session IDs or message IDs.
use super::*;
use rusqlite::{OptionalExtension, params};

#[path = "acp_reconnect_history.rs"]
mod history;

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
        self.check_archive()?;
        let c = &self.claim;
        let state = if pending { PENDING } else { self.live_state() };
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
        if !(1..=128).contains(&c.epoch)
            || c.resumed != (c.epoch > 1)
            || (c.resumed && !self.pin.resident_resume())
            || !self.pin.active_resume()
            || (!pending
                && self.waiting.is_none()
                && !s.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch, None)?)
        {
            return Err(stale());
        }
        let evidence = if c.resumed {
            self.resident_proof(s, now)?
        } else {
            worker_authority::budget(s, &c.dispatch_id, "turn-1", now, None)?
        };
        let evidence = match self.waiting {
            None => evidence,
            Some(progress) => self.background_proof(s, progress, evidence)?,
        };
        let evidence = if self.pin.background_tree_resume() && self.waiting.is_some() {
            let grant = crate::orchestration::grant_lineage::dispatch_binding(
                s,
                &c.run_id,
                &c.dispatch_id,
                now,
            )?;
            if let Some(summary) = self.closed_tree {
                let scope = match summary.version {
                    2 => "acp.tree-history.v2",
                    3 => "acp.tree-history.v3",
                    _ => return Err(stale()),
                };
                json!([scope, evidence, grant, summary]).to_string()
            } else {
                json!(["acp.tree.v1", evidence, grant]).to_string()
            }
        } else {
            evidence
        };
        Ok((row, evidence))
    }

    fn live_state(&self) -> &'static str {
        if self.waiting.is_some() {
            "waiting_background"
        } else {
            "running"
        }
    }

    // The protocol actor holds native identifiers in memory only. Bind its
    // proof to the exact latest hold event, original accepted turn and slot.
    // A repeated count with a different event sequence is a changed receipt.
    fn background_proof(
        &self,
        s: &OrchestrationStore,
        progress: AcpActivity,
        budget: String,
    ) -> Result<String> {
        let c = &self.claim;
        if !self.pin.background_resume()
            || !progress.reported
            || progress.other != 0
            || !(1..=32).contains(
                &(u64::from(progress.terminals)
                    + u64::from(progress.tool_calls)
                    + u64::from(progress.subagents)),
            )
        {
            return Err(stale());
        }
        let turn = if c.epoch == 1 {
            "turn-1".to_owned()
        } else {
            format!("resume-{}", c.epoch)
        };
        let prompt = format!("acp-{}", self.prompt);
        let (seq,raw,began,linked,request):(i64,String,i64,i64,i64)=s.conn.query_row(
            "SELECT b.seq,b.projection_json,
               (SELECT max(f.seq) FROM events f WHERE f.generation=?1 AND f.run_id=?2 AND f.entity_id=?3
                   AND f.revision=?4 AND f.event_type='dispatch.acp_foreground'),
               l.created_at_ms,q.created_at_ms
             FROM events b JOIN reservation_turn_links l ON l.dispatch_id=?3 AND l.reservation_turn_id=?5
                AND l.native_turn_id=?6
             JOIN reservation_request_links q ON q.dispatch_id=?3 AND q.reservation_turn_id=?5
                AND q.local_turn_id=?6 AND q.native_turn_id=?6 AND q.provider_request_id=''
             WHERE b.generation=?1 AND b.run_id=?2 AND b.entity_id=?3 AND b.revision=?4
                AND b.event_type='dispatch.acp_background'
                AND NOT EXISTS(SELECT 1 FROM events x WHERE x.generation=?1 AND x.entity_id=?3
                     AND x.event_type IN ('dispatch.acp_cancel','dispatch.acp_interrupt'))
                AND NOT EXISTS(SELECT 1 FROM reservation_request_links x WHERE x.dispatch_id=?3 AND
                    ((x.reservation_turn_id!=?5 AND (x.local_turn_id=?6 OR x.native_turn_id=?6)) OR
                     (x.reservation_turn_id=?5 AND (x.local_turn_id NOT IN ('',?6) OR x.native_turn_id NOT IN ('',?6)))))
                AND NOT EXISTS(SELECT 1 FROM resume_queue WHERE dispatch_id=?3)
             ORDER BY b.seq DESC LIMIT 1",
            params![s.generation(),c.run_id,c.dispatch_id,c.epoch,turn,prompt],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))
        ).map_err(|_|stale())?;
        if began >= seq
            || serde_json::from_str::<AcpActivity>(&raw).map_err(|_| stale())? != progress
        {
            return Err(stale());
        }
        let prior = self.prior_sequences(s, began, seq)?;
        if !prior.is_empty() {
            return Ok(json!([
                "acp.background.history.v1",
                budget,
                began,
                prior,
                self.prior_activity,
                seq,
                linked,
                request,
                progress
            ])
            .to_string());
        }
        Ok(json!([
            "acp.background.v1",
            budget,
            began,
            seq,
            linked,
            request,
            progress
        ])
        .to_string())
    }

    // A physical stream can serve many dispatch epochs. Only a fully
    // delivered answer, charged against that exact epoch where applicable,
    // may recover. Replay cannot settle a wake or claim the next one.
    fn resident_proof(&self, s: &OrchestrationStore, now: i64) -> Result<String> {
        use sha2::{Digest, Sha256};
        let c = &self.claim;
        let key = format!("resume-{}", c.epoch);
        let local = format!("acp-{}", self.prompt);
        let (proof, funded):(Option<String>,bool)=s.conn.query_row(
            "SELECT (SELECT json_array(x.id,x.revision,x.seq,l.created_at_ms,i.created_at_ms)
              FROM (SELECT entity_id AS id, revision, seq FROM events WHERE generation=?1 AND run_id=?2
                 AND entity_id=?3 AND revision=?4 AND event_type='dispatch.resumed') x
              JOIN reservation_turn_links l ON l.dispatch_id=?3 AND l.reservation_turn_id=?5
              JOIN reservation_request_links i ON i.dispatch_id=?3 AND i.reservation_turn_id=?5
              WHERE l.native_turn_id=?6 AND i.local_turn_id=?6 AND i.native_turn_id=?6 AND i.provider_request_id=''
                AND NOT EXISTS(SELECT 1 FROM reservation_request_links z WHERE z.dispatch_id=?3 AND
                  ((z.reservation_turn_id=?5 AND (z.local_turn_id NOT IN ('',?6) OR z.native_turn_id NOT IN ('',?6)))
                    OR (z.reservation_turn_id<>?5 AND (z.local_turn_id=?6 OR z.native_turn_id=?6))))
                AND (SELECT count(*) FROM events WHERE generation=?1 AND run_id=?2 AND entity_id=?3
                   AND revision=?4 AND event_type='dispatch.resumed')=1
                AND NOT EXISTS(SELECT 1 FROM events WHERE generation=?1 AND run_id=?2 AND entity_id=?3
                  AND revision<>?4 AND event_type IN ('dispatch.acp_reconnecting','dispatch.acp_reconnected',
                                                     'dispatch.acp_reconnect_failed','dispatch.acp_interrupt'))
                AND NOT EXISTS(SELECT 1 FROM resume_queue WHERE dispatch_id=?3)),
              EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=?3)",
            params![s.generation(),c.run_id,c.dispatch_id,c.epoch,key,local],
            |r|Ok((r.get(0)?,r.get(1)?))
        ).map_err(|_|stale())?;
        let proof = proof.ok_or_else(stale)?;
        let budget = worker_authority::budget(s, &c.dispatch_id, &key, now, funded.then_some(1))?;
        let mut digest = Sha256::new();
        digest.update(json!(["acp.resident.v1", proof, budget, key, local]).to_string());
        let mut query=s.conn.prepare(
            "SELECT w.wake_generation,w.id,w.question_id,w.status,q.status,q.revision,q.answer_message_id,q.answer_body
             FROM question_wakes w LEFT JOIN questions q ON q.id=w.question_id AND q.dispatch_id=w.dispatch_id
             WHERE w.dispatch_id=?1 ORDER BY w.wake_generation,w.id LIMIT 257"
        ).map_err(|_|stale())?;
        let mut rows = query.query([&c.dispatch_id]).map_err(|_| stale())?;
        let mut generation = 0;
        let mut count = 0;
        while let Some(r) = rows.next().map_err(|_| stale())? {
            count += 1;
            let next = r.get::<_, i64>(0).map_err(|_| stale())?;
            let text = |j: usize| {
                r.get_ref(j)
                    .map_err(|_| stale())?
                    .as_str()
                    .map_err(|_| stale())
            };
            if count > 256
                || next < 1
                || next < generation
                || next > generation + 1
                || next >= c.epoch
                || text(3)? != "delivered"
                || text(4)? != "answered"
                || text(6)?.is_empty()
            {
                return Err(stale());
            }
            generation = next;
            digest.update(
                json!([
                    next,
                    text(1)?,
                    text(2)?,
                    r.get::<_, i64>(5).map_err(|_| stale())?,
                    text(6)?
                ])
                .to_string(),
            );
            digest.update(Sha256::digest(text(7)?.as_bytes()));
        }
        if generation != c.epoch - 1 {
            return Err(stale());
        }
        Ok(hex::encode(digest.finalize()))
    }

    pub(super) fn transition(&self, s: &OrchestrationStore, pending: bool, now: i64) -> Result<()> {
        let c = &self.claim;
        let evidence = self.check_archive()?;
        let evidence = if pending { Value::Null } else { evidence };
        let (before, after, event) = if pending {
            (self.live_state(), PENDING, ATTEMPT)
        } else {
            (PENDING, self.live_state(), RESUMED)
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
            &evidence,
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
    ) -> Result<Option<(&'static str, Option<AcpActivity>)>> {
        let row:Option<(String,String,bool,bool)>=self.conn.query_row(
            "SELECT e.event_type, e.projection_json, COALESCE((d.id IS t.active_dispatch_id AND d.state='active' AND d.slot_held=1
                AND d.fenced_at IS NULL AND a.foreground_state=?3 AND a.liveness='live'),0),
                COALESCE(d.fenced_at IS NULL AND (
                    (d.id=t.active_dispatch_id AND d.state='active' AND d.slot_held=1 AND a.liveness='live'
                     AND a.foreground_state NOT IN ('disconnected','reconnecting'))
                    OR (t.active_dispatch_id IS NULL AND d.state='settled' AND d.slot_held=0 AND d.settled_at IS NOT NULL)
                ),0)
             FROM tasks t JOIN dispatches d ON d.task_id=t.id AND d.attempt_seq=t.attempt_count
             LEFT JOIN sessions a ON a.dispatch_id=d.id AND a.context_generation=d.epoch
                AND a.id='sess-'||d.id AND a.provider='acp'
             JOIN events e ON e.run_id=t.run_id AND e.entity_id=d.id AND e.revision=d.epoch AND e.generation=?2
             WHERE t.id=?1 AND t.agent_id='acp-v2' AND d.agent_id=t.agent_id AND e.event_type IN (?4,?5,?6)
             ORDER BY e.seq DESC LIMIT 1",
            params![task,self.generation(),PENDING,ATTEMPT,RESUMED,FAILED],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
        ).optional().map_err(|_|stale())?;
        Ok(
            row.map(|(event, raw, pending, confirmed)| match event.as_str() {
                RESUMED if confirmed => match history::projection(&raw) {
                    Ok(retired) => ("reconnected", retired),
                    Err(_) if self.confirmed_mixed_tree(task, &raw) => ("reconnected", None),
                    Err(_) => ("unverified", None),
                },
                ATTEMPT if pending => ("reconnecting", None),
                _ => ("unverified", None),
            }),
        )
    }
}
