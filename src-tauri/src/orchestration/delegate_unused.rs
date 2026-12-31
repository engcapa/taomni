//! An empty task list alone is never a receipt. Issue one slot with the
//! desktop decision, consume it with the delegated task, or retire it with
//! the supervisor's confirmed stop. Never upgrade old decisions in place.
use super::{OrchestrationStore, Record, Result, denied, digest, json, nested, params, verified};
use crate::orchestration::{
    actor_io::ProcessExitProof, adapters::LivenessState, scheduler::ClaimedDispatch,
};

pub(super) const POLICY: &str = "delegate.assignment.v1";

fn key(r: &Record) -> String {
    format!("{POLICY}.{}", r.child)
}

fn initial(s: &OrchestrationStore, r: &Record) -> String {
    json!({"issued": digest(json!([POLICY,r.audit(s.generation())]))}).to_string()
}

pub(super) fn issue(s: &OrchestrationStore, r: &Record) -> Result<()> {
    s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![key(r), initial(s, r), r.at],
        )
        .map_err(|_| denied())?;
    Ok(())
}

struct Decision {
    state: &'static str,
    at: i64,
    receipt: String,
}

fn assigned(s: &OrchestrationStore, r: &Record, dispatch: &str, child: &str) -> Result<Decision> {
    let (at, grant): (i64, String) = s
        .conn
        .query_row(
            "SELECT t.created_at,g.id FROM tasks t JOIN delegated_tasks dt ON dt.task_id=t.id
          JOIN grants g ON g.id=dt.grant_id AND g.run_id=t.run_id
          JOIN dispatches d ON d.id=g.dispatch_id AND d.grant_set_id=g.id
         WHERE t.id=?1 AND t.parent_task_id=?2 AND d.id=?3 AND d.task_id=?2
           AND d.created_at<=t.created_at AND t.depth=2 AND t.role='worker'",
            params![child, r.child, dispatch],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| denied())?;
    let receipt = digest(json!([
        initial(s, r),
        "assigned",
        dispatch,
        child,
        grant,
        at
    ]));
    Ok(Decision {
        state: "assigned",
        at,
        receipt,
    })
}

fn retired(
    s: &OrchestrationStore,
    r: &Record,
    dispatch: &str,
    at: i64,
    seq: i64,
) -> Result<Decision> {
    let (run, grant): (String, String) = s
        .conn
        .query_row(
            "SELECT t.run_id,d.grant_set_id FROM tasks t JOIN dispatches d ON d.task_id=t.id
         JOIN events e ON e.entity_id=d.id AND e.run_id=t.run_id AND e.event_type='dispatch.settled'
             AND e.generation=?4 AND e.seq=?5 AND e.revision=2 AND e.created_at=?3
             AND json_extract(e.projection_json,'$.taskId')=t.id
             AND json_extract(e.projection_json,'$.dispatchId')=d.id
             AND json_extract(e.projection_json,'$.taskState')='completed'
         WHERE t.id=?1 AND d.id=?2 AND d.state='settled' AND d.outcome='succeeded'
           AND d.epoch=1 AND d.attempt_seq=1 AND d.environment_id='local'
           AND d.slot_held=0 AND d.fenced_at IS NULL AND d.settled_at=?3
           AND t.state='completed' AND t.active_dispatch_id IS NULL AND t.attempt_count=1
           AND NOT EXISTS(SELECT 1 FROM tasks WHERE parent_task_id=t.id)
           AND NOT EXISTS(SELECT 1 FROM delegated_tasks WHERE grant_id=d.grant_set_id)
           AND NOT EXISTS(SELECT 1 FROM grants WHERE parent_grant_id=d.grant_set_id)",
            params![r.child, dispatch, at, s.generation(), seq],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| denied())?;
    let receipt = digest(json!([
        initial(s, r),
        "unused",
        run,
        dispatch,
        grant,
        at,
        seq
    ]));
    Ok(Decision {
        state: "unused",
        at,
        receipt,
    })
}

impl Decision {
    fn value(&self) -> String {
        json!({"decision":self.state,"binding":self.receipt}).to_string()
    }

    fn verify(&self, s: &OrchestrationStore, r: &Record, now: i64) -> Result<()> {
        let valid: bool = s
            .conn
            .query_row(
                "SELECT count(*)=1 AND count(CASE WHEN a.actor='core' AND a.policy=?2
                AND a.decision=?3 AND a.result=?4 AND a.created_at=?5
                AND x.value_json=?4 AND x.updated_at=?5 THEN 1 END)=1
             FROM audit_log a JOIN settings x ON x.key=a.operation_id WHERE a.operation_id=?1",
                params![key(r), POLICY, self.state, self.value(), self.at],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        if !valid || self.at < r.at || self.at > now {
            return Err(denied());
        }
        Ok(())
    }

