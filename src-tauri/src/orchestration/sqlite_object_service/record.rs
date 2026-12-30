//! Recheck the exact owner-visible proposal and the original decision event.
use super::*;
use sha2::{Digest, Sha256};
type Result<T> = std::result::Result<T, OrchestrationError>;
pub(super) const POLICY: &str = "sqlite.table.receipt.v1";
pub(super) struct Record {
    pub(super) id: String,
    pub(super) run: String,
    pub(super) task: String,
    pub(super) dispatch: String,
    pub(super) target: String,
    pub(super) version: i64,
    pub(super) state: String,
    pub(super) hash: String,
    pub(super) expires: i64,
    pub(super) born: i64,
    pub(super) attempt: i64,
    pub(super) branch: String,
    pub(super) consumed: Option<i64>,
    pub(super) principal: Option<String>,
    pub(super) decision: Option<String>,
    pub(super) seal: String,
}

pub(super) fn hash(value: Value) -> String {
    hex::encode(Sha256::digest(value.to_string().as_bytes()))
}

impl Record {
    pub(super) fn load(s: &OrchestrationStore, id: &str) -> Result<Self> {
        let sql = "SELECT run_id,task_id,dispatch_id,target_id,version,state,preview_hash,expires_at,
                    created_at,request_binding,preview_json,action_binding_json,
                    principal_ref,decision,consumed_at FROM approvals
              WHERE id=?1 AND command=?2 AND person_only=1 AND owner_label='main' AND owner_revision=1
                AND length(CAST(preview_json AS BLOB))<=65536
                AND length(CAST(action_binding_json AS BLOB))<=4096";
        let (mut this, binding, preview, action) = s
            .conn
            .query_row(sql, params![id, ACTION], |r| {
                let entry = Self {
                    id: id.to_owned(),
                    run: r.get(0)?,
                    task: r.get(1)?,
                    dispatch: r.get(2)?,
                    target: r.get(3)?,
                    version: r.get(4)?,
                    state: r.get(5)?,
                    hash: r.get(6)?,
                    expires: r.get(7)?,
                    born: r.get(8)?,
                    attempt: 0,
                    branch: String::new(),
                    principal: r.get(12)?,
                    decision: r.get(13)?,
                    consumed: r.get(14)?,
                    seal: String::new(),
                };
                Ok((
                    entry,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                ))
            })
            .map_err(|_| denied())?;
        let visible: Value = serde_json::from_str(&preview).map_err(|_| denied())?;
        let operation: Value = serde_json::from_str(&action).map_err(|_| denied())?;
        this.attempt = binding.parse().map_err(|_| denied())?;
        this.branch = visible["branch"].as_str().ok_or_else(denied)?.to_owned();
        if this.born <= 0
            || this.expires <= this.born
            || this.expires > this.born.saturating_add(60_000)
            || this.attempt < 1
            || this.attempt.to_string() != binding
            || visible["scope"] != "sqlite.table.metadata.once"
            || visible["receiptVersion"] != 1
            || visible["target"] != this.target
            || visible["summary"].as_str().is_none_or(str::is_empty)
            || operation["command"] != ACTION
            || operation["targetId"] != this.target
            || operation["argsHash"].as_str().is_none_or(|h| h.len() != 64)
            || this.hash.len() != 64
        {
            return Err(denied());
        }
        this.seal = hash(json!([
            POLICY,
            s.generation(),
            id,
            this.run,
            this.task,
            this.dispatch,
            this.target,
            this.hash,
            this.expires,
            this.born,
            this.attempt,
            preview,
            action
        ]));
        Ok(this)
    }

    pub(super) fn event(
        &self,
        s: &OrchestrationStore,
        seq: i64,
        kind: &str,
        entity: &str,
        revision: i64,
        expected: Value,
    ) -> Result<i64> {
        let (at, body): (i64, String) = s
            .conn
            .query_row(
                "SELECT created_at,projection_json FROM events
              WHERE seq=?1 AND generation=?2 AND run_id=?3 AND entity_id=?4 AND revision=?5
                AND event_type=?6 AND length(CAST(projection_json AS BLOB))<=2048",
                params![seq, s.generation(), self.run, entity, revision, kind],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| denied())?;
        if serde_json::from_str::<Value>(&body).map_err(|_| denied())? != expected {
            return Err(denied());
        }
        Ok(at)
    }

    // A partial rollback of both the decision columns and terminal journal
    // must not revive a ticket when a consume or withdrawal event survives.
    pub(super) fn timeline(
        &self,
        s: &OrchestrationStore,
        opened: i64,
        terminal: Option<i64>,
    ) -> Result<()> {
        let seqs: Vec<i64> = s.conn.prepare(
            "SELECT seq FROM events WHERE generation=?1 AND run_id=?2
              AND entity_id IN (?3,?4) AND event_type IN ('approval.opened','domain.sqlite_metadata_read','approval.sqlite_withdrawn')
              AND (entity_id=?3 OR json_extract(projection_json,'$.approvalId')=?3)
              ORDER BY seq LIMIT 3"
        ).and_then(|mut stmt| {
            stmt.query_map(params![s.generation(),self.run,self.id,self.dispatch],|r|r.get(0))?.collect()
        }).map_err(|_|denied())?;
        if !seqs.into_iter().eq(std::iter::once(opened).chain(terminal)) {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn approval(&self, s: &OrchestrationStore, first: i64) -> Result<(i64, i64)> {
        let events: Vec<(i64, String)> = s
            .conn
            .prepare(
                "SELECT seq,json_extract(projection_json,'$.decision') FROM events
             WHERE entity_id=?1 AND generation=?2 AND run_id=?3 AND event_type='approval.decided'
             ORDER BY seq LIMIT 2",
            )
            .and_then(|mut stmt| {
                stmt.query_map(params![self.id, s.generation(), self.run], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect()
            })
            .map_err(|_| denied())?;
        let [(seq, decision)] = events.as_slice() else {
            return Err(denied());
        };
        if *seq <= first
            || !matches!(decision.as_str(), "allow" | "allowed")
            || self.principal.as_deref() != Some("desktop-human")
            || (self.decision.as_deref() != Some(decision.as_str())
                && self.decision.as_deref() != Some("withdrawn"))
        {
            return Err(denied());
        }
        let at = self.event(
            s,
            *seq,
            "approval.decided",
            &self.id,
            2,
            json!({
                "approvalId":self.id,"state":"allowed","decision":decision,"desktopOnly":true
            }),
        )?;
        if at < self.born || at >= self.expires {
            return Err(denied());
        }
        Ok((*seq, at))
    }
}
