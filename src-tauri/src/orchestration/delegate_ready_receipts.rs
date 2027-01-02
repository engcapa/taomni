//! An unclaimed delegated assignment is born ready with its original
//! task.ready receipt in the same creation savepoint as its grant and hold.
//! Owner roster evidence only: this does not reserve, create or authorize.
use super::{OrchestrationStore, Result, denied, digest, json, params};
use rusqlite::Connection;

const MAX_ORIGIN_BYTES: i64 = 64 * 1024;

pub(super) fn proof(
    s: &OrchestrationStore,
    run: &str,
    task: &str,
    agent: &str,
    now: i64,
) -> Result<String> {
    proof_at(&s.conn, s.generation(), run, task, agent, now)
}

fn proof_at(
    db: &Connection,
    generation: &str,
    run: &str,
    task: &str,
    agent: &str,
    now: i64,
) -> Result<String> {
    let (title, branch, created): (String, String, i64) = db
        .query_row(
            "SELECT title,branch,created_at FROM tasks t
         WHERE t.id=?1 AND t.run_id=?2 AND t.agent_id=?3 AND t.state='ready'
           AND t.active_dispatch_id IS NULL AND t.attempt_count=0 AND t.revision>=1
           AND t.created_at<=t.updated_at AND t.updated_at<=?4
           AND NOT EXISTS(SELECT 1 FROM dispatches d WHERE d.task_id=t.id)
           AND NOT EXISTS(SELECT 1 FROM task_deps td WHERE td.task_id=t.id)",
            params![task, run, agent, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| denied())?;
    // Nested coordinator and leaf creation have no dependencies and must
    // return ready. Retry writes a separate task.retried event (NULL run),
    // never a replacement task.ready. A promotion/task.created row is not
    // the original creation receipt, even if its task ID and time match.
    let mut q=db.prepare(
        "SELECT seq,event_type,run_id,revision,created_at,
           CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND ?3 THEN projection_json END
         FROM events WHERE generation=?1 AND entity_id=?2 AND event_type IN ('task.ready','task.created')
         ORDER BY seq LIMIT 2").map_err(|_|denied())?;
    let mut rows = q
        .query(params![generation, task, MAX_ORIGIN_BYTES])
        .map_err(|_| denied())?;
    let row = rows.next().map_err(|_| denied())?.ok_or_else(denied)?;
    let (seq, kind, owner, revision, at, raw): (i64, String, Option<String>, i64, i64, String) = (
        row.get(0).map_err(|_| denied())?,
        row.get(1).map_err(|_| denied())?,
        row.get(2).map_err(|_| denied())?,
        row.get(3).map_err(|_| denied())?,
        row.get(4).map_err(|_| denied())?,
        row.get(5).map_err(|_| denied())?,
    );
    if seq<=0 || kind!="task.ready" || owner.as_deref()!=Some(run) || revision!=1 || at!=created
        || raw!=json!({"taskId":task,"runId":run,"title":title,"agentId":agent,"state":"ready","branch":branch}).to_string()
        || rows.next().map_err(|_|denied())?.is_some(){return Err(denied());}
    // A queued cancel/retry is later than origin, never the cause of the
    // original task.ready marker. Start-failure/circuit events require a
    // dispatch and cannot belong to a never-claimed ready assignment.
    let contradicted: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE generation=?1 AND entity_id=?2
         AND (event_type IN ('task.start_failed','task.circuit_broken') OR
              (seq<?3 AND event_type IN ('task.cancel_requested','task.retried'))))",
            params![generation, task, seq],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if contradicted {
        return Err(denied());
    }
    // Dispatch lifecycle events are keyed by dispatch ID, not task ID. A
    // deleted dispatch row cannot erase the original task's durable claim
    // or activation. Compare only the exact current-generation taskId in
    // bounded valid JSON; malformed or unrelated events are not attributed.
    // EXISTS returns one boolean and does not stop at an arbitrary number
    // of unrelated receipts, which could conceal a matching contradiction.
    let dispatched: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE generation=?1
         AND event_type IN ('dispatch.claimed','dispatch.active')
         AND (CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND 65536
               AND json_valid(projection_json) THEN json_extract(projection_json,'$.taskId') END)=?2)",
        params![generation,task],|r|r.get(0)).map_err(|_|denied())?;
    if dispatched {
        return Err(denied());
    }
    Ok(digest(json!([
        "taomni.delegate.ready-lineage.v1",
        generation,
        run,
        task,
        agent,
        seq,
        revision,
        at,
        raw
    ])))
}

#[cfg(test)]
#[path = "delegate_ready_receipts_tests.rs"]
mod tests;
