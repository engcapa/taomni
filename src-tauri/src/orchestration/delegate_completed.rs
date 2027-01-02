//! A successful, retired branch can be disclosed without reactivating
//! its dispatch or lending its original child authorization to a sibling.
use super::{
    Checked, Leaf, OrchestrationStore, Record, Result, denied, digest, grant_lineage, json, params,
};
use crate::orchestration::{authority::BoundCaller, delegate_authority::status};

pub(super) struct Close {
    pub(super) debit: u128,
    pub(super) at: i64,
    pub(super) sequence: i64,
}

struct Proof {
    dispatch: String,
    stamp: String,
    end: Close,
}

fn proof(
    s: &OrchestrationStore,
    run: &str,
    agent: &str,
    task: &str,
    amount: &str,
    now: i64,
) -> Result<Proof> {
    let (dispatch, at, sequence, snapshot): (String, i64, i64, String) = s.conn.query_row(
        "SELECT d.id,d.settled_at,e.seq,
            json_array(t.id,t.revision,t.updated_at,t.spec_json,t.created_at,t.branch,
              d.id,d.grant_set_id,d.created_at,d.settled_at,d.evidence_refs_json,
              e.seq,e.projection_json)
           FROM dispatches d JOIN tasks t ON t.id=d.task_id
           JOIN delegated_tasks dt ON dt.task_id=t.id
           JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
               AND g.parent_grant_id=dt.grant_id AND json(g.actions_json)=json(t.requested_scope_json)
           JOIN events e ON e.entity_id=d.id AND e.run_id=t.run_id AND e.event_type='dispatch.settled'
             AND e.revision=2 AND e.created_at=d.settled_at AND e.generation=?3
             AND json_extract(e.projection_json,'$.taskId')=t.id
             AND json_extract(e.projection_json,'$.dispatchId')=d.id
             AND json_extract(e.projection_json,'$.taskState')='completed'
           WHERE t.id=?1 AND t.run_id=?2 AND t.state='completed'
             AND t.active_dispatch_id IS NULL AND t.attempt_count=1
             AND d.agent_id=?5 AND t.agent_id=d.agent_id AND d.environment_id='local'
             AND d.epoch=1 AND d.attempt_seq=1 AND d.submission='accepted'
             AND d.created_at>=t.created_at AND d.settled_at BETWEEN d.created_at AND ?4
             AND d.slot_held=0 AND d.fenced_at IS NULL
             AND d.state='settled' AND d.outcome='succeeded'
             AND NOT EXISTS(SELECT 1 FROM dispatches x WHERE x.task_id=t.id AND x.id!=d.id)
             AND NOT EXISTS(SELECT 1 FROM events x WHERE x.entity_id=d.id AND x.event_type='dispatch.settled'
                AND x.generation=e.generation AND x.seq!=e.seq)
             AND NOT EXISTS(SELECT 1 FROM effects x WHERE x.dispatch_id=d.id AND x.state IN ('prepared','dispatched','unknown'))
             AND NOT EXISTS(SELECT 1 FROM approvals a WHERE a.dispatch_id=d.id AND a.state='open')
             AND NOT EXISTS(SELECT 1 FROM questions q WHERE q.dispatch_id=d.id AND q.status='open')
             AND NOT EXISTS(SELECT 1 FROM budget_reservations b WHERE b.dispatch_id=t.id
               AND b.state IN ('reserved','unknown'))",
        params![task,run,s.generation(),now,agent],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
    ).map_err(|_|denied())?;
    let lifecycle = status::verify_completed_attempt_receipts(s, run, task, &dispatch, at, now)?;
    let binding = grant_lineage::dispatch_binding(s, run, &dispatch, now)?;
    let (debit, charge) = s.review_initial_charge(&dispatch, run, amount, at, now)?;
    let stamp = digest(json!([
        "taomni.delegate.completed.v2",
        snapshot,
        lifecycle,
        binding,
        charge
    ]));
    Ok(Proof {
        dispatch,
        stamp,
        end: Close {
            debit,
            at,
            sequence,
        },
    })
}

pub(super) fn coordinator(
    s: &OrchestrationStore,
    record: &Record,
    run: &str,
    agent: &str,
    amount: &str,
    now: i64,
) -> Result<Checked> {
    let receipt = proof(s, run, agent, &record.child, amount, now)?;
    // The live parent owns this exact branch, not a prior attempt or an
    // assignment made by a different branch with equivalent permissions.
    let valid:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks parent JOIN dispatches d ON d.id=parent.active_dispatch_id
           JOIN delegated_tasks dt ON dt.task_id=?1 AND dt.grant_id=d.grant_set_id
         WHERE parent.id=?2 AND d.task_id=parent.id AND d.id=?3 AND dt.grant_id=?4
           AND parent.run_id=?5 AND d.state='active' AND d.fenced_at IS NULL)",
        params![record.child,record.parent,record.dispatch,record.grant,run],
        |r|r.get(0)
    ).map_err(|_|denied())?;
    if !valid || receipt.end.at < record.at {
        return Err(denied());
    }
    Ok(Checked {
        state: "completed".into(),
        dispatch: Some(receipt.dispatch),
        stamp: receipt.stamp,
        closed: Some(receipt.end),
    })
}

pub(super) fn verify(
    s: &OrchestrationStore,
    parent: &str,
    parent_dispatch: &str,
    run: &str,
    agent: &str,
    id: &str,
    amount: &str,
    now: i64,
    closed: Option<&Close>,
) -> Result<Leaf> {
    let caller = BoundCaller {
        task_id: parent.to_owned(),
        task_role: "coordinator".into(),
        run_id: run.to_owned(),
        dispatch_id: parent_dispatch.to_owned(),
    };
    status::verify_completed_child(s, &caller, id, agent, now, closed.map(|v| v.at))?;
    super::super::alternate::admission(s, id, agent, true, false, now)?;
    let child = proof(s, run, agent, id, amount, now)?;
    // Sequence breaks ties within a millisecond. A contradictory clock
    // or missing start witness cannot establish the opposite order.
    let coordinator_first = match closed {
        None => false,
        Some(p) if child.end.at <= p.at && child.end.sequence < p.sequence => false,
        Some(p) if child.end.at >= p.at && child.end.sequence > p.sequence => {
            let active: bool = s
                .conn
                .query_row(
                    "SELECT count(*)=1 AND count(CASE WHEN e.run_id=?3 AND e.revision=1
                   AND e.seq<?4 AND e.created_at BETWEEN d.created_at AND ?5
                   AND e.projection_json=?6 THEN 1 END)=1
                 FROM events e JOIN dispatches d ON e.entity_id=d.id
                 WHERE e.generation=?1 AND d.id=?2 AND e.event_type='dispatch.active'",
                    params![
                        s.generation(),
                        child.dispatch,
                        run,
                        p.sequence,
                        p.at,
                        json!({"dispatchId":child.dispatch,"taskId":id}).to_string()
                    ],
                    |row| row.get(0),
                )
                .map_err(|_| denied())?;
            if !active {
                return Err(denied());
            }
            true
        }
        _ => return Err(denied()),
    };
    Ok(Leaf {
        view: json!({"taskId":id,"state":"completed","settledNano":child.end.debit.to_string()}),
        stamp: child.stamp,
        settled: Some(child.end.debit),
        coordinator_first,
    })
}
