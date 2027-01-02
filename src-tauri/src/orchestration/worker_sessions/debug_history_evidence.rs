//! Durable debug history does not prove a live debugger, an original
//! review subscription, a process exit or availability of any sample.
//! Validate the original master decision before reporting a nonterminal
//! stage as a recorded fact, including when current authority is absent.
use super::*;

pub(super) fn verify(
    s: &OrchestrationStore,
    operation: &str,
    phase: &str,
    started: i64,
    updated: i64,
    expires: i64,
) -> Result<()> {
    let legal_time = match phase {
        "reading" => updated == started,
        "ready" => started <= updated && updated < expires,
        // A verified stop can cross the deadline before recording its
        // cancelling transition. Do not infer a terminal process state.
        "cancelling" => started <= updated,
        _ => false,
    };
    if !legal_time
        || updated > now_ms()
        || !expires
            .checked_sub(started)
            .is_some_and(|n| (1..=90_000).contains(&n))
    {
        return Err(denied());
    }
    // Both existing review policies are valid. The durable debug event
    // intentionally does not expose single/series mode; never guess it
    // or use this historical fact as a live exact-receipt authorization.
    let exact: bool = s
        .conn
        .query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main'
              AND policy IN ('worker.debug.c-step.v1','worker.debug.c-steps.v1')
              AND decision='confirmed' AND result=?2
              AND typeof(created_at)='integer' AND created_at=?3 THEN 1 END)=1
             FROM (SELECT actor,policy,decision,result,created_at FROM audit_log
                   WHERE operation_id=?1 LIMIT 2)",
            params![operation, phase, started],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    if !exact {
        return Err(denied());
    }
    Ok(())
}

#[cfg(test)]
#[path = "debug_history_evidence_tests.rs"]
mod tests;
