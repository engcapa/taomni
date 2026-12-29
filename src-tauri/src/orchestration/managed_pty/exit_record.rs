//! A replacement writer cannot observe a predecessor's process. The only
//! reusable fact is a positive, already committed namespace exit, before
//! the task report is complete. A receipt never authorizes new work.
use super::*;
use crate::orchestration::adapters::LivenessState;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "exit_recovery.rs"]
mod recovery;
pub(in crate::orchestration) use recovery::{project, recover};

const PENDING: &str = "pty.exit.v1.";
const RECOVERED: &str = "pty.interrupted.v1.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Observed {
    generation: String,
    dispatch: String,
    task: String,
    run: String,
    agent: String,
    attempt: i64,
    revision: i64,
    peer: String,
    instance: String,
    at: i64,
    bytes: u64,
    written: usize,
    proof: ProcessExitProof,
    origin: String,
}

fn hash(data: &Value) -> String {
    hex::encode(Sha256::digest(data.to_string()))
}

fn marker(v: &Value) -> Value {
    json!({"receipt":hash(&json!(["taomni.pty.exit.v1",v]))})
}

fn exit_code(proof: &ProcessExitProof) -> Result<i32> {
    if !proof.confirmed_exited
        || proof.liveness != LivenessState::ExitedReclaimed
        || proof
            .pid
            .is_none_or(|pid| pid == 0 || pid > i32::MAX as u32)
    {
        return Err(denied());
    }
    proof
        .exit_code
        .filter(|code| (0..=255).contains(code))
        .ok_or_else(denied)
}

fn write(s: &OrchestrationStore, prefix: &str, id: &str, v: &Value, now: i64) -> Result<()> {
    let raw = v.to_string();
    if raw.len() > 4096 {
        return Err(denied());
    }
    s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![format!("{prefix}{id}"), raw, now],
        )
        .map_err(|_| denied())?;
    Ok(())
}

