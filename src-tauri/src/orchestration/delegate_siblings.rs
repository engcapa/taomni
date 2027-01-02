//! Main-owner approval of another branch on the same accepted root.
//! Keep the original single appointment wire and storage identical.
//! Audit and dispatch authorization for each branch remain independent.
use super::{
    OrchestrationStore, Record, Result, Value, denied, digest, grant_lineage, json, params,
};
use std::collections::BTreeSet;

#[path = "delegate_completed.rs"]
mod completed;
#[path = "delegate_live_receipts.rs"]
mod live_receipts;
#[path = "delegate_ready_receipts.rs"]
mod ready_receipts;

// Avoid a partial roster. Never authorize more than the owner can read
// and confirm in one bounded decision.
const MAX_BRANCHES: usize = 8;

pub(super) fn key(root: &str, task: &str) -> String {
    format!("delegate.plan.v1.sibling.{root}.{task}")
}

pub(super) fn valid_predecessors(record: &Record) -> bool {
    let mut ids = BTreeSet::new();
    record.previous.len() < MAX_BRANCHES
        && record.previous.iter().all(|id| {
            id != &record.parent
                && id != &record.child
                && !id.is_empty()
                && id.len() <= 128
                && ids.insert(id)
        })
}

struct Assignment {
    id: String,
    summary: Value,
    proof: String,
    needs_leaf: bool,
    pending: usize,
    closed: bool,
    unused: bool,
    coordinator_first: bool,
    has_receipt: bool,
    settled: Option<u128>,
}

pub(super) struct Roster(Vec<Assignment>);

impl Roster {
    pub(super) fn has_closed(&self) -> bool {
        self.0.iter().any(|item| item.closed && !item.unused)
    }

    pub(super) fn has_unused(&self) -> bool {
        self.0.iter().any(|item| item.unused)
    }

    fn fingerprint(&self) -> String {
        digest(json!(
            self.0.iter().map(|row| &row.proof).collect::<Vec<_>>()
        ))
    }

    pub(super) fn settlement(&self) -> Option<String> {
        self.0
            .iter()
            .any(|row| row.settled.is_some())
            .then(|| self.fingerprint())
    }

    // Unclaimed and active observations now bind their original receipts;
    // recheck them in the same savepoint as settled history. Keep the
    // separate reviewedSettlements consent unchanged and never reissue a hold.
    pub(super) fn confirmation(&self) -> Option<String> {
        self.0
            .iter()
            .any(|row| {
                row.settled.is_some()
                    || matches!(row.summary["state"].as_str(), Some("ready" | "running"))
                    || matches!(
                        row.summary["leaf"]["state"].as_str(),
                        Some("ready" | "running")
                    )
            })
            .then(|| self.fingerprint())
    }

