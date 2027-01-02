//! Reconstruct positive terminal evidence for a selected delegated attempt.
//! Rows alone and an isolated settlement event are not a worker receipt.
//! Return no event payload, path, grant, failure reason or artifact.
use super::{Attempt, Child, Result, denied};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const MAX_EVENT_BYTES: usize = 64 * 1024;
const MAX_RESUMES: i64 = 1024;

/// Exact successful-attempt identity from the already-scoped task/dispatch
/// row. This is evidence, not an authorization to read another task.
pub(super) struct Binding<'a> {
    pub(super) task: &'a str,
    pub(super) dispatch: &'a str,
    pub(super) branch: &'a str,
    pub(super) attempt: i64,
    pub(super) epoch: i64,
    pub(super) created: i64,
    pub(super) settled: i64,
}

fn include(hash: &mut Sha256, receipt: Value) {
    // A series of individually hashed, typed JSON tuples has an unambiguous
    // boundary. No clock-of-read or mutable lookup state enters the stamp.
    hash.update(Sha256::digest(receipt.to_string()));
}

struct Event {
    seq: i64,
    at: i64,
    revision: i64,
    kind: String,
    body: Value,
    raw: String,
}

fn ordered(
    db: &Connection,
    generation: &str,
    run: &str,
    binding: &Binding<'_>,
    now: i64,
) -> Result<Vec<Event>> {
    // The original claim is deliberately not inferred from the last
    // receipt. Only one of each core lifecycle transition is allowed;
    // activation is optional for an accepted report while still starting.
    let mut statement=db.prepare(
        "SELECT seq,run_id,event_type,revision,
           CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND ?3 THEN projection_json END,
           created_at
         FROM events WHERE generation=?1 AND entity_id=?2 AND event_type IN (
           'dispatch.claimed','dispatch.active','dispatch.stopping','dispatch.settled',
           'dispatch.failed','dispatch.auth_required','dispatch.exited_without_done',
           'dispatch.interrupted','dispatch.fenced','dispatch.fenced_exit_confirmed',
           'dispatch.disconnected_unverifiable','dispatch.lease_lost')
         ORDER BY seq LIMIT 5",
    ).map_err(|_|denied())?;
    let mut rows = statement
        .query(params![
            generation,
            binding.dispatch,
            MAX_EVENT_BYTES as i64
        ])
        .map_err(|_| denied())?;
    let mut found = Vec::with_capacity(4);
    let mut previous = (0, binding.created);
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let seq: i64 = row.get(0).map_err(|_| denied())?;
        let owner: Option<String> = row.get(1).map_err(|_| denied())?;
        let kind: String = row.get(2).map_err(|_| denied())?;
        let revision: i64 = row.get(3).map_err(|_| denied())?;
        let raw: String = row.get(4).map_err(|_| denied())?;
        let at: i64 = row.get(5).map_err(|_| denied())?;
        let body: Value = serde_json::from_str(&raw).map_err(|_| denied())?;
        if found.len() == 4
            || owner.as_deref() != Some(run)
            || seq <= previous.0
            || at < previous.1
            || !(binding.created..=now).contains(&at)
            || revision <= 0
            || body.to_string() != raw
        {
            return Err(denied());
        }
        previous = (seq, at);
        found.push(Event {
            seq,
            at,
            revision,
            kind,
            body,
            raw,
        });
    }
    Ok(found)
}

