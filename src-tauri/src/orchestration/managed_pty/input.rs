//! A reviewed line is bound to one dispatch, the current verified screen and
//! the exact earlier effects. No text is copied into the ledger or audit log.
use super::{
    review::{Answer, Ticket},
    *,
};
use crate::orchestration::{
    billing_admission::BudgetTurn,
    effects::{EffectIntent, EffectState},
    scheduler::{store_err, store_msg_err},
    worker_authority::budget,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(in crate::orchestration) struct ApprovedInput<'a> {
    session: &'a Session,
    turn: String,
}

impl ApprovedInput<'_> {
    pub(in crate::orchestration) fn id(&self) -> &str {
        &self.turn
    }

    pub(in crate::orchestration) fn matches(&self, task: &str, dispatch: &str) -> bool {
        self.session.task == task && self.session.dispatch == dispatch
    }
}

impl Panel {
    pub(super) fn verify_history(
        &self,
        s: &OrchestrationStore,
        session: &Session,
        mut pending: Option<(&str, &str)>,
    ) -> Result<()> {
        let mut checks = s
            .conn
            .prepare(
                "SELECT dispatch_id, state, operation_id, request_id FROM effects
            WHERE task_id=?1 AND kind='pty.input' AND state!='failed' LIMIT 10",
            )
            .map_err(|_| denied())?;
        let mut rows = checks.query([&session.task]).map_err(|_| denied())?;
        let mut expected = self.confirmed.iter().cloned().collect::<BTreeSet<_>>();
        if expected.len() != self.confirmed.len() {
            return Err(denied());
        }
        while let Some(row) = rows.next().map_err(|_| denied())? {
            let get = |index: usize| row.get::<_, String>(index).map_err(|_| denied());
            if get(0)? != session.dispatch {
                return Err(denied());
            }
            let id = get(2)?;
            let review = get(3)?;
            match get(1)?.as_str() {
                "confirmed" if expected.remove(&(id.clone(), review.clone())) => {}
                "dispatched" if pending == Some((id.as_str(), review.as_str())) => pending = None,
                _ => return Err(denied()),
            }
        }
        if !expected.is_empty() || pending.is_some() {
            return Err(denied());
        }
        Ok(())
    }
}

struct Submission {
    ticket: Ticket,
    ordinal: usize,
    turn: String,
    id: String,
}

fn prepare(owner: &OrchestrationService, session: &Session, answer: &Answer) -> Result<Submission> {
    owner.commit_admitted(COMMAND, session.vault, |s| {
        let access = session.access(owner, s)?;
        let mut panel = session.panel.lock().map_err(|_| denied())?;
        let now = now_ms();
        let ticket = panel.ticket.take().ok_or_else(denied)?;
        if let Err(error) = panel.verify(session, &access, answer, &ticket, now) {
            panel.ticket = Some(ticket);
            return Err(error);
        }
        panel.verify_history(s, session, None)?;
        let ordinal = panel.confirmed.len() + 1;
        if ordinal > usize::from(session.preset.max_inputs()) {
            return Err(denied());
        }
        let turn = if ordinal == 1 {
            "turn-1".to_owned()
        } else {
            let approval = ApprovedInput {
                session,
                turn: format!("pty-line-{ordinal}"),
            };
            if !s.reserve_action_budget(
                &session.run,
                &session.task,
                &session.dispatch,
                BudgetTurn::Terminal(&approval),
                now,
            )? || budget(s, &session.dispatch, &approval.turn, now, None)? != access.reservation
            {
                // A denied continuation must not change a live task's state,
                // prior holds, warning flags or queue eligibility.
                return Err(denied());
            }
            approval.turn
        };
        let id = uuid::Uuid::new_v4().to_string();
        s.prepare_effect(
            "desktop:main",
            "pty.input.once.v2",
            &EffectIntent {
                operation_id: id.clone(),
                run_id: session.run.clone(),
                task_id: session.task.clone(),
                dispatch_id: session.dispatch.clone(),
                request_id: answer.review.clone(),
                kind: "pty.input".into(),
                target_ref: session.agent.clone(),
            },
            now,
        )?;
        s.mark_effect_dispatched(&id, now)?;
        Ok(Submission {
            ticket,
            turn,
            id,
            ordinal,
        })
    })
}

impl Submission {
    fn issue(
        &self,
        owner: &OrchestrationService,
        session: &Session,
        answer: &Answer,
    ) -> Result<EffectState> {
        let s = owner.store_guard()?;
        let access = session.access(owner, &s)?;
        let mut panel = session.panel.lock().map_err(|_| denied())?;
        panel.verify_history(&s, session, Some((&self.id, &answer.review)))?;
        let _authority = owner.authority_guard(COMMAND, session.vault)?;
        if session.stop.is_cancelled()
            || panel.ticket.is_some()
            || self.ordinal != panel.confirmed.len() + 1
            || budget(&s, &session.dispatch, &self.turn, now_ms(), None)? != access.reservation
        {
            return Err(denied());
        }
        panel.verify(session, &access, answer, &self.ticket, now_ms())?;
        let prompt = self.ticket.prompt.as_ref().ok_or_else(denied)?;
        panel.anchor = Some(panel.screen.anchor(prompt));
        panel.delivery = Delivery::Sending;
        let master = panel.master.as_ref().ok_or_else(denied)?;
        let written = master.send_line(prompt);
        Ok(if written.is_ok_and(|n| n == prompt.len() + 1) {
            EffectState::Confirmed
        } else {
            EffectState::Unknown
        })
    }
}

pub(super) fn send(
    owner: &OrchestrationService,
    session: &Session,
    answer: &Answer,
) -> Result<Value> {
    let input = prepare(owner, session, answer)?;
    // Every rejection before the nonblocking write is known not to have
    // reached the peer. After the syscall, only an exact count is known.
    let result = input
        .issue(owner, session, answer)
        .unwrap_or(EffectState::Failed);
    let status = match result {
        EffectState::Confirmed => "written",
        EffectState::Failed => "failed",
        _ => "unknown",
    };
    let saved=owner.commit(|s|{
        let now=now_ms();
        s.settle_effect(&input.id,result,None,None,None,now)?;
        if result==EffectState::Failed && input.ordinal>1{
            s.release_unstarted_budget_turn(&session.dispatch,&input.turn,now)?;
        }
        s.conn.execute("UPDATE audit_log SET result=?1 WHERE operation_id=?2", params![status,input.id])
            .map_err(|e|store_err("record terminal submission",e))?;
        s.append_event(Some(&session.run),&session.dispatch,session.epoch,"pty.input",
            &json!({"operationId":input.id,"status":status,"ordinal":input.ordinal,"turnId":input.turn}),now)
            .map_err(|e|store_msg_err(&e))?;
        Ok(())
    });
    let mut panel = session.panel.lock().map_err(|_| denied())?;
    panel.ticket = None;
    panel.delivery = match (result, saved.is_ok()) {
        (EffectState::Confirmed, true) => {
            panel
                .confirmed
                .push((input.id.clone(), answer.review.clone()));
            Delivery::Written
        }
        (EffectState::Failed, true) if input.ordinal > 1 => Delivery::Written,
        (EffectState::Failed, true) => Delivery::Waiting,
        _ => Delivery::Unknown,
    };
    saved?;
    if result == EffectState::Failed {
        return Err(denied());
    }
    Ok(
        json!({"status":status,"review":answer.review,"operationId":input.id,"ordinal":input.ordinal}),
    )
}
