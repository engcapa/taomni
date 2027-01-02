//! Retain changed race results for the owner. Selection records a choice,
//! not consent to discard any checkout. No new cleanup rights are granted.
use super::*;

/// The scheduler may adopt a race checkout or provision a separate
/// `wt-{dispatch}` on another attempt. The dispatch's placeholder worktree
/// ID is not that binding. Neither a task spec nor a branch label proves
/// membership. A damaged roster cannot erase a host-created registration.
pub(super) fn registered(conn: &rusqlite::Connection, id: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM worktrees w JOIN tasks t ON t.id=w.task_id AND t.run_id=w.run_id
            WHERE w.id=?1 AND (
                EXISTS (
                    SELECT 1 FROM worktrees original
                    WHERE original.run_id=w.run_id AND original.task_id=t.id
                      AND original.id GLOB 'wt-race-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]-[123]'
                      AND (original.id=w.id OR
                        original.branch GLOB 'race/'||substr(original.id,9,6)||'/'||substr(original.id,-1)||'-*')
                )
                OR (t.branch GLOB 'race/*' AND EXISTS (
                    SELECT 1 FROM races r, json_each(
                        CASE WHEN json_valid(r.contestants_json) THEN r.contestants_json END
                    ) member
                    WHERE r.run_id=t.run_id AND r.race_id GLOB 'race-??????*'
                      AND member.key BETWEEN 0 AND 2
                      AND substr(t.branch,1,14)='race/'||substr(r.race_id,6,6)||'/'||(member.key+1)||'-'
                      AND CASE WHEN member.type='object' THEN
                        json_extract(member.value,'$.taskId')=t.id
                        AND json_extract(member.value,'$.branch')=t.branch END
                ))
            )
         )",
        [id],
        |r| r.get(0),
    )
}

/// A staged overlap has its own durable quarantine path. Ordinary
/// preserved race work must remain selectable, with no removal intent.
pub(super) fn reserve_checked(
    store: &OrchestrationStore,
    id: &str,
    row: &Checkout,
    fingerprint: &str,
    dirty: bool,
    ahead: bool,
    staged: Option<&'static str>,
) -> Result<String, OrchestrationError> {
    if row.racing && (dirty || ahead) && staged.is_none() {
        return Err(conflict("orch.error.raceWorktreePreserved"));
    }
    let pending = reserve(store, id, row, fingerprint)?;
    match staged {
        Some(reason) => staging::mark(store, id, row, &pending, reason),
        None => Ok(pending),
    }
}

#[cfg(test)]
#[path = "worktree_race_hold_tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "worktree_race_hold_hosted.rs"]
mod hosted;