    // Only an exact roster may be disclosed where a new appointment is
    // unavailable. A broken receipt or incomplete accounting is never a
    // reason to fall back to a less restrictive preview.
    pub(super) fn history_reason(
        &self,
        limit: u128,
        committed: u128,
        turn: u128,
    ) -> Result<Option<&'static str>> {
        // Count every existing first-turn hold just once. Include room
        // for leaves not yet requested, without claiming a reservation.
        let held = self.0.iter().map(|item| item.pending).sum::<usize>() + 1;
        let proposed = self.0.iter().filter(|item| item.needs_leaf).count() + 2;
        let active = turn.checked_mul(held as u128).ok_or_else(denied)?;
        let minimum = self
            .0
            .iter()
            .filter_map(|row| row.settled)
            .try_fold(active, u128::checked_add)
            .ok_or_else(denied)?;
        let remaining = turn.checked_mul(proposed as u128).ok_or_else(denied)?;
        if committed < minimum || committed > limit {
            return Err(denied());
        }
        let reason = if self.0.iter().any(|row| row.coordinator_first) {
            "coordinatorFirst"
        } else if self.0.len() == MAX_BRANCHES {
            "branchLimit"
        } else if committed.checked_add(remaining).ok_or_else(denied)? > limit {
            "budget"
        } else {
            return Ok(None);
        };
        if self.0.is_empty() || committed != minimum || self.0.iter().any(|row| !row.has_receipt) {
            return Err(denied());
        }
        Ok(Some(reason))
    }

    pub(super) fn history(
        self,
        s: &OrchestrationStore,
        mut view: Value,
        reason: &str,
        now: i64,
    ) -> Result<Value> {
        let run = view["runId"].as_str().ok_or_else(denied)?;
        let dispatch = view["dispatchId"].as_str().ok_or_else(denied)?;
        let expected = self
            .0
            .iter()
            .map(|row| 1 + i64::from(!row.summary["leaf"].is_null()))
            .sum::<i64>();
        // All subordinate grants, including the ceiling of a queued
        // assignment, must still cover the snapshot. Bound its lifetime
        // to the earliest expiration, not only the root's deadline.
        let (total, ceilings, expires, status): (i64, i64, i64, bool) = s
            .conn
            .query_row(
                "SELECT (SELECT count(*) FROM tasks WHERE run_id=?1),
                    (SELECT count(*) FROM tasks t JOIN delegation_ceiling c ON c.task_id=t.id
                      WHERE t.run_id=?1 AND t.parent_task_id IS NOT NULL AND c.expires_at>?3),
                    min(g.expires_at),
                    max(CASE WHEN d.id=?2 AND EXISTS(
                       SELECT 1 FROM json_each(g.actions_json) WHERE value='delegate.status'
                    ) THEN 1 ELSE 0 END)
             FROM grants g JOIN dispatches d ON d.grant_set_id=g.id AND g.dispatch_id=d.id
             WHERE g.run_id=?1",
                params![run, dispatch, now],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .map_err(|_| denied())?;
        if !status || total != expected + 1 || ceilings != expected || expires <= now {
            return Err(denied());
        }
        view["expiresAtMs"] = json!(expires);
        view["reason"] = json!(reason);
        view["branchCount"] = json!(self.0.len());
        view["branches"] = Value::Array(
            self.0
                .into_iter()
                .map(|row| {
                    let mut entry = row.summary;
                    if row.closed && !row.unused {
                        entry["settlementOrder"] = json!(if row.coordinator_first {
                            "coordinatorFirst"
                        } else {
                            "childFirst"
                        });
                    }
                    entry
                })
                .collect(),
        );
        Ok(view)
    }

    pub(super) fn disclose(self, view: &mut Value) -> Vec<String> {
        if !self.0.is_empty() {
            let summaries = self.0.iter().map(|item| &item.summary).collect::<Vec<_>>();
            let stamps = self.0.iter().map(|item| &item.proof).collect::<Vec<_>>();
            view["review"] = json!(digest(json!([
                "taomni.delegate.branches.v1",
                view["review"],
                summaries,
                stamps
            ])));
            view["siblings"] = json!(summaries);
        }
        self.0.into_iter().map(|item| item.id).collect()
    }
}

fn children(s: &OrchestrationStore, parent: &str, limit: usize) -> Result<Vec<String>> {
    let mut q = s
        .conn
        .prepare("SELECT id FROM tasks WHERE parent_task_id=?1 ORDER BY id LIMIT ?2")
        .map_err(|_| denied())?;
    let ids = q
        .query_map(params![parent, limit as i64 + 1], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|_| denied())?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| denied())?;
    if ids.len() > limit {
        return Err(denied());
    }
    Ok(ids)
}

struct Checked {
    closed: Option<completed::Close>,
    state: String,
    dispatch: Option<String>,
    stamp: String,
}

