//! Private, ticket-specific facts. A consent decision is not proof that the
//! projection was consumed. Consumption is not proof the CLI received it.
//! Only hashes of the exact original authority and immutable approval fields
//! enter the audit journal. Never store the lease or its reusable identity.
use super::{
    record::{POLICY, Record, hash},
    *,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, OrchestrationError>;
const ISSUER: &str = "core:sqlite";
const USER: &str = "desktop:main";
const READER: &str = "worker:local-ipc";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Proof {
    seq: i64,
    seal: String,
    authority: String,
}

struct Entry {
    actor: String,
    decision: String,
    at: i64,
    proof: Proof,
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum Outcome {
    Allowed,
    Expired,
    Consumed,
    Withdrawn,
}

pub(super) struct Verified {
    pub(super) record: Record,
    pub(super) outcome: Outcome,
    pub(super) at: i64,
    authority: String,
}

fn authority(id: &str, target: &Target, vault: u64) -> String {
    let mut digest = Sha256::new();
    digest.update(b"taomni.sqlite.ticket.authority.v1\0");
    digest.update(target.lease);
    digest.update(
        json!([
            id,
            vault,
            target.run,
            target.coordinator,
            target.task,
            target.dispatch,
            target.epoch,
            target.root,
            target.branch,
            target.grant_fingerprint
        ])
        .to_string()
        .as_bytes(),
    );
    hex::encode(digest.finalize())
}

fn entries(s: &OrchestrationStore, id: &str) -> Result<Vec<Entry>> {
    let mut query = s
        .conn
        .prepare(
            "SELECT actor,decision,created_at,result FROM audit_log
         WHERE operation_id=?1 AND policy=?2 ORDER BY id LIMIT 3",
        )
        .map_err(|_| denied())?;
    let mut rows = query.query(params![id, POLICY]).map_err(|_| denied())?;
    let mut data = Vec::new();
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let raw: String = row.get(3).map_err(|_| denied())?;
        if raw.len() > 512 {
            return Err(denied());
        }
        data.push(Entry {
            actor: row.get(0).map_err(|_| denied())?,
            decision: row.get(1).map_err(|_| denied())?,
            at: row.get(2).map_err(|_| denied())?,
            proof: serde_json::from_str(&raw).map_err(|_| denied())?,
        });
    }
    Ok(data)
}

fn append(
    s: &OrchestrationStore,
    id: &str,
    actor: &str,
    decision: &str,
    at: i64,
    proof: Proof,
) -> Result<()> {
    let encoded = serde_json::to_string(&proof).map_err(|_| denied())?;
    let changed=s.conn.execute(
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
        params![id,actor,POLICY,decision,encoded,at]
    ).map_err(|_|denied())?;
    if changed != 1 {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn issued(
    s: &OrchestrationStore,
    target: &Target,
    vault: u64,
    id: &str,
    preview: &str,
    plan: &OperationPlan,
    seq: u64,
) -> Result<()> {
    let row = Record::load(s, id)?;
    let original = json!({
        "command":ACTION, "targetId":plan.target_id,
        "argsHash":hash(plan.canonical_args.clone())
    });
    let exact: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM approvals
           WHERE id=?1 AND preview_json=?2 AND action_binding_json=?3 AND expires_at=?4)",
            params![
                id,
                plan.preview.to_string(),
                original.to_string(),
                plan.expires_at_ms
            ],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if !exact
        || row.target != plan.target_id
        || row.hash != preview
        || row.target.is_empty()
        || row.run != target.run
        || row.task != target.task
        || row.dispatch != target.dispatch
        || row.attempt != target.epoch
        || row.branch != target.branch
    {
        return Err(denied());
    }
    append(
        s,
        id,
        ISSUER,
        "issued",
        row.born,
        Proof {
            seq: i64::try_from(seq).map_err(|_| denied())?,
            seal: row.seal,
            authority: authority(id, target, vault),
        },
    )
}

fn initial(s: &OrchestrationStore, row: &Record, entries: &[Entry]) -> Result<()> {
    let first = entries.first().ok_or_else(denied)?;
    if first.decision != "issued"
        || first.actor != ISSUER
        || first.at != row.born
        || first.proof.seq <= 0
        || first.proof.seal != row.seal
        || first.proof.authority.len() != 64
    {
        return Err(denied());
    }
    let at = row.event(
        s,
        first.proof.seq,
        "approval.opened",
        &row.id,
        1,
        json!({
            "approvalId":row.id,"taskId":row.task,"ownerLabel":"main","previewHash":row.hash,
            "personOnly":true,"desktopOnly":true
        }),
    )?;
    if at != row.born {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn pending(s: &OrchestrationStore, target: &Target, vault: u64, id: &str) -> Result<()> {
    let row = Record::load(s, id)?;
    let entries = entries(s, id)?;
    initial(s, &row, &entries)?;
    row.timeline(s, entries[0].proof.seq, None)?;
    if entries.len() != 1
        || entries[0].proof.authority != authority(id, target, vault)
        || row.state != "open"
        || row.version != 1
        || row.consumed.is_some()
        || row.principal.is_some()
        || row.decision.is_some()
    {
        return Err(denied());
    }
    Ok(())
}

fn final_proof(row: &Record, first: &Proof, approved: i64, seq: i64, at: i64) -> Proof {
    Proof {
        seq,
        authority: first.authority.clone(),
        seal: hash(json!([
            POLICY,
            row.id,
            first.seal,
            first.authority,
            first.seq,
            approved,
            seq,
            at,
            row.version,
            row.state,
            row.decision,
            row.consumed
        ])),
    }
}

fn terminal(
    s: &OrchestrationStore,
    id: &str,
    seq: u64,
    actor: &str,
    decision: &str,
    at: i64,
) -> Result<()> {
    let row = Record::load(s, id)?;
    let entries = entries(s, id)?;
    initial(s, &row, &entries)?;
    if entries.len() != 1 {
        return Err(denied());
    }
    let first = &entries[0].proof;
    let (approved, _) = row.approval(s, first.seq)?;
    let seq = i64::try_from(seq).map_err(|_| denied())?;
    append(
        s,
        id,
        actor,
        decision,
        at,
        final_proof(&row, first, approved, seq, at),
    )
}

pub(super) fn consumed(
    s: &OrchestrationStore,
    target: &Target,
    vault: u64,
    id: &str,
    seq: u64,
) -> Result<()> {
    let at = Record::load(s, id)?.consumed.ok_or_else(denied)?;
    terminal(s, id, seq, READER, "consumed", at)?;
    require(s, target, vault, id, true)
}

#[cfg(unix)]
pub(super) fn withdrawn(s: &OrchestrationStore, id: &str, seq: u64, at: i64) -> Result<Verified> {
    terminal(s, id, seq, USER, "withdrawn", at)?;
    let view = inspect(s, id)?;
    if view.outcome != Outcome::Withdrawn {
        return Err(denied());
    }
    Ok(view)
}

pub(super) fn inspect(s: &OrchestrationStore, id: &str) -> Result<Verified> {
    let row = Record::load(s, id)?;
    let entries = entries(s, id)?;
    initial(s, &row, &entries)?;
    let first = &entries[0].proof;
    row.timeline(s, first.seq, entries.get(1).map(|e| e.proof.seq))?;
    let (approved, decision_at) = row.approval(s, first.seq)?;
    let allowed = matches!(row.decision.as_deref(), Some("allow" | "allowed"));
    let (outcome, at) = match entries.as_slice() {
        [_] if allowed && row.consumed.is_none() => match (row.state.as_str(), row.version) {
            ("allowed", 2) => (Outcome::Allowed, decision_at),
            ("expired", 3) => (Outcome::Expired, decision_at),
            _ => return Err(denied()),
        },
        [_, last] => {
            let seq = last.proof.seq;
            if seq <= approved
                || last.at < decision_at
                || last.at >= row.expires
                || last.proof.authority != first.authority
                || last.proof.seal != final_proof(&row, first, approved, seq, last.at).seal
            {
                return Err(denied());
            }
            if last.actor == READER
                && last.decision == "consumed"
                && row.state == "allowed"
                && allowed
                && row.version == 2
                && row.consumed == Some(last.at)
            {
                let event_at = row.event(
                    s,
                    seq,
                    "domain.sqlite_metadata_read",
                    &row.dispatch,
                    row.attempt,
                    json!({"taskId":row.task,"approvalId":id,"action":ACTION}),
                )?;
                if event_at < decision_at || event_at > last.at {
                    return Err(denied());
                }
                (Outcome::Consumed, last.at)
            } else if last.actor == USER
                && last.decision == "withdrawn"
                && row.state == "denied"
                && row.version == 3
                && row.decision.as_deref() == Some("withdrawn")
                && row.consumed.is_none()
            {
                let event_at=row.event(s,seq,"approval.sqlite_withdrawn",&row.id,3,
                    json!({"approvalId":id,"state":"denied","decision":"withdrawn","desktopOnly":true}))?;
                if event_at != last.at {
                    return Err(denied());
                }
                (Outcome::Withdrawn, last.at)
            } else {
                return Err(denied());
            }
        }
        _ => return Err(denied()),
    };
    Ok(Verified {
        record: row,
        outcome,
        at,
        authority: first.authority.clone(),
    })
}

impl Verified {
    pub(super) fn matches(&self, target: &Target, vault: u64) -> bool {
        self.record.run == target.run
            && self.record.task == target.task
            && self.record.dispatch == target.dispatch
            && self.record.attempt == target.epoch
            && self.record.branch == target.branch
            && self.authority == authority(&self.record.id, target, vault)
    }
}

pub(super) fn require(
    s: &OrchestrationStore,
    target: &Target,
    vault: u64,
    id: &str,
    consumed: bool,
) -> Result<()> {
    let verified = inspect(s, id)?;
    let expected = if consumed {
        Outcome::Consumed
    } else {
        Outcome::Allowed
    };
    if verified.outcome != expected || !verified.matches(target, vault) {
        return Err(denied());
    }
    Ok(())
}
