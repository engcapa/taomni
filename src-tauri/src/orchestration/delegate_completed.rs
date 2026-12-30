//! A terminal child does not free its entire reservation. It remains part
//! of its parent's one-child allowance and of the original run's spending.
use super::{Leaf, OrchestrationStore, Result, denied, digest, grant_lineage, json, params};
use crate::orchestration::{authority::BoundCaller, delegate_authority::status};

pub(super) fn verify(
    s: &OrchestrationStore,
    parent: &str,
    parent_dispatch: &str,
    run: &str,
    agent: &str,
    id: &str,
    amount: &str,
    now: i64,
) -> Result<Leaf> {
    let caller = BoundCaller {
        task_id: parent.to_owned(),
        task_role: "coordinator".into(),
        run_id: run.to_owned(),
        dispatch_id: parent_dispatch.to_owned(),
    };
    status::verify_completed_child(s, &caller, id, agent, now)?;
    // Revalidate any original, independently approved alternate adapter
    // and its sealed task specification. Never grant another child here.
    super::super::alternate::admission(s, id, agent, true, false, now)?;
    let (dispatch, at, snapshot): (String, i64, String) = s.conn.query_row(
        "SELECT d.id,d.settled_at,
            json_array(t.id,t.revision,t.updated_at,t.spec_json,t.created_at,t.branch,
              d.id,d.grant_set_id,d.created_at,d.settled_at,d.evidence_refs_json,
              e.seq,e.projection_json)
           FROM dispatches d JOIN tasks t ON t.id=d.task_id
           JOIN events e ON e.entity_id=d.id AND e.run_id=t.run_id AND e.event_type='dispatch.settled'
             AND e.revision=2 AND e.created_at=d.settled_at AND e.generation=?3
           WHERE t.id=?1 AND t.run_id=?2 AND t.state='completed'
             AND t.active_dispatch_id IS NULL AND t.attempt_count=1
             AND d.epoch=1 AND d.attempt_seq=1 AND d.submission='accepted'
             AND d.settled_at BETWEEN d.created_at AND ?4
             AND d.slot_held=0 AND d.fenced_at IS NULL
             AND d.state='settled' AND d.outcome='succeeded'
             AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.dispatch_id=d.id AND a.state='open')
             AND NOT EXISTS(SELECT 1 FROM questions q WHERE q.dispatch_id=d.id AND q.status='open')
             AND NOT EXISTS(SELECT 1 FROM budget_reservations b WHERE b.dispatch_id=t.id
               AND b.state IN ('reserved','unknown'))",
        params![id,run,s.generation(),now],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
    ).map_err(|_|denied())?;
    let binding = grant_lineage::dispatch_binding(s, run, &dispatch, now)?;
    let (settled, charge) = s.review_initial_charge(&dispatch, run, amount, at, now)?;
    Ok(Leaf {
        view: json!({"taskId":id,"state":"completed","settledNano":settled.to_string()}),
        stamp: digest(json!([
            "taomni.delegate.completed.v1",
            snapshot,
            binding,
            charge
        ])),
        settled: Some(settled),
    })
}
