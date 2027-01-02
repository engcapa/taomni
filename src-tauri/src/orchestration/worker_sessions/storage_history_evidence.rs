//! A durable object history is not a new network grant, nor authority to
//! claim a result. Before depicting an active phase, require its exact
//! original local approval. Never hide a contradictory item from a page.
use super::*;
use crate::orchestration::worker_sessions::Scope;

pub(super) fn scope(action: &str) -> Option<Scope> {
    let scope = Scope::from_action(action)?;
    // The four simple object inspection actions and the separately
    // gated ObjectPaths. This does not replace the latter's path grant.
    (scope.storage_inspection() || scope == Scope::ObjectPaths).then_some(scope)
}

pub(super) fn verify(
    s: &OrchestrationStore,
    operation: &str,
    scope: Scope,
    phase: &str,
    started: i64,
    updated: i64,
    expires: i64,
) -> Result<()> {
    let now = now_ms();
    let legal_time = match phase {
        // Opening records the initial timestamp; there is no intermediate
        // consent phase or reading-to-reading transition in storage.
        "reading" => updated == started,
        "ready" => started <= updated && updated < expires,
        // The owner may stop an operation while it is being retired, even
        // at/after expiry. Do not erase a truthful cancellation receipt.
        "cancelling" => started <= updated,
        _ => false,
    };
    if !legal_time
        || updated > now
        || !expires
            .checked_sub(started)
            .is_some_and(|n| (1..=90_000).contains(&n))
        || !(scope.storage_inspection() || scope == Scope::ObjectPaths)
    {
        return Err(denied());
    }
    let exact: bool = s
        .conn
        .query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main'
             AND policy=?2 AND decision='confirmed' AND result=?3
             AND typeof(created_at)='integer' AND created_at=?4
             THEN 1 END)=1
         FROM (SELECT actor,policy,decision,result,created_at FROM audit_log
            WHERE operation_id=?1 LIMIT 2)",
            params![operation, scope.policy(), phase, started],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if !exact {
        return Err(denied());
    }
    Ok(())
}

#[cfg(test)]
#[path = "storage_history_evidence_tests.rs"]
mod tests;
