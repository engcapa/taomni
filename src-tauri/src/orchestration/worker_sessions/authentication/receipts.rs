//! The original session audit stays unique. The second decision is
//! addressed separately and contains only an operation-bound digest.
//! Recovery already interrupts any outstanding 'reading' session.
use super::*;
use rusqlite::params;

fn key(op: &Operation) -> String {
    format!("{POLICY}.{}", op.id)
}

pub(super) fn phase(
    op: &Operation,
    s: &OrchestrationStore,
    expected: &str,
    proof: Option<&Proof>,
) -> Result<()> {
    let a = &op.approval.access;
    target(op)?;
    let state = if expected == "ready" {
        "ready"
    } else {
        "reading"
    };
    let now = now_ms();
    let matches: bool = s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
         WHERE r.operation_id=?1 AND r.generation=?2 AND r.task_id=?3 AND r.dispatch_id=?4
           AND r.epoch=?5 AND r.action=?6 AND r.target_digest=?7 AND r.state=?8
           AND r.expires_at=?9 AND r.started_at<=r.updated_at AND r.updated_at<=?10
           AND r.expires_at-r.started_at<=90000 AND r.expires_at>?10
           AND a.actor='desktop:main' AND a.policy=?11 AND a.decision='confirmed'
           AND a.result=?12 AND a.created_at=r.started_at
           AND (SELECT count(*) FROM audit_log WHERE operation_id=r.operation_id)=1
           AND (SELECT count(*) FROM audit_log WHERE operation_id=?13)=?14)",
        params![op.id,a.generation,a.task,a.dispatch,a.epoch,REVISION,op.approval.resource.digest(),
            state,op.expires,now,a.scope.policy(),expected,key(op),i64::from(proof.is_some())],
        |r|r.get(0)
    ).map_err(|_|denied())?;
    if !matches || s.generation() != a.generation {
        return Err(denied());
    }
    if let Some(proof) = proof {
        let decision = if expected == SUBMITTING {
            "approved"
        } else {
            "consumed"
        };
        let valid:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1 AND actor='desktop:main'
              AND policy=?2 AND decision=?3 AND result=?4 AND created_at=?5)",
            params![key(op),POLICY,decision,proof.digest,proof.at],|r|r.get(0)
        ).map_err(|_|denied())?;
        if !valid
            || proof.at > now
            || proof.at < proof.round.created
            || proof.at >= proof.round.expires
        {
            return Err(denied());
        }
    }
    Ok(())
}

pub(super) fn advance(op: &Operation, s: &OrchestrationStore, from: &str, to: &str) -> Result<()> {
    if s.conn
        .execute(
            "UPDATE audit_log SET result=?1 WHERE operation_id=?2 AND result=?3
         AND actor='desktop:main' AND policy=?4 AND decision='confirmed'",
            params![to, op.id, from, Scope::SshRevision.policy()],
        )
        .map_err(|_| denied())?
        != 1
    {
        return Err(denied());
    }
    op.event(s, to, now_ms())?;
    Ok(())
}

pub(super) fn submit(op: &Operation, s: &OrchestrationStore, proof: &Proof) -> Result<()> {
    let saved = s
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT ?1,'desktop:main',?2,'approved',?3,?4
         WHERE NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
            params![key(op), POLICY, proof.digest, proof.at],
        )
        .map_err(|_| denied())?;
    if saved != 1 {
        return Err(denied());
    }
    advance(op, s, PENDING, SUBMITTING)?;
    phase(op, s, SUBMITTING, Some(proof))
}

pub(super) fn accepted(op: &Operation, s: &OrchestrationStore, proof: &Proof) -> Result<()> {
    if s.conn
        .execute(
            "UPDATE audit_log SET decision='consumed' WHERE operation_id=?1 AND policy=?2
            AND decision='approved' AND result=?3 AND actor='desktop:main' AND created_at=?4",
            params![key(op), POLICY, proof.digest, proof.at],
        )
        .map_err(|_| denied())?
        != 1
    {
        return Err(denied());
    }
    advance(op, s, SUBMITTING, "reading")?;
    phase(op, s, "reading", Some(proof))
}

impl Slot {
    pub(in crate::orchestration::worker_sessions) fn pending(
        &self,
        op: &Operation,
        store: &OrchestrationStore,
    ) -> Result<bool> {
        let slot = self.0.lock().map_err(|_| denied())?;
        match &*slot {
            State::Waiting { round, sender, .. }
                if round.current(now_ms()) && !sender.is_closed() =>
            {
                phase(op, store, PENDING, None)?;
            }
            State::Submitted(proof) if proof.round.current(now_ms()) => {
                op.approval
                    .owner
                    .upgrade()
                    .ok_or_else(denied)?
                    .with_owner_subscription(&proof.subscription, || Ok(()))?;
                phase(op, store, SUBMITTING, Some(proof))?;
            }
            State::Initial => return Ok(false),
            State::Verified(_) => {
                drop(slot);
                self.check_delivery(op, store, false)?;
                return Ok(false);
            }
            _ => return Err(denied()),
        }
        Ok(true)
    }

    pub(in crate::orchestration::worker_sessions) fn check_delivery(
        &self,
        op: &Operation,
        s: &OrchestrationStore,
        ready: bool,
    ) -> Result<()> {
        if op.approval.access.scope != Scope::SshRevision
            || op
                .approval
                .remote()
                .map_err(|_| denied())?
                .source
                .target
                .authenticator_id()
                .is_none()
        {
            return Ok(());
        }
        let slot = self.0.lock().map_err(|_| denied())?;
        let State::Verified(proof) = &*slot else {
            return Err(denied());
        };
        op.approval
            .owner
            .upgrade()
            .ok_or_else(denied)?
            .with_owner_subscription(&proof.subscription, || Ok(()))?;
        // The challenge deadline binds authorization and authentication.
        // Once verified, the original operation deadline governs delivery.
        if !proof.round.connection.load(Ordering::Acquire) {
            return Err(denied());
        }
        phase(op, s, if ready { "ready" } else { "reading" }, Some(proof))
    }
}
