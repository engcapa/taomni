//! One read, one short-lived challenge, one non-repeatable line. Terminal
//! output is untrusted display text and is never a permission or exit signal.
use super::{access::Access, *};
use crate::orchestration::{
    contract::{WorkerDoneParams, WorkerOutcome},
    effects::{EffectIntent, EffectState},
    scheduler::{store_err, store_msg_err},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const TTL: i64 = 60_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    task_id: String,
    dispatch_id: String,
    answer: Option<Answer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Answer {
    review: String,
    confirmed: bool,
    action: Action,
}

#[derive(Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Action {
    Send,
    Accept,
    Fail,
}

pub(super) struct Ticket {
    review: String,
    expires: i64,
    nonce: String,
}

impl Panel {
    fn status(&self) -> &'static str {
        if self.exit.is_some() {
            return "exited";
        }
        match self.delivery {
            Delivery::Waiting => "waiting",
            Delivery::Sending => "sending",
            Delivery::Written => "written",
            Delivery::Unknown => "unknown",
        }
    }

    fn signature(&self, session: &Session, access: &Access, expires: i64, nonce: &str) -> String {
        let payload = json!([
            "taomni.pty.review.v1",
            nonce,
            session.id,
            session.vault,
            session.run,
            session.task,
            session.dispatch,
            session.epoch,
            session.preset.binding(),
            session.grant,
            access.reservation,
            access.revision,
            access.prompt,
            self.screen.bytes,
            self.screen.text(),
            self.screen.hints,
            self.status(),
            self.delivery == Delivery::Written,
            self.exit,
            expires
        ]);
        hex::encode(Sha256::digest(payload.to_string()))
    }

    fn preview(&mut self, session: &Session, access: &Access, now: i64) -> Result<Value> {
        let fresh = self.read()?;
        let expires = now.checked_add(TTL).ok_or_else(denied)?;
        let nonce = uuid::Uuid::new_v4().to_string();
        let review = self.signature(session, access, expires, &nonce);
        let ready = fresh
            && self.screen.readable()
            && self.delivery == Delivery::Waiting
            && self.exit.is_none();
        self.ticket = Some(Ticket {
            review: review.clone(),
            expires,
            nonce,
        });
        Ok(json!({
            "status":self.status(),"review":review,"expiresAtMs":expires,"text":self.screen.text(),
            "bytes":self.screen.bytes,"hints":self.screen.hints,"truncated":self.screen.truncated,
            "canSend":ready,"prompt":if ready {Some(&access.prompt)}else{None},
            "written":self.delivery==Delivery::Written,"exitCode":self.exit,
            "canAccept":self.exit==Some(0)&&self.delivery==Delivery::Written,
        }))
    }

    fn verify(
        &mut self,
        session: &Session,
        access: &Access,
        answer: &Answer,
        now: i64,
    ) -> Result<()> {
        let current = self.read()?;
        let ticket = self.ticket.as_ref().ok_or_else(denied)?;
        if !answer.confirmed
            || now >= ticket.expires
            || ticket.review != answer.review
            || self.signature(session, access, ticket.expires, &ticket.nonce) != ticket.review
            || self.screen.blocked
        {
            return Err(denied());
        }
        match answer.action {
            Action::Send
                if self.exit.is_none()
                    && self.delivery == Delivery::Waiting
                    && current
                    && self.screen.readable() =>
            {
                Ok(())
            }
            Action::Accept if self.exit == Some(0) && self.delivery == Delivery::Written => Ok(()),
            Action::Fail if self.exit.is_some() && self.delivery != Delivery::Sending => Ok(()),
            _ => Err(denied()),
        }
    }
}