// A ready assignment must still have its exact delegate-init reservation.
// A launched assignment must be the original accepted local dispatch.
// Never treat a missing child or an unknown exit as free budget.
fn checked(
    s: &OrchestrationStore,
    run: &str,
    task: &str,
    parent: &str,
    agent: &str,
    amount: &str,
    now: i64,
) -> Result<Checked> {
    let (state, dispatch,raw):(String,Option<String>,String)=s.conn.query_row(
        "SELECT t.state,t.active_dispatch_id,
           json_array(t.id,t.revision,t.state,t.active_dispatch_id,t.spec_json,t.created_at,t.updated_at,
                      dt.grant_id,d.epoch,d.grant_set_id,b.reserved_nano,b.updated_at_ms)
         FROM tasks t JOIN delegated_tasks dt ON dt.task_id=t.id
         JOIN dispatches p ON p.task_id=t.parent_task_id AND p.grant_set_id=dt.grant_id
         JOIN tasks root ON root.id=p.task_id AND root.active_dispatch_id=p.id AND root.run_id=t.run_id
         LEFT JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
         LEFT JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id
         JOIN budget_reservations b ON b.scope_key='run:'||t.run_id AND b.state='reserved'
           AND b.dispatch_id=COALESCE(t.active_dispatch_id,t.id)
           AND b.turn_id=CASE WHEN t.active_dispatch_id IS NULL THEN 'delegate-init' ELSE 'turn-1' END
         WHERE t.id=?1 AND t.run_id=?2 AND t.parent_task_id=?3 AND t.agent_id=?4
           AND b.reserved_nano=?5
           AND ((t.state='ready' AND t.active_dispatch_id IS NULL
                AND NOT EXISTS(SELECT 1 FROM dispatches x WHERE x.task_id=t.id))
             OR (t.state='running' AND d.state='active' AND d.submission='accepted' AND d.slot_held=1
               AND d.epoch=1 AND d.attempt_seq=1 AND d.environment_id='local' AND d.agent_id=t.agent_id
               AND d.fenced_at IS NULL AND g.parent_grant_id=dt.grant_id AND g.run_id=t.run_id
               AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.dispatch_id=d.id AND a.state='open')
               AND NOT EXISTS(SELECT 1 FROM questions q WHERE q.dispatch_id=d.id AND q.status='open')
               AND NOT EXISTS(SELECT 1 FROM sessions x WHERE x.dispatch_id=d.id
                  AND (x.context_generation<>d.epoch OR x.liveness<>'live' OR x.foreground_state<>'running'))))",
        params![task,run,parent,agent,amount],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))
    ).map_err(|_|denied())?;
    let live = dispatch
        .as_ref()
        .map(|d| grant_lineage::dispatch_binding(s, run, d, now))
        .transpose()?;
    let stamp = match dispatch.as_deref() {
        Some(d) => {
            let lifecycle = live_receipts::proof(s, run, task, d, agent, now)?;
            digest(json!(["taomni.delegate.active.v2", raw, live, lifecycle]))
        }
        None => {
            let origin = ready_receipts::proof(s, run, task, agent, now)?;
            digest(json!(["taomni.delegate.ready.v2", raw, live, origin]))
        }
    };
    Ok(Checked {
        closed: None,
        state,
        dispatch,
        stamp,
    })
}

struct Leaf {
    view: Value,
    stamp: String,
    settled: Option<u128>,
    coordinator_first: bool,
}

fn leaf(
    s: &OrchestrationStore,
    coordinator: &Checked,
    parent: &str,
    run: &str,
    agent: &str,
    amount: &str,
    now: i64,
) -> Result<Option<Leaf>> {
    let ids = children(s, parent, 1)?;
    let Some(id) = ids.first() else {
        return Ok(None);
    };
    let valid: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t WHERE t.id=?1 AND t.depth=2 AND t.role='worker'
           AND t.requested_scope_json='[\"worktree:read\"]'
           AND NOT EXISTS(SELECT 1 FROM tasks c WHERE c.parent_task_id=t.id)
           AND NOT EXISTS(SELECT 1 FROM task_deps c WHERE c.task_id=t.id))",
            [id],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    if !valid {
        return Err(denied());
    }
    let dispatch = coordinator.dispatch.as_deref().ok_or_else(denied)?;
    let finished: bool = s
        .conn
        .query_row(
            "SELECT state='completed' FROM tasks WHERE id=?1",
            [id],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if finished {
        return completed::verify(
            s,
            parent,
            dispatch,
            run,
            agent,
            id,
            amount,
            now,
            coordinator.closed.as_ref(),
        )
        .map(Some);
    }
    if coordinator.closed.is_some() {
        return Err(denied());
    }
    let current = checked(s, run, id, parent, agent, amount, now)?;
    Ok(Some(Leaf {
        view: json!({"taskId":id,"state":current.state}),
        stamp: current.stamp,
        settled: None,
        coordinator_first: false,
    }))
}