    fn record(&self, s: &OrchestrationStore, r: &Record, now: i64) -> Result<()> {
        let changed=s.conn.execute(
            "UPDATE settings SET value_json=?2,updated_at=?3 WHERE key=?1 AND value_json=?4 AND updated_at=?5
                AND NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
            params![key(r),self.value(),self.at,initial(s,r),r.at],
        ).map_err(|_|denied())?;
        if changed != 1 {
            return Err(denied());
        }
        s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'core',?2,?3,?4,?5)",
                params![key(r), POLICY, self.state, self.value(), self.at],
            )
            .map_err(|_| denied())?;
        self.verify(s, r, now)
    }
}

// The caller owns create_delegation. A later budget refusal rolls back
// both records and the child, so the original assignment remains usable.
pub(in crate::orchestration) fn consume(
    s: &OrchestrationStore,
    parent: &str,
    child: &str,
    grant: &str,
    now: i64,
) -> Result<()> {
    if !nested(s, parent)? {
        return Ok(());
    }
    let r = verified(s, parent, now)?;
    if r.leaf_policy.is_none() {
        return Ok(());
    }
    let dispatch: String = s
        .conn
        .query_row(
            "SELECT d.id FROM dispatches d JOIN tasks t ON t.active_dispatch_id=d.id
            WHERE t.id=?1 AND d.task_id=t.id AND d.grant_set_id=?2 AND d.state='active'",
            params![parent, grant],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    assigned(s, &r, &dispatch, child)?.record(s, &r, now)
}

// No automatic recovery, manual settlement, fenced handoff or inferred
// process death can make a coordinator eligible for this path.
pub(in crate::orchestration) fn retire(
    s: &OrchestrationStore,
    claim: &ClaimedDispatch,
    proof: &ProcessExitProof,
    seq: u64,
    now: i64,
) -> Result<()> {
    if s.conn.is_autocommit()
        || !cfg!(target_os = "linux")
        || !proof.confirmed_exited
        || proof.liveness != LivenessState::ExitedReclaimed
        || !proof.pid.is_some_and(|pid| pid > 0)
        || claim.resumed
        || claim.epoch != 1
        || claim.attempt_seq != 1
        || !nested(s, &claim.task_id)?
    {
        return Ok(());
    }
    let Ok(r) = verified(s, &claim.task_id, now) else {
        return Ok(());
    };
    let Ok(seq) = i64::try_from(seq) else {
        return Ok(());
    };
    if r.leaf_policy.is_none() {
        return Ok(());
    }
    let Ok(decision) = retired(s, &r, &claim.dispatch_id, now, seq) else {
        return Ok(());
    };
    let matches: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1 AND run_id=?2)",
            params![claim.task_id, claim.run_id],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    if !matches {
        return Ok(());
    }
    // The exit remains valid even if the optional evidence cannot be
    // recorded. Never retain half of the transition on an audit failure.
    s.conn
        .execute_batch("SAVEPOINT unused_assignment")
        .map_err(|_| denied())?;
    let sql = if decision.record(s, &r, now).is_ok() {
        "RELEASE unused_assignment"
    } else {
        "ROLLBACK TO unused_assignment; RELEASE unused_assignment"
    };
    s.conn.execute_batch(sql).map_err(|_| denied())
}

pub(super) fn review(
    s: &OrchestrationStore,
    r: &Record,
    dispatch: Option<&str>,
    child: Option<&str>,
    close: Option<(i64, i64)>,
    now: i64,
) -> Result<Option<String>> {
    if r.leaf_policy.is_none() {
        return if child.is_none() && close.is_some() {
            Err(denied())
        } else {
            Ok(None)
        };
    }
    let decision = if let Some(id) = child {
        assigned(s, r, dispatch.ok_or_else(denied)?, id)?
    } else if let Some((at, sequence)) = close {
        retired(s, r, dispatch.ok_or_else(denied)?, at, sequence)?
    } else {
        let ready:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3
                AND NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1))",
            params![key(r),initial(s,r),r.at],|row|row.get(0)
        ).map_err(|_|denied())?;
        if !ready {
            return Err(denied());
        }
        return Ok(Some(initial(s, r)));
    };
    decision.verify(s, r, now)?;
    Ok(Some(decision.receipt))
}