fn send(owner: &OrchestrationService, session: &Session, answer: &Answer) -> Result<Value> {
    let id = uuid::Uuid::new_v4().to_string();
    let ticket=owner.commit_admitted(COMMAND,session.vault,|s|{
        let access=session.access(owner,s)?;
        let mut panel=session.panel.lock().map_err(|_|denied())?;
        panel.verify(session,&access,answer,now_ms())?;
        let exists:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM effects WHERE task_id=?1 AND kind='pty.input' AND state!='failed')",
            [&session.task],|r|r.get(0)).map_err(|_|denied())?;
        if exists{return Err(denied());}
        let now=now_ms();
        s.prepare_effect("desktop:main","pty.input.once.v1",&EffectIntent{
            operation_id:id.clone(),run_id:session.run.clone(),task_id:session.task.clone(),
            dispatch_id:session.dispatch.clone(),request_id:answer.review.clone(),
            kind:"pty.input".into(),target_ref:session.agent.clone(),
        },now)?;
        s.mark_effect_dispatched(&id,now)?;
        panel.ticket.take().ok_or_else(denied)
    })?;

    // An intent is durable before the first byte. No second caller can
    // prepare another intent while this one remains unsettled.
    let issue = || -> Result<EffectState> {
        let s = owner.store_guard()?;
        let access = session.access(owner, &s)?;
        let mut panel = session.panel.lock().map_err(|_| denied())?;
        let _authority = owner.authority_guard(COMMAND, session.vault)?;
        if session.stop.is_cancelled() || panel.ticket.is_some() {
            return Err(denied());
        }
        panel.ticket = Some(ticket);
        panel.verify(session, &access, answer, now_ms())?;
        panel.ticket = None;
        panel.delivery = Delivery::Sending;
        let master = panel.master.as_ref().ok_or_else(denied)?;
        let written = master.send_line(&access.prompt);
        Ok(if written.is_ok_and(|n| n == access.prompt.len() + 1) {
            EffectState::Confirmed
        } else {
            EffectState::Unknown
        })
    };
    let result = issue().unwrap_or(EffectState::Failed);
    let status = match result {
        EffectState::Confirmed => "written",
        EffectState::Failed => "failed",
        _ => "unknown",
    };
    let saved = owner.commit(|s| {
        let now = now_ms();
        s.settle_effect(&id, result, None, None, None, now)?;
        s.conn
            .execute(
                "UPDATE audit_log SET result=?1 WHERE operation_id=?2",
                params![status, id],
            )
            .map_err(|e| store_err("record terminal submission", e))?;
        s.append_event(
            Some(&session.run),
            &session.dispatch,
            session.epoch,
            "pty.input",
            &json!({"operationId":id,"status":status}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        Ok(())
    });
    let mut panel = session.panel.lock().map_err(|_| denied())?;
    panel.ticket = None;
    panel.delivery = match (result, saved.is_ok()) {
        (EffectState::Confirmed, true) => Delivery::Written,
        (EffectState::Failed, true) => Delivery::Waiting,
        _ => Delivery::Unknown,
    };
    saved?;
    if result == EffectState::Failed {
        return Err(denied());
    }
    Ok(json!({"status":status,"review":answer.review,"operationId":id}))
}

fn finish(owner: &OrchestrationService, session: &Session, answer: &Answer) -> Result<Value> {
    owner.commit_admitted(COMMAND,session.vault,|s|{
        let access=session.access(owner,s)?;
        let mut panel=session.panel.lock().map_err(|_|denied())?;
        let now=now_ms();
        panel.verify(session,&access,answer,now)?;
        let accepted=answer.action==Action::Accept;
        let code=panel.exit.ok_or_else(denied)?;
        if accepted{
            let verified:bool=s.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM effects WHERE dispatch_id=?1 AND task_id=?2 AND kind='pty.input' AND state='confirmed')",
                params![session.dispatch,session.task],|r|r.get(0)).map_err(|_|denied())?;
            if !verified{return Err(denied());}
        }
        let outcome=if accepted{WorkerOutcome::Succeeded}else{WorkerOutcome::Failed};
        let (mut receipt,_)=s.worker_done(&WorkerDoneParams{
            task_id:session.task.clone(),dispatch_id:session.dispatch.clone(),revision:access.revision.to_string(),
            outcome,evidence_refs:vec![format!("pty-review:{}",answer.review)],
        },now)?;
        s.append_event(Some(&session.run),&session.dispatch,session.epoch,"pty.reviewed",
            &json!({"accepted":accepted,"exitCode":code,"bytes":panel.screen.bytes}),now)
            .map_err(|e|store_msg_err(&e))?;
        panel.ticket=None;
        receipt["review"]=json!(answer.review);
        Ok(receipt)
    })
}

pub(crate) fn execute(
    owner: &OrchestrationService,
    window: &str,
    epoch: u64,
    request: Request,
) -> Result<Value> {
    if window != "main" || owner.generation() != request.generation || !owner.is_primary_writer() {
        return Err(denied());
    }
    let session = owner.pty_sessions.resolve(&request.dispatch_id)?;
    if session.task != request.task_id || session.vault != epoch {
        return Err(denied());
    }
    let mut view = match request.answer {
        Some(answer) if answer.action == Action::Send => send(owner, &session, &answer)?,
        Some(answer) => finish(owner, &session, &answer)?,
        None => {
            let s = owner.store_guard()?;
            let access = session.access(owner, &s)?;
            session
                .panel
                .lock()
                .map_err(|_| denied())?
                .preview(&session, &access, now_ms())?
        }
    };
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    view["generation"] = json!(request.generation);
    view["taskId"] = json!(request.task_id);
    view["dispatchId"] = json!(request.dispatch_id);
    view["agentId"] = json!(session.agent);
    view["version"] = json!(session.preset.version);
    Ok(view)
}