pub(super) fn read(
    s: &OrchestrationStore,
    parent: &str,
    run: &str,
    agent: &str,
    amount: &str,
    now: i64,
) -> Result<Roster> {
    let mut previous = Vec::new();
    let mut records = Vec::new();
    let prefix = key(parent, "");
    let count: i64 = s
        .conn
        .query_row(
            "SELECT count(*) FROM settings WHERE key=?1 OR substr(key,1,length(?2))=?2",
            params![super::key(parent), prefix],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    let ids = children(s, parent, MAX_BRANCHES)?;
    if usize::try_from(count).ok() != Some(ids.len()) {
        return Err(denied());
    }
    for id in ids {
        records.push(super::verified(s, &id, now)?);
    }
    records.sort_by_key(|r| r.previous.len());
    let mut result = Vec::new();
    for record in records {
        if record.previous != previous || record.parent != parent {
            return Err(denied());
        }
        let id = &record.child;
        let assigned = record
            .alternate
            .as_ref()
            .map_or(agent, |a| a.target.as_str());
        let finished: bool = s
            .conn
            .query_row(
                "SELECT state='completed' FROM tasks WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        let active = if finished {
            completed::coordinator(s, &record, run, assigned, amount, now)?
        } else {
            checked(s, run, id, parent, assigned, amount, now)?
        };
        let child = leaf(s, &active, id, run, assigned, amount, now)?;
        let mut summary =
            json!({"taskId":id,"state":active.state,"leaf":child.as_ref().map(|c|&c.view)});
        let leaf_charge = child.as_ref().and_then(|leaf| leaf.settled);
        let unused = finished && child.is_none();
        let slot = super::unused::review(
            s,
            &record,
            active.dispatch.as_deref(),
            summary["leaf"]["taskId"].as_str(),
            active.closed.as_ref().map(|c| (c.at, c.sequence)),
            now,
        )?;
        let (pending, settled) = if let Some(end) = active.closed.as_ref() {
            let leaf_cost = if unused {
                // Only the supervisor's sealed, never-used assignment counts.
                summary["unusedAssignment"] = json!(true);
                0
            } else {
                leaf_charge.ok_or_else(denied)?
            };
            summary["settledNano"] = json!(end.debit.to_string());
            (
                0,
                Some(end.debit.checked_add(leaf_cost).ok_or_else(denied)?),
            )
        } else {
            (
                1 + usize::from(child.is_some() && leaf_charge.is_none()),
                leaf_charge,
            )
        };
        if record.alternate.is_some() {
            summary["agentId"] = json!(assigned);
        }
        let mut proof = digest(json!([
            record.audit(s.generation()),
            active.stamp,
            child.as_ref().map(|c| &c.stamp)
        ]));
        let has_receipt = slot.is_some();
        if let Some(slot) = slot {
            proof = digest(json!([proof, slot]));
        }
        previous.push(id.clone());
        result.push(Assignment {
            id: id.clone(),
            summary,
            proof,
            needs_leaf: child.is_none() && !finished,
            pending,
            closed: finished,
            unused,
            settled,
            coordinator_first: child.as_ref().is_some_and(|c| c.coordinator_first),
            has_receipt,
        });
    }
    Ok(Roster(result))
}

// Verify the exact prior assignments after the grant, reservation and
// audit have landed, while the enclosing savepoint can still roll back.
pub(super) fn confirm(
    s: &OrchestrationStore,
    parent: &str,
    view: &Value,
    created: &str,
    expected: &str,
    now: i64,
) -> Result<()> {
    let run = view["runId"].as_str().ok_or_else(denied)?;
    let agent = view["agentId"].as_str().ok_or_else(denied)?;
    let amount = view["turnNano"].as_str().ok_or_else(denied)?;
    let mut roster = read(s, parent, run, agent, amount, now)?;
    let last = roster.0.pop().ok_or_else(denied)?;
    let budget = s.query_budget_status(&format!("run:{run}"))?;
    let committed = super::amount(view["committedNano"].as_str().ok_or_else(denied)?)?;
    if last.id != created
        || last.summary["state"] != "ready"
        || !last.needs_leaf
        || roster.0.iter().any(|row| row.coordinator_first)
        || roster.confirmation().as_deref() != Some(expected)
        || budget.unknown_nano != "0"
        || budget.blocked
        || budget.total_committed_nano
            != committed
                .checked_add(super::amount(amount)?)
                .ok_or_else(denied)?
                .to_string()
    {
        return Err(denied());
    }
    Ok(())
}