/// Re-acquisition increments the same dispatch epoch; it never creates a
/// second claim or a new attempt. Require the actual consecutive receipts
/// between activation and the accepted report, with a bounded history. An
/// early valid report has epoch 1 and need not have been marked active.
fn resumes(
    db: &Connection,
    generation: &str,
    run: &str,
    binding: &Binding<'_>,
    active: Option<&Event>,
    stop: &Event,
    hash: &mut Sha256,
) -> Result<()> {
    if !(1..=MAX_RESUMES + 1).contains(&binding.epoch) || (binding.epoch > 1 && active.is_none()) {
        return Err(denied());
    }
    let mut query = db
        .prepare(
            "SELECT seq,run_id,revision,created_at,
        CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND 1024 THEN projection_json END
        FROM events WHERE generation=?1 AND entity_id=?2 AND event_type='dispatch.resumed'
        ORDER BY seq LIMIT ?3",
        )
        .map_err(|_| denied())?;
    let mut rows = query
        .query(params![generation, binding.dispatch, MAX_RESUMES + 1])
        .map_err(|_| denied())?;
    let mut expected = 2i64;
    let mut previous = active.map(|e| (e.seq, e.at));
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let (seq, owner, revision, at, raw): (i64, Option<String>, i64, i64, String) = (
            row.get(0).map_err(|_| denied())?,
            row.get(1).map_err(|_| denied())?,
            row.get(2).map_err(|_| denied())?,
            row.get(3).map_err(|_| denied())?,
            row.get(4).map_err(|_| denied())?,
        );
        let (earlier_seq, earlier_at) = previous.ok_or_else(denied)?;
        if expected > binding.epoch
            || owner.as_deref() != Some(run)
            || revision != expected
            || seq <= earlier_seq
            || seq >= stop.seq
            || at < earlier_at
            || at > stop.at
            || raw
                != json!({"dispatchId":binding.dispatch,"taskId":binding.task,"epoch":expected})
                    .to_string()
        {
            return Err(denied());
        }
        include(hash, json!(["dispatch.resumed", seq, revision, at, raw]));
        previous = Some((seq, at));
        expected += 1;
    }
    (expected == binding.epoch + 1)
        .then_some(())
        .ok_or_else(denied)
}