// Only a terminated namespace with its PTY drained to EOF can supply this
// proof. Do not persist a prompt, output, prior input or the raw capability.
pub(super) fn publish(session: &Session, proof: ProcessExitProof) -> Result<bool> {
    let owner = session.service.upgrade().ok_or_else(denied)?;
    let code = exit_code(&proof)?;
    let ready = owner.commit_admitted(COMMAND, session.vault, |s| {
        let access = session.access(&owner, s)?;
        let panel = session.panel.lock().map_err(|_| denied())?;
        if panel.master.is_some()
            || panel.exit.is_some()
            || session.epoch != 1
            || session.retiring.load(Ordering::Acquire)
            || panel.screen.blocked
        {
            return Err(denied());
        }
        if panel.delivery == Delivery::Sending {
            return Ok(false);
        }
        // Unknown delivery still permits the existing explicit failure
        // review. It never supplies restart authority.
        if panel.delivery == Delivery::Unknown {
            return Ok(true);
        }
        panel.verify_history(s, session, None)?;
        if (panel.delivery == Delivery::Written) != !panel.confirmed.is_empty()
            || panel.confirmed.len() > usize::from(session.preset.max_inputs())
        {
            return Err(denied());
        }
        let at = now_ms();
        let attempt = s
            .conn
            .query_row(
                "SELECT attempt_seq FROM dispatches WHERE id=?1",
                [&session.dispatch],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        let mut observed = Observed {
            generation: s.generation().into(),
            dispatch: session.dispatch.clone(),
            task: session.task.clone(),
            run: session.run.clone(),
            agent: session.agent.clone(),
            attempt,
            revision: access.revision,
            peer: session.preset.binding(),
            instance: hash(&json!([
                "taomni.pty.owner.v1",
                owner.instance_id(),
                session.id,
                session.grant
            ])),
            at,
            bytes: panel.screen.bytes,
            written: panel.confirmed.len(),
            proof,
            origin: String::new(),
        };
        observed.origin = observed.context(s, false)?;
        let value = json!(observed);
        write(s, PENDING, &session.dispatch, &value, at)?;
        s.append_event(
            Some(&session.run),
            &session.dispatch,
            session.epoch,
            "pty.exit_observed",
            &marker(&value),
            at,
        )
        .map_err(|_| denied())?;
        Ok(true)
    })?;
    if ready {
        // Publish the final panel only after the transaction commits. A
        // failed commit must not leave an answerable in-memory success.
        let mut panel = session.panel.lock().map_err(|_| denied())?;
        if session.stop.is_cancelled() || session.retiring.load(Ordering::Acquire) {
            return Err(denied());
        }
        panel.exit = Some(code);
        panel.ticket = None;
    }
    Ok(ready)
}

impl Observed {
    // Fix the original task, settings, lease lineage and optional owned
    // checkout. A clock expiry after exit cannot change which actor exited.
    fn context(&self, s: &OrchestrationStore, reported: bool) -> Result<String> {
        let Self {
            task,
            run,
            agent,
            dispatch,
            ..
        } = self;
        let state = if reported { "stopping" } else { "active" };
        let revision = self
            .revision
            .checked_add(i64::from(reported))
            .ok_or_else(denied)?;
        let ctx:String=s.conn.query_row(
            "SELECT json_array(d.created_at,d.attempt_seq,d.worktree_id,d.grant_set_id,d.submission,
                  t.created_at,t.spec_json,t.requested_scope_json,t.role,t.branch,
                  r.project_id,r.objective,r.coordinator_principal,r.policy_version,r.lead_agent,
                  g.resource_version,g.actions_json,g.labels_json,g.destinations_json,g.epoch,g.created_at,g.expires_at,
                  p.value_json,p.updated_at,w.id,w.repo_root,w.worktree_path,w.branch,w.base_commit,w.created_at,
                  (SELECT json_array(e.seq,e.projection_json,e.created_at,e.revision)
                     FROM events e WHERE e.entity_id=d.id AND e.generation=?9
                       AND e.run_id=r.id AND e.event_type='dispatch.claimed'))
               FROM dispatches d JOIN tasks t ON t.id=d.task_id AND t.active_dispatch_id=d.id
               JOIN runs r ON r.id=t.run_id AND r.state='active' AND r.lead_agent=t.agent_id
               JOIN settings p ON p.key='pty.plan.v1.'||t.id
               JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=r.id
               LEFT JOIN worktrees w ON w.owner_dispatch_id=d.id
             WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND t.agent_id=?4 AND d.agent_id=t.agent_id
               AND d.epoch=1 AND d.attempt_seq=?5 AND t.attempt_count=d.attempt_seq
               AND d.environment_id='local' AND d.slot_held=1 AND d.state=?6 AND d.fenced_at IS NULL
               AND d.settled_at IS NULL AND d.created_at<=?7 AND d.created_at>=0
               AND t.state='running' AND t.revision=?8 AND t.parent_task_id IS NULL AND t.role='worker'
               AND g.revoked_at IS NULL AND g.parent_grant_id IS NULL AND g.expires_at>?7
               AND json_extract(t.spec_json,'$.ptyPeerRef')=?10 AND json_extract(t.spec_json,'$.planOnly')=0
               AND (w.id IS NULL OR (w.quarantined=0 AND w.run_id=r.id AND w.task_id=t.id))
               AND (SELECT count(*) FROM worktrees WHERE owner_dispatch_id=d.id)<=1
               AND (SELECT count(*) FROM tasks WHERE run_id=r.id)=1
               AND (SELECT count(*) FROM events WHERE entity_id=d.id AND generation=?9
                   AND run_id=r.id AND event_type='dispatch.claimed')=1
               AND NOT EXISTS(SELECT 1 FROM fenced_dispatch_exits WHERE dispatch_id=d.id)
               AND NOT EXISTS(SELECT 1 FROM sessions WHERE dispatch_id=d.id)
               AND NOT EXISTS(SELECT 1 FROM resume_queue WHERE dispatch_id=d.id)",
            params![dispatch,task,run,agent,self.attempt,state,self.at,revision,self.generation,self.peer],
            |r|r.get(0)).map_err(|_|denied())?;
        let inputs = self.effects(s)?;
        Ok(hash(&json!([
            "taomni.pty.exit-source.v1",
            self.generation,
            dispatch,
            task,
            run,
            agent,
            self.peer,
            self.instance,
            self.revision,
            ctx,
            inputs
        ])))
    }

    fn effects(&self, s: &OrchestrationStore) -> Result<Vec<String>> {
        let mut q=s.conn.prepare(
            "SELECT json_array(e.operation_id,e.request_id,e.created_at,e.updated_at,a.id,a.created_at)
              FROM effects e JOIN audit_log a ON a.operation_id=e.operation_id
             WHERE e.task_id=?1 AND e.dispatch_id=?2 AND e.run_id=?3 AND e.kind='pty.input'
               AND e.target_ref=?4 AND e.state='confirmed' AND e.reconciled_at IS NULL
               AND a.actor='desktop:main' AND a.policy='pty.input.once.v2'
               AND a.decision='intent_prepared' AND a.result='written'
               AND a.created_at=e.created_at AND e.created_at<=e.updated_at AND e.updated_at<=?5
               AND (SELECT COUNT(*) FROM audit_log other WHERE other.operation_id=e.operation_id)=1
             ORDER BY e.operation_id LIMIT 9").map_err(|_|denied())?;
        let rows = q
            .query_map(
                params![self.task, self.dispatch, self.run, self.agent, self.at],
                |r| r.get(0),
            )
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<String>>>())
            .map_err(|_| denied())?;
        let count:i64=s.conn.query_row(
            "SELECT count(*) FROM effects WHERE (task_id=?1 OR dispatch_id=?2) AND state!='failed'",
            params![self.task,self.dispatch],|r|r.get(0)).map_err(|_|denied())?;
        if self.written > 8 || rows.len() != self.written || count != self.written as i64 {
            return Err(denied());
        }
        Ok(rows)
    }
}

// Normal finalization, a fencing transaction and startup all consume the
// pending receipt. Only the interrupted case keeps a minimal recovery view.
pub(in crate::orchestration) fn forget(s: &OrchestrationStore, id: &str) -> Result<()> {
    s.conn
        .execute("DELETE FROM settings WHERE key='pty.exit.v1.'||?1", [id])
        .map_err(|_| denied())?;
    Ok(())
}

pub(super) fn review_marker(dispatch: &str, review: &str) -> String {
    hash(&json!(["taomni.pty.exit-report.v1", dispatch, review]))
}
