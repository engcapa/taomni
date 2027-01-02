//! Reconstruct a failed or cancelled dispatch and any retry before the next
//! claim. A cancelled or failed dispatch remains terminal throughout.
use super::{Attempt, Child, Result, denied};
use crate::orchestration::dispatch::start_failure_state;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

#[path = "delegate_terminal_status.rs"]
mod failure;

#[derive(PartialEq)]
enum Phase {
    BeforeClaim,
    Claimed,
    Ready,
    Failed,
    Cancelled,
}

fn terminal(
    kind: &str,
    body: &Value,
    revision: i64,
    child: &Child,
    attempt: &Attempt,
) -> Result<Phase> {
    if body["taskId"] != child.id || body["dispatchId"] != attempt.id {
        return Err(denied());
    }
    let outcome = attempt.outcome.as_deref().ok_or_else(denied)?;
    let cancelled = outcome == "cancelled";
    match kind {
        // confirm_stop never promotes dependants on an unsuccessful outcome.
        "dispatch.settled"
            if revision == 2
                && body["taskState"] == outcome
                && body["promotedTasks"] == json!([]) => {}
        // The supervisor records confirmed exits separately from worker reports.
        "dispatch.interrupted"
        | "dispatch.failed"
        | "dispatch.auth_required"
        | "dispatch.exited_without_done"
            if revision == 1
                && body["confirmedExited"] == true
                && body["outcome"] == outcome
                && cancelled == (kind == "dispatch.interrupted") => {}
        // An unsuccessful start may already have been requeued by Core.
        // The permanent-failure and breaker rules belong to the dispatcher.
        "task.start_failed" | "task.circuit_broken"
            if !cancelled
                && revision > 0
                && revision <= child.attempt
                && body["streak"].as_i64() == Some(revision) =>
        {
            let reason = body["reason"].as_str().ok_or_else(denied)?;
            let state = start_failure_state(reason, revision);
            if (kind == "task.circuit_broken") != (state == "circuit_broken") {
                return Err(denied());
            }
            if state == "ready" {
                return Ok(Phase::Ready);
            }
        }
        _ => return Err(denied()),
    }
    Ok(if cancelled {
        Phase::Cancelled
    } else {
        Phase::Failed
    })
}

// The caller has already checked the exact parent grant, creation receipt,
// latest attempt, released slot and absence of unresolved effects.
pub(super) fn progress(
    db: &Connection,
    generation: &str,
    run: &str,
    child: &Child,
    attempt: &Attempt,
    settled: i64,
    now: i64,
) -> Result<(&'static str, &'static str)> {
    // Start at this attempt's claim using the existing partial events index.
    // The task may also have older cancellations and retries in this generation.
    let mut statement = db.prepare(
        "SELECT seq,run_id,revision,event_type,projection_json,created_at
         FROM events WHERE generation=?1 AND seq>=(
           SELECT min(seq) FROM events WHERE generation=?1 AND entity_id=?2
             AND event_type IN ('dispatch.claimed','dispatch.settled'))
         AND (
           (entity_id=?2 AND event_type IN ('dispatch.claimed','dispatch.settled','dispatch.interrupted',
             'dispatch.failed','dispatch.auth_required','dispatch.exited_without_done'))
           OR (entity_id=?3 AND event_type IN ('task.start_failed','task.circuit_broken',
             'task.retried','task.cancel_requested')))
         ORDER BY seq"
    ).map_err(|_|denied())?;
    let mut rows = statement
        .query(params![generation, attempt.id, child.id])
        .map_err(|_| denied())?;
    let mut phase = Phase::BeforeClaim;
    let mut claim_seq = 0;
    let mut previous = attempt.created;
    while let Some(row) = rows.next().map_err(|_| denied())? {
        let seq: i64 = row.get(0).map_err(|_| denied())?;
        let owner: Option<String> = row.get(1).map_err(|_| denied())?;
        let revision: i64 = row.get(2).map_err(|_| denied())?;
        let kind: String = row.get(3).map_err(|_| denied())?;
        let raw: String = row.get(4).map_err(|_| denied())?;
        let body: Value = serde_json::from_str(&raw).map_err(|_| denied())?;
        let at: i64 = row.get(5).map_err(|_| denied())?;
        // append_event stores compact JSON. A duplicate key must not obscure
        // a conflicting claim, reason or exit confirmation on a failed child.
        if seq < 1
            || at < previous
            || at > now
            || (child.state == "failed" && body.to_string() != raw)
        {
            return Err(denied());
        }
        previous = at;
        // retry_task writes a task-scoped event with a NULL run_id. Its
        // owner is the exact child above, after this dispatch's settlement.
        if kind == "task.retried" {
            if owner.is_some()
                || revision != 1
                || !matches!(phase, Phase::Failed | Phase::Cancelled)
                || body != json!({"taskId":child.id,"state":"ready"})
            {
                return Err(denied());
            }
            phase = Phase::Ready;
            continue;
        }
        if owner.as_deref() != Some(run) {
            return Err(denied());
        }
        match kind.as_str() {
            "dispatch.claimed"
                if phase == Phase::BeforeClaim
                    && at == attempt.created
                    && revision > 0
                    && body
                        == json!({"dispatchId":attempt.id,"taskId":child.id,"attemptSeq":child.attempt,
                    "branch":child.branch,"slotHeld":true}) =>
            {
                claim_seq = seq;
                phase = Phase::Claimed;
            }
            "task.cancel_requested" if revision == 1 => {
                if phase == Phase::Claimed
                    && body == json!({"taskId":child.id,"activeDispatchId":attempt.id})
                {
                    continue;
                }
                if !matches!(phase, Phase::Ready | Phase::Failed)
                    || body != json!({"taskId":child.id,"activeDispatchId":null})
                {
                    return Err(denied());
                }
                phase = Phase::Cancelled;
            }
            _ if phase == Phase::Claimed && at == settled => {
                phase = terminal(&kind, &body, revision, child, attempt)?;
                if child.state == "failed" && phase == Phase::Failed && kind != "dispatch.settled" {
                    failure::Window {
                        run,
                        generation,
                        claim_seq,
                        terminal_seq: seq,
                        settled,
                    }
                    .verify(db, child, attempt, &kind, &body)?;
                }
            }
            _ => return Err(denied()),
        }
    }
    match (phase, child.state.as_str()) {
        (Phase::Ready, "ready") => Ok(("queued", "pending")),
        (Phase::Failed, "failed") => Ok(("finished", "failed")),
        (Phase::Cancelled, "cancelled") => Ok(("finished", "cancelled")),
        _ => Err(denied()),
    }
}
