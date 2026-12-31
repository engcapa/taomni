//! One read, one short-lived challenge, one non-repeatable line. Terminal
//! output is untrusted display text and is never a permission or exit signal.
use super::{access::Access, *};
use crate::orchestration::{
    contract::{WorkerDoneParams, WorkerOutcome},
    scheduler::store_msg_err,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[path = "capture.rs"]
pub(super) mod capture;

const TTL: i64 = 60_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    task_id: String,
    dispatch_id: String,
    answer: Option<Answer>,
    propose: Option<Proposal>,
    #[serde(default, deserialize_with = "capture::present")]
    capture: Option<capture::Request>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Proposal {
    review: String,
    prompt: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Answer {
    pub(super) review: String,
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
    pub(super) prompt: Option<Zeroizing<String>>,
    can_propose: bool,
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

    fn signature(&self, session: &Session, access: &Access, ticket: &Ticket) -> String {
        let payload = json!([
            "taomni.pty.review.v3",
            ticket.nonce,
            ticket.prompt.as_ref().map(|p| p.as_str()),
            ticket.can_propose,
            self.confirmed,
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
            self.screen.display.snapshot(),
            self.screen.hints,
            self.screen.shell_hint,
            self.status(),
            self.delivery == Delivery::Written,
            self.exit,
            ticket.expires
        ]);
        hex::encode(Sha256::digest(payload.to_string()))
    }

    fn changed(&self, session: &Session) -> bool {
        self.delivery == Delivery::Written
            && self.exit.is_none()
            && !self.confirmed.is_empty()
            && self.confirmed.len() < usize::from(session.preset.max_inputs())
            && self
                .anchor
                .as_ref()
                .is_some_and(|a| self.screen.changed_since(a))
    }

    fn preview(
        &mut self,
        session: &Session,
        access: &Access,
        now: i64,
        proposal: Option<Proposal>,
    ) -> Result<Value> {
        self.capture = None;
        let fresh = self.read()?;
        let ready = fresh && self.screen.readable() && self.exit.is_none();
        let changed = ready && self.changed(session);
        let prompt = match proposal {
            Some(proposal) => {
                let line = Zeroizing::new(proposal.prompt);
                let previous = self.ticket.take().ok_or_else(denied)?;
                if !changed
                    || !previous.can_propose
                    || !pty_catalog::valid_prompt(&line)
                    || !self.matches(session, access, &previous, &proposal.review, now)
                {
                    return Err(denied());
                }
                Some(line)
            }
            None if ready && self.delivery == Delivery::Waiting && self.confirmed.is_empty() => {
                Some(Zeroizing::new(access.prompt.clone()))
            }
            None => None,
        };
        let expires = now.checked_add(TTL).ok_or_else(denied)?;
        let mut ticket = Ticket {
            nonce: uuid::Uuid::new_v4().to_string(),
            review: String::new(),
            expires,
            can_propose: changed && prompt.is_none(),
            prompt,
        };
        ticket.review = self.signature(session, access, &ticket);
        let mut view = json!({
            "status":self.status(),"review":ticket.review,"expiresAtMs":expires,"text":self.screen.text(),
            "viewport":self.screen.display.snapshot(),
            "bytes":self.screen.bytes,"hints":self.screen.hints,"truncated":self.screen.truncated,
            "canPropose":ticket.can_propose,"writtenCount":self.confirmed.len(),
            "canSend":ticket.prompt.is_some(),"prompt":ticket.prompt.as_ref().map(|p|p.as_str()),
            "written":self.delivery==Delivery::Written,"exitCode":self.exit,
            "canAccept":self.exit==Some(0)&&self.delivery==Delivery::Written,
            "turnNano":access.turn_nano,
        });
        if let Some(hint) = self.screen.shell_hint {
            view["shellHint"] = json!(hint);
        }
        self.ticket = Some(ticket);
        Ok(view)
    }

    fn matches(
        &self,
        session: &Session,
        access: &Access,
        ticket: &Ticket,
        review: &str,
        now: i64,
    ) -> bool {
        now < ticket.expires
            && ticket.review == review
            && self.signature(session, access, ticket) == ticket.review
            && !self.screen.blocked
    }

    pub(super) fn verify(
        &mut self,
        session: &Session,
        access: &Access,
        answer: &Answer,
        ticket: &Ticket,
        now: i64,
    ) -> Result<()> {
        let current = self.read()?;
        if !answer.confirmed || !self.matches(session, access, ticket, &answer.review, now) {
            return Err(denied());
        }
        match answer.action {
            Action::Send
                if self.exit.is_none()
                    && current
                    && self.screen.readable()
                    && ticket.prompt.is_some()
                    && !ticket.can_propose
                    && (self.changed(session)
                        || (self.delivery == Delivery::Waiting && self.confirmed.is_empty())) =>
            {
                Ok(())
            }
            Action::Accept
                if self.exit == Some(0)
                    && self.delivery == Delivery::Written
                    && !self.confirmed.is_empty() =>
            {
                Ok(())
            }
            Action::Fail if self.exit.is_some() && self.delivery != Delivery::Sending => Ok(()),
            _ => Err(denied()),
        }
    }
}

fn finish(owner: &OrchestrationService, session: &Session, answer: &Answer) -> Result<Value> {
    owner.commit_admitted(COMMAND, session.vault, |s| {
        let access = session.access(owner, s)?;
        let mut panel = session.panel.lock().map_err(|_| denied())?;
        let now = now_ms();
        let ticket = panel.ticket.take().ok_or_else(denied)?;
        if let Err(err) = panel.verify(session, &access, answer, &ticket, now) {
            panel.ticket = Some(ticket);
            return Err(err);
        }
        let accepted = answer.action == Action::Accept;
        let code = panel.exit.ok_or_else(denied)?;
        if accepted {
            panel.verify_history(s, session, None)?;
        }
        let outcome = if accepted {
            WorkerOutcome::Succeeded
        } else {
            WorkerOutcome::Failed
        };
        let (mut receipt, _) = s.worker_done(
            &WorkerDoneParams {
                task_id: session.task.clone(),
                dispatch_id: session.dispatch.clone(),
                revision: access.revision.to_string(),
                outcome,
                evidence_refs: vec![format!("pty-review:{}", answer.review)],
            },
            now,
        )?;
        s.append_event(
            Some(&session.run),
            &session.dispatch,
            session.epoch,
            "pty.reviewed",
            &json!({"accepted":accepted,"exitCode":code,"bytes":panel.screen.bytes,
                "writtenCount":panel.confirmed.len(),
                "binding":exit_record::review_marker(&session.dispatch,&answer.review)}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        panel.ticket = None;
        receipt["writtenCount"] = json!(panel.confirmed.len());
        receipt["review"] = json!(answer.review);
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
    if usize::from(request.answer.is_some())
        + usize::from(request.propose.is_some())
        + usize::from(request.capture.is_some())
        > 1
    {
        return Err(denied());
    }
    let mut view = match request.answer {
        Some(answer) if answer.action == Action::Send => input::send(owner, &session, &answer)?,
        Some(answer) => finish(owner, &session, &answer)?,
        None => {
            let s = owner.store_guard()?;
            let access = session.access(owner, &s)?;
            let mut panel = session.panel.lock().map_err(|_| denied())?;
            if let Some(action) = request.capture {
                panel.page(&session, &access, now_ms(), action)?
            } else {
                panel.preview(&session, &access, now_ms(), request.propose)?
            }
        }
    };
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    view["generation"] = json!(request.generation);
    view["taskId"] = json!(request.task_id);
    view["dispatchId"] = json!(request.dispatch_id);
    view["agentId"] = json!(session.agent);
    view["maxInputs"] = json!(session.preset.max_inputs());
    view["peerRef"] = json!(session.preset.binding());
    view["version"] = json!(session.preset.version);
    Ok(view)
}