// Settlement includes the exact ordered task.ready receipts it emitted for
// dependent tasks. Unlike a settlement projection alone, those receipts
// independently bind each promoted ID to this child's original completion.
fn check_promotions(
    db: &Connection,
    generation: &str,
    run: &str,
    binding: &Binding<'_>,
    stop: &Event,
    end: &Event,
    promoted: &[Value],
    hash: &mut Sha256,
) -> Result<()> {
    let mut query = db.prepare(
        "SELECT seq,entity_id,run_id,revision,created_at,
             CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND ?6 THEN projection_json END FROM events
         WHERE generation=?1 AND event_type='task.ready' AND seq>?2 AND seq<?3
           AND json_extract(CASE WHEN json_valid(projection_json) THEN projection_json ELSE '{}' END,'$.unlockedBy')=?4
         ORDER BY seq LIMIT ?5").map_err(|_|denied())?;
    let mut rows = query
        .query(params![
            generation,
            stop.seq,
            end.seq,
            binding.task,
            promoted.len() as i64 + 1,
            MAX_EVENT_BYTES as i64
        ])
        .map_err(|_| denied())?;
    for id in promoted {
        let row = rows.next().map_err(|_| denied())?.ok_or_else(denied)?;
        let (seq, entity, owner, revision, at, raw): (
            i64,
            String,
            Option<String>,
            i64,
            i64,
            String,
        ) = (
            row.get(0).map_err(|_| denied())?,
            row.get(1).map_err(|_| denied())?,
            row.get(2).map_err(|_| denied())?,
            row.get(3).map_err(|_| denied())?,
            row.get(4).map_err(|_| denied())?,
            row.get(5).map_err(|_| denied())?,
        );
        if entity != id.as_str().ok_or_else(denied)?
            || owner.as_deref() != Some(run)
            || revision != 1
            || at != end.at
            || raw != json!({"taskId":entity,"unlockedBy":binding.task}).to_string()
        {
            return Err(denied());
        }
        include(hash, json!(["task.ready", seq, entity, revision, at, raw]));
    }
    if rows.next().map_err(|_| denied())?.is_some() {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn progress(
    db: &Connection,
    generation: &str,
    run: &str,
    child: &Child,
    attempt: &Attempt,
    settled: i64,
    now: i64,
) -> Result<(&'static str, &'static str)> {
    let binding = Binding {
        task: &child.id,
        dispatch: &attempt.id,
        branch: &child.branch,
        attempt: child.attempt,
        epoch: attempt.epoch,
        created: attempt.created,
        settled,
    };
    attest(db, generation, run, &binding, now)?;
    Ok(("finished", "succeeded"))
}

/// Return an internal digest of the exact validated lifecycle. The caller
/// is responsible for current owner/grant admission; no receipt is exposed.
pub(super) fn attest(
    db: &Connection,
    generation: &str,
    run: &str,
    binding: &Binding<'_>,
    now: i64,
) -> Result<String> {
    // A fenced exit is not normal successful settlement cleanup: the writer
    // only inserts it while the original dispatch is fenced. Independently
    // reject its persistent receipt even if the fenced event is missing or
    // the current dispatch row has been restored to a different state.
    let fenced_exit: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM fenced_dispatch_exits WHERE dispatch_id=?1)",
            [binding.dispatch],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if fenced_exit {
        return Err(denied());
    }
    let events = ordered(db, generation, run, binding, now)?;
    let (claim, active, stop, end) = match events.as_slice() {
        [claim, stop, end] => (claim, None, stop, end),
        [claim, active, stop, end] => (claim, Some(active), stop, end),
        _ => return Err(denied()),
    };
    if claim.kind != "dispatch.claimed"
        || claim.at != binding.created
        || claim.raw
            != json!({"dispatchId":binding.dispatch,"taskId":binding.task,
             "attemptSeq":binding.attempt,"branch":binding.branch,"slotHeld":true})
            .to_string()
        || active.is_some_and(|event| {
            event.kind != "dispatch.active"
                || event.revision != 1
                || event.raw
                    != json!({"dispatchId":binding.dispatch,"taskId":binding.task}).to_string()
        })
        || stop.kind != "dispatch.stopping"
        || stop.revision <= claim.revision
        || stop.raw
            != json!({"status":"reportAccepted","taskId":binding.task,
             "dispatchId":binding.dispatch,"outcome":"succeeded"})
            .to_string()
        || end.kind != "dispatch.settled"
        || end.revision != 2
        || end.at != binding.settled
    {
        return Err(denied());
    }
    let promoted = end.body["promotedTasks"].as_array().ok_or_else(denied)?;
    let mut distinct = BTreeSet::new();
    if promoted.iter().any(|v| {
        v.as_str()
            .is_none_or(|s| s.is_empty() || s == binding.task || !distinct.insert(s))
    }) || end.raw
        != json!({"dispatchId":binding.dispatch,"taskId":binding.task,
            "taskState":"completed","promotedTasks":promoted})
        .to_string()
    {
        return Err(denied());
    }
    let mut hash = Sha256::new();
    include(
        &mut hash,
        json!([
            "taomni.delegate.success-lineage.v1",
            generation,
            run,
            binding.task,
            binding.dispatch,
            binding.branch,
            binding.attempt,
            binding.epoch,
            binding.created,
            binding.settled
        ]),
    );
    for event in &events {
        include(
            &mut hash,
            json!([event.kind, event.seq, event.revision, event.at, event.raw]),
        );
    }
    check_promotions(db, generation, run, binding, stop, end, promoted, &mut hash)?;
    resumes(db, generation, run, binding, active, stop, &mut hash)?;
    // A failed/retried latest task cannot claim this completion. Previous
    // attempts may have terminal events even in the same millisecond, but
    // their sequence is strictly before this claim. A late stop request
    // after reportAccepted leaves the already-stopping success unchanged
    // in cancel_task, so it is not a conflicting earlier cancellation.
    let contradicted: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE generation=?1 AND entity_id=?2 AND seq>=?3
          AND (event_type IN ('task.start_failed','task.circuit_broken','task.retried')
               OR (event_type='task.cancel_requested' AND seq<?4)))",
            params![generation, binding.task, claim.seq, stop.seq],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    if contradicted {
        return Err(denied());
    }
    Ok(hex::encode(hash.finalize()))
}
