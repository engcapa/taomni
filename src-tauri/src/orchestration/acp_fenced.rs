//! Preserve a bounded last observation for a lost ACP worker. The receipt
//! never grants control of the actor, permits retries or releases a slot.
use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

struct Observation {
    summary: Value,
    binding: String,
    seq: i64,
}

fn key(dispatch: &str) -> String {
    format!("acp.background.fence.v1.{dispatch}")
}

impl Observation {
    fn receipt(&self, fence_seq: u64) -> String {
        json!({"binding":self.binding,"fenceSeq":fence_seq}).to_string()
    }
}

impl OrchestrationStore {
    // Read only the most recent background event, even when it is a null
    // (cleared), unavailable or damaged observation. Never look further back.
    fn acp_observation(&self, dispatch: &str, now: i64, fenced: bool) -> Option<Observation> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.id,t.run_id,d.attempt_seq,d.epoch,t.revision,s.native_session_ref,s.version,
                    s.workspace_identity,b.seq,b.created_at,b.projection_json,f.seq,f.created_at
             FROM dispatches d JOIN tasks t ON d.task_id=t.id AND t.active_dispatch_id=d.id
              AND t.attempt_count=d.attempt_seq AND t.agent_id=d.agent_id
             JOIN sessions s ON s.id='sess-'||d.id AND s.dispatch_id=d.id AND s.context_generation=d.epoch
             JOIN events b ON b.seq=(SELECT max(seq) FROM events WHERE generation=?1 AND entity_id=d.id
                AND revision=d.epoch AND event_type='dispatch.acp_background')
             JOIN events f ON f.seq=(SELECT max(seq) FROM events WHERE generation=?1 AND entity_id=d.id
                AND revision=d.epoch AND event_type='dispatch.acp_foreground')
             WHERE d.id=?2 AND d.agent_id='acp-v2' AND d.slot_held=1 AND d.settled_at IS NULL
                AND s.provider='acp' AND s.submission='accepted' AND length(s.native_session_ref)>0
                AND t.parent_task_id IS NULL AND COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=0
                AND b.run_id=t.run_id AND f.run_id=t.run_id AND f.seq<b.seq AND length(b.projection_json)<=256
                AND f.created_at>0 AND f.created_at<=b.created_at AND b.created_at<=?3
                AND ((?4=0 AND d.state='active' AND d.fenced_at IS NULL AND t.state='running'
                      AND s.liveness='live' AND s.foreground_state='waiting_background' AND s.updated_at<=?3)
                 OR (?4=1 AND d.state='fenced' AND d.fenced_at=?3 AND t.state='failed' AND t.updated_at=?3
                      AND t.failure_reason='EXIT_UNVERIFIED' AND s.liveness='unverifiable'
                      AND s.foreground_state='disconnected' AND s.updated_at=?3))"
        ).ok()?;
        let mut rows = stmt
            .query(params![self.generation(), dispatch, now, fenced])
            .ok()?;
        let r = rows.next().ok()??;
        let number = |i: usize| r.get::<_, i64>(i).ok();
        let text = |i: usize| r.get::<_, String>(i).ok();
        let seq = number(8)?;
        let raw = text(10)?;
        let root: AcpActivity = serde_json::from_str(&raw).ok()?;
        let total = u64::from(root.terminals)
            + u64::from(root.tool_calls)
            + u64::from(root.subagents)
            + u64::from(root.other);
        if !root.reported || !(1..=1024).contains(&total) || number(2)? < 1 || number(3)? < 1 {
            return None;
        }
        let revision = number(4)?.checked_add(i64::from(!fenced))?;
        let summary = json!({
            "generation":self.generation(),"taskId":text(0)?,"runId":text(1)?,
            "dispatchId":dispatch,"attempt":number(2)?,"revision":revision.to_string(),
            "observedAtMs":number(9)?,"disconnectedAtMs":now,"root":root,
        });
        // Keep native identifiers out of the receipt, event stream and view.
        let identity = json!([
            key(dispatch),
            summary,
            number(3)?,
            text(5)?,
            text(6)?,
            text(7)?,
            seq,
            raw,
            number(11)?,
            number(12)?
        ]);
        let binding = hex::encode(Sha256::digest(identity.to_string().as_bytes()));
        Some(Observation {
            summary,
            binding,
            seq,
        })
    }

    pub(in crate::orchestration) fn acp_before_fence(
        &self,
        dispatch: &str,
        now: i64,
    ) -> Option<String> {
        self.acp_observation(dispatch, now, false)
            .map(|item| item.binding)
    }

    pub(in crate::orchestration) fn keep_acp_observation(
        &self,
        dispatch: &str,
        now: i64,
        seq: u64,
        before: String,
    ) {
        if let Some(item) = self.acp_observation(dispatch, now, true)
            && item.binding == before
            && u64::try_from(item.seq).is_ok_and(|n| n < seq)
        {
            // Auxiliary history must never prevent the safety transition. An
            // absent or conflicting receipt suppresses the view on every read.
            let _ = self.conn.execute(
                "INSERT OR IGNORE INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                params![key(dispatch), item.receipt(seq), now],
            );
        }
    }

    pub(super) fn acp_last_background(&self, task: &Value) -> Option<Value> {
        let dispatch = task["activeDispatchId"].as_str()?;
        let now = task["updatedAtMs"].as_i64()?;
        let (seq, raw, receipt): (i64, String, String) = self
            .conn
            .query_row(
                "SELECT e.seq,e.projection_json,k.value_json FROM events e
             JOIN settings k ON k.key=?3 AND k.updated_at=?4
             WHERE e.generation=?1 AND e.entity_id=?2 AND e.run_id IS NULL
             AND e.event_type='dispatch.fenced' AND e.revision=1 AND e.created_at=?4
             AND NOT EXISTS(SELECT 1 FROM events x WHERE x.entity_id=?2 AND x.generation=?1
                         AND x.event_type='dispatch.fenced' AND x.seq<>e.seq)",
                params![self.generation(), dispatch, key(dispatch), now],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok()?;
        let item = self.acp_observation(dispatch, now, true)?;
        (raw == json!({"dispatchId":dispatch,"fencedAt":now}).to_string()
            && item.receipt(u64::try_from(seq).ok()?) == receipt
            && item.summary["taskId"] == task["id"]
            && item.summary["runId"] == task["runId"]
            && item.summary["revision"] == task["revision"]
            && item.summary["attempt"] == task["attemptCount"])
            .then_some(item.summary)
    }
}
