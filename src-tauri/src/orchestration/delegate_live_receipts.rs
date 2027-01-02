//! A running owner roster is evidence of the selected original active
//! attempt, not just a row that claims a reserved slot. Read only; callers
//! retain all existing owner, assignment, grant and hold checks.
use super::{OrchestrationStore, Result, denied, digest, json, params};
use rusqlite::Connection;

const MAX_BYTES: i64 = 64 * 1024;

pub(super) fn proof(
    s: &OrchestrationStore,
    run: &str,
    task: &str,
    dispatch: &str,
    agent: &str,
    now: i64,
) -> Result<String> {
    proof_at(&s.conn, s.generation(), run, task, dispatch, agent, now)
}

fn proof_at(
    db: &Connection,
    generation: &str,
    run: &str,
    task: &str,
    dispatch: &str,
    agent: &str,
    now: i64,
) -> Result<String> {
    // The owner roster already allows only the first active accepted
    // dispatch. Ensure the task row agrees, and never borrow an older or
    // additional attempt's receipt or the row of a similarly named actor.
    let (branch, created, revision, updated): (String, i64, i64, i64) = db
        .query_row(
            "SELECT t.branch,d.created_at,t.revision,t.updated_at FROM tasks t
         JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
         WHERE t.id=?1 AND t.run_id=?2 AND t.agent_id=?3 AND t.state='running'
           AND t.attempt_count=1 AND d.id=?4 AND d.attempt_seq=1 AND d.epoch=1
           AND d.state='active' AND d.submission='accepted' AND d.slot_held=1
           AND d.fenced_at IS NULL AND d.settled_at IS NULL AND d.outcome IS NULL
           AND d.agent_id=t.agent_id AND d.environment_id='local'
           AND d.created_at BETWEEN t.created_at AND ?5 AND t.updated_at BETWEEN d.created_at AND ?5
           AND NOT EXISTS(SELECT 1 FROM dispatches x WHERE x.task_id=t.id AND x.id!=d.id)
           AND NOT EXISTS(SELECT 1 FROM fenced_dispatch_exits f WHERE f.dispatch_id=d.id)",
            params![task, run, agent, dispatch, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| denied())?;
    let mut query=db.prepare(
        "SELECT seq,event_type,run_id,revision,created_at,
             CASE WHEN length(CAST(projection_json AS BLOB)) BETWEEN 1 AND ?3 THEN projection_json END
         FROM events WHERE generation=?1 AND entity_id=?2 AND event_type IN (
           'dispatch.claimed','dispatch.active','dispatch.resumed','dispatch.stopping','dispatch.settled',
           'dispatch.failed','dispatch.auth_required','dispatch.exited_without_done','dispatch.interrupted','dispatch.fenced',
           'dispatch.fenced_exit_confirmed','dispatch.disconnected_unverifiable','dispatch.lease_lost','dispatch.idle')
         ORDER BY seq LIMIT 3"
    ).map_err(|_|denied())?;
    let mut rows = query
        .query(params![generation, dispatch, MAX_BYTES])
        .map_err(|_| denied())?;
    let mut evidence = Vec::with_capacity(2);
    let mut previous = (0, created);
    for (kind, body) in [
        (
            "dispatch.claimed",
            json!({"dispatchId":dispatch,"taskId":task,"attemptSeq":1,"branch":branch,"slotHeld":true}),
        ),
        (
            "dispatch.active",
            json!({"dispatchId":dispatch,"taskId":task}),
        ),
    ] {
        let row = rows.next().map_err(|_| denied())?.ok_or_else(denied)?;
        let (seq, event, owner, rev, at, raw): (i64, String, Option<String>, i64, i64, String) = (
            row.get(0).map_err(|_| denied())?,
            row.get(1).map_err(|_| denied())?,
            row.get(2).map_err(|_| denied())?,
            row.get(3).map_err(|_| denied())?,
            row.get(4).map_err(|_| denied())?,
            row.get(5).map_err(|_| denied())?,
        );
        if event != kind
            || owner.as_deref() != Some(run)
            || seq <= previous.0
            || at < previous.1
            || at > now
            || at > updated
            || (kind == "dispatch.claimed" && (at != created || !(2..=revision).contains(&rev)))
            || (kind == "dispatch.active" && rev != 1)
            || raw != body.to_string()
        {
            return Err(denied());
        }
        previous = (seq, at);
        evidence.push(json!([seq, kind, rev, at, raw]));
    }
    if rows.next().map_err(|_| denied())?.is_some() {
        return Err(denied());
    }
    let claim = evidence[0][0].as_i64().ok_or_else(denied)?;
    let contradicted: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE generation=?1 AND entity_id=?2
         AND (event_type IN ('task.start_failed','task.circuit_broken')
              OR (seq>=?3 AND event_type IN ('task.retried','task.cancel_requested'))))",
            params![generation, task, claim],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if contradicted {
        return Err(denied());
    }
    Ok(digest(json!([
        "taomni.delegate.active-lineage.v1",
        generation,
        run,
        task,
        dispatch,
        agent,
        branch,
        created,
        evidence
    ])))
}

#[cfg(test)]
#[path = "delegate_live_receipts_tests.rs"]
mod tests;
