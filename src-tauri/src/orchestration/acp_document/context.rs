//! A receipt for an already delivered, immutable public input. The original
//! process alone owns this value. It has no source path, handle or payload,
//! and cannot be used to read, publish or re-create the material.
use super::{OrchestrationService, OrchestrationStore, Pin, Result, bound, key, now_ms, stale};
use crate::orchestration::scheduler::ClaimedDispatch;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Document,
    Snapshot,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(in crate::orchestration) struct Evidence {
    kind: Kind,
    files: usize,
    release: String,
}

pub(in crate::orchestration) struct Original {
    pub(in crate::orchestration) evidence: Evidence,
    private: [u8; 32],
    reference: String,
    event: i64,
    issued: i64,
}

// A release must point to one real positive SQLite row. A malformed
// unsigned sequence must never select a different signed event.
fn event_row(sequence: u64) -> Result<i64> {
    i64::try_from(sequence)
        .ok()
        .filter(|row| *row > 0)
        .ok_or_else(stale)
}

impl Original {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record(
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        c: &ClaimedDispatch,
        pin: &Pin,
        id: &str,
        event: u64,
        issued: i64,
        files: usize,
    ) -> Result<Self> {
        if s.conn.is_autocommit() || c.epoch != 1 || c.resumed || c.attempt_seq != 1 {
            return Err(stale());
        }
        let kind = match (pin.workspace_snapshot(), files) {
            (false, 1) => Kind::Document,
            (true, 2..=8) => Kind::Snapshot,
            _ => return Err(stale()),
        };
        let mut origin = Self {
            evidence: Evidence {
                files,
                kind,
                release: hex::encode(Sha256::digest(Uuid::new_v4().as_bytes())),
            },
            reference: id.to_owned(),
            event: event_row(event)?,
            issued,
            private: [0; 32],
        };
        origin.private = origin.binding(s, owner, c, pin)?;
        Ok(origin)
    }

    fn binding(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        c: &ClaimedDispatch,
        pin: &Pin,
    ) -> Result<[u8; 32]> {
        if !pin.text_only()
            || c.attempt_seq != 1
            || !owner.is_primary_writer()
            || owner.is_vault_locked()
            || owner.generation() != s.generation()
            || self.issued > now_ms()
            || pin.workspace_snapshot() != (self.evidence.kind == Kind::Snapshot)
            || bound(s, &c.task_id)?.as_deref() != Some(&self.reference)
        {
            return Err(stale());
        }
        pin.verify_text_plan(s, &c.task_id, "acp-v2")?;
        let mut event = json!({"status":"releaseAuthorized","count":self.evidence.files});
        if self.evidence.kind == Kind::Snapshot {
            event["readOnlySnapshot"] = json!(true);
        }
        // Require the exact original approval, release marker and event.
        // Corroborating records alone never synthesize a live receipt.
        let row: String = s
            .conn
            .query_row(
                "SELECT json_array(r.id,r.created_at,r.pinned_repo_root,r.pinned_base_commit,
                     t.id,t.created_at,t.spec_json,d.id,d.created_at,d.grant_set_id,
                     a.updated_at,p.updated_at,e.seq)
             FROM runs r JOIN tasks t ON t.run_id=r.id
             JOIN dispatches d ON d.task_id=t.id AND d.id=t.active_dispatch_id
             JOIN settings a ON a.key=?4
             JOIN settings p ON p.key='acp.text.plan.v1.released.'||t.id
             JOIN events e ON e.entity_id=d.id AND e.run_id=r.id
             WHERE r.id=?1 AND t.id=?2 AND d.id=?3 AND d.attempt_seq=1
               AND t.parent_task_id IS NULL AND d.agent_id='acp-v2'
               AND a.value_json=?5 AND a.updated_at=json_extract(t.spec_json,'$.approvedAtMs')
               AND p.value_json='true' AND p.updated_at=?6 AND a.updated_at<=?6
               AND e.seq=?7 AND e.generation=?8 AND e.event_type='dispatch.acp_document'
               AND e.created_at=p.updated_at AND e.revision=1 AND e.projection_json=?9
               AND (SELECT COUNT(*) FROM events WHERE entity_id=d.id
                   AND event_type='dispatch.acp_document')=1",
                params![
                    c.run_id,
                    c.task_id,
                    c.dispatch_id,
                    key(&c.task_id),
                    json!(self.reference).to_string(),
                    self.issued,
                    self.event,
                    s.generation(),
                    event.to_string()
                ],
                |r| r.get(0),
            )
            .map_err(|_| stale())?;
        Ok(Sha256::digest(
            json!([
                "taomni.acp.original-context.v1",
                owner.instance_id(),
                owner.generation(),
                owner.vault_epoch(),
                pin.binding(),
                self.reference,
                self.evidence,
                row
            ])
            .to_string(),
        )
        .into())
    }

    pub(in crate::orchestration) fn current(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        claim: &ClaimedDispatch,
        pin: &Pin,
    ) -> bool {
        self.binding(s, owner, claim, pin)
            .is_ok_and(|data| data == self.private)
    }
}

#[cfg(test)]
impl Original {
    pub(in crate::orchestration) fn fixture(
        owner: &OrchestrationService,
        c: &ClaimedDispatch,
        pin: &Pin,
        files: usize,
    ) -> Result<Self> {
        use crate::orchestration::contract::AuthenticatedPrincipal;
        owner.commit(|s| {
            let at:i64 = s.conn.query_row("SELECT json_extract(spec_json,'$.approvedAtMs') FROM tasks WHERE id=?1",[&c.task_id],|r|r.get(0)).unwrap();
            let moment = now_ms();
            let id = super::reference(&Uuid::new_v4().to_string());
            s.conn.execute("INSERT INTO settings VALUES(?1,?2,?3)",params![key(&c.task_id),json!(id).to_string(),at]).unwrap();
            let previous = s.conn.execute("DELETE FROM settings WHERE key='acp.text.plan.v1.'||?1",[&c.task_id]).unwrap();
            assert_eq!(previous,1);
            let main = AuthenticatedPrincipal::desktop_human("main",at);
            pin.record_text_approval(s,&main,&c.run_id,Some(&["worktree:read".into()]),Some(&json!(pin.binding())),at)?;
            s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES('acp.text.plan.v1.released.'||?1,'true',?2)",params![c.task_id,moment]).unwrap();
            let mut event = json!({"status":"releaseAuthorized","count":files});
            if pin.workspace_snapshot() { event["readOnlySnapshot"]=json!(true); }
            let seq=s.append_event(Some(&c.run_id),&c.dispatch_id,1,"dispatch.acp_document",&event,moment).unwrap();
            Self::record(s,owner,c,pin,&id,seq,moment,files)
        })
    }
}

#[test]
fn r686_original_release_requires_a_positive_signed_sqlite_sequence_without_wrapping() {
    assert_eq!(event_row(1).unwrap(), 1);
    assert_eq!(event_row(i64::MAX as u64).unwrap(), i64::MAX);
    for sequence in [0, i64::MAX as u64 + 1, u64::MAX] {
        assert!(event_row(sequence).is_err());
    }
}
