//! An owner may separately disclose one already-resolved public C++
//! source line to this same main subscription. This never launches a
//! process, sends source to a Worker, or guesses any other occurrence.
use super::{
    Access, Operation, OrchestrationService, OrchestrationStore, Projection, Result, Scope, denied,
    now_ms, workspace,
};
use selection::{Selection, public_label};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use uuid::Uuid;
use zeroize::Zeroizing;

mod selection;
#[cfg(test)]
mod tests;

const REVIEW_MS: i64 = 20_000;
const DISPLAY_MS: i64 = 10_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    subscription_id: String,
    operation_id: String,
    command: Command,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Review {
        selection: Selection,
    },
    Show {
        selection: Selection,
        ticket: String,
        proof: String,
        public_line: bool,
        owner_only: bool,
    },
    Current {
        ticket: String,
        proof: String,
    },
    Dismiss {
        ticket: String,
        proof: String,
    },
}

// No content survives the response. An operation has only one private
// review or display permit and no authority survives its removal.
#[derive(Default)]
pub(super) struct Slot(Mutex<Option<Permit>>);

struct Permit {
    ticket: String,
    proof: String,
    expires: i64,
    visible: bool,
}

impl Permit {
    fn issue(proof: String, expires: i64, now: i64, visible: bool) -> Result<Self> {
        let duration = if visible { DISPLAY_MS } else { REVIEW_MS };
        if now >= expires {
            return Err(denied());
        }
        Ok(Self {
            ticket: Uuid::new_v4().to_string(),
            proof,
            visible,
            expires: expires.min(now.saturating_add(duration)),
        })
    }
    fn response(&self, status: &str) -> Value {
        json!({"ticket":self.ticket,"proof":self.proof,"expiresAtMs":self.expires,"status":status})
    }
}

impl Slot {
    fn review(&self, proof: String, deadline: i64, now: i64) -> Result<Value> {
        let mut slot = self.0.lock().map_err(|_| denied())?;
        if slot.as_ref().is_some_and(|p| p.visible && now < p.expires) {
            return Err(denied());
        }
        let next = Permit::issue(proof, deadline, now, false)?;
        let value = next.response("review");
        *slot = Some(next);
        Ok(value)
    }

    fn take(&self, ticket: &str, proof: &str, matched: bool, now: i64) -> Result<i64> {
        let mut slot = self.0.lock().map_err(|_| denied())?;
        if !slot
            .as_ref()
            .is_some_and(|p| !p.visible && p.ticket == ticket)
        {
            return Err(denied());
        }
        let old = slot.take().ok_or_else(denied)?;
        if !matched || old.proof != proof || now >= old.expires {
            return Err(denied());
        }
        Ok(old.expires)
    }

    fn display(&self, proof: String, deadline: i64, now: i64) -> Result<Value> {
        let mut slot = self.0.lock().map_err(|_| denied())?;
        if slot.is_some() {
            return Err(denied());
        }
        let next = Permit::issue(proof, deadline, now, true)?;
        let value = next.response("visible");
        *slot = Some(next);
        Ok(value)
    }

    #[cfg(test)]
    fn show(
        &self,
        ticket: &str,
        proof: &str,
        matched: bool,
        deadline: i64,
        now: i64,
    ) -> Result<Value> {
        self.take(ticket, proof, matched, now)?;
        self.display(proof.to_owned(), deadline, now)
    }

    fn check(&self, ticket: &str, proof: &str, now: i64, dismiss: bool) -> Result<Value> {
        let mut slot = self.0.lock().map_err(|_| denied())?;
        let permit = slot
            .as_ref()
            .filter(|p| p.ticket == ticket && p.proof == proof && now < p.expires)
            .ok_or_else(denied)?;
        if dismiss {
            let value = permit.response("dismissed");
            slot.take();
            Ok(value)
        } else if permit.visible {
            Ok(permit.response("current"))
        } else {
            Err(denied())
        }
    }
}

struct Prepared {
    target: Value,
    text: Zeroizing<String>,
    proof: String,
}

impl Request {
    fn ready<T>(
        &self,
        owner: &OrchestrationService,
        store: &OrchestrationStore,
        op: &Operation,
        inspect: impl FnOnce(Value) -> Result<T>,
    ) -> Result<T> {
        let approval = &op.approval;
        approval.verify(owner, store)?;
        let input = approval.input().map_err(|_| denied())?;
        input.navigation_owner(&self.subscription_id, &op.id, op.expires)?;
        let held = op.data.lock().map_err(|_| denied())?;
        let value = held.as_ref().ok_or_else(denied)?;
        if !matches!(value, Projection::Language(_))
            || op.stop.is_cancelled()
            || op.expires <= now_ms()
        {
            return Err(denied());
        }
        // Pair verification also checks the policy, grant, task, epoch and
        // original start. Navigation additionally requires the ready state.
        let ready:bool=store.conn.query_row(
            "SELECT COUNT(*)=1 FROM worker_session_receipts r JOIN workspace_jobs j USING(operation_id)
             WHERE r.operation_id=?1 AND r.state='ready' AND j.exit_code=0 AND r.expires_at=?2",
            rusqlite::params![op.id,op.expires], |r| r.get(0),
        ).map_err(|_|denied())?;
        if !ready {
            return Err(denied());
        }
        let report = approval.resource.response(&op.id, value)?;
        owner.with_owner_subscription(&self.subscription_id, || {
            if op.stop.is_cancelled() || op.expires <= now_ms() {
                return Err(denied());
            }
            inspect(report)
        })
    }

    fn prepare(
        &self,
        owner: &OrchestrationService,
        op: &Operation,
        choice: &Selection,
    ) -> Result<Prepared> {
        {
            let store = owner.store_guard()?;
            self.ready(owner, &store, op, |report| choice.validate(&report))?;
        }
        // File reads take place outside the SQLite writer. The original
        // operation gate is held until the second identity and receipt check.
        let approval = &op.approval;
        let input = approval.input().map_err(|_| denied())?;
        let (name, bytes) = input.navigation_member(choice.ordinal, &choice.sha256)?;
        if !public_label(&name, choice.ordinal == 0) {
            return Err(denied());
        }
        let text = choice.line(&bytes)?;
        let target = json!({"selection":choice,"fileName":name,"agentId":approval.access.agent,
            "runId":approval.access.run,"manifestDigest":input.header_digest().ok_or_else(denied)?,
            "lineSha256":hex::encode(Sha256::digest(text.as_bytes()))});
        let proof = hex::encode(Sha256::digest(
            json!([
                "taomni.language.line.v1",
                approval.access.generation,
                approval.access.task,
                approval.access.dispatch,
                approval.access.epoch,
                approval.access.vault,
                self.subscription_id,
                op.id,
                op.expires,
                approval.resource.digest(),
                target
            ])
            .to_string(),
        ));
        Ok(Prepared {
            target,
            text,
            proof,
        })
    }

    fn audit(
        &self,
        owner: &OrchestrationService,
        op: &Operation,
        selection: &Selection,
        until: i64,
    ) -> Result<()> {
        owner.commit_admitted(workspace::COMMAND,op.approval.access.vault,|store|{
            self.ready(owner, store, op, |report| {
                selection.validate(&report)?;
                let now = now_ms();
                if now >= until {
                    return Err(denied());
                }
                // Record approval only. This id cannot serve as either
                // a display permit or a Worker claim.
                let id = format!("{}.line.{}", op.id, Uuid::new_v4().simple());
                let count = store.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,'desktop:main','worker.language.owner-line.v1','confirmed','prepared',?2)",
                    rusqlite::params![id,now],
                ).map_err(|_|denied())?;
                if count != 1 {return Err(denied());}
                Ok(())
            })
        })
    }

    pub(super) fn apply(self, owner: &OrchestrationService, access: Access) -> Result<Value> {
        let sub = &self.subscription_id;
        if owner.is_read_only()
            || sub.is_empty()
            || sub.len() > 128
            || !matches!(access.scope, Scope::Definition | Scope::References)
        {
            return Err(denied());
        }
        let vault = access.vault;
        let op = owner
            .worker_sessions
            .find(&access.dispatch)?
            .ok_or_else(denied)?;
        if op.id != self.operation_id || op.approval.resource.header_view().is_none() {
            return Err(denied());
        }
        owner.with_owner_subscription(sub, || Ok(()))?;
        op.approval.access.verify_current(access)?;
        let input = op.approval.input().map_err(|_| denied())?;
        input.navigation_owner(sub, &op.id, op.expires)?;
        op.approval.while_current(|| {
            let mut result = match &self.command {
                Command::Review { selection } => {
                    let prepared = self.prepare(owner, &op, selection)?;
                    let store = owner.store_guard()?;
                    self.ready(owner, &store, &op, |report| {
                        selection.validate(&report)?;
                        let mut view =
                            op.navigation.review(prepared.proof, op.expires, now_ms())?;
                        view["target"] = prepared.target;
                        Ok(view)
                    })?
                }
                Command::Show {
                    selection,
                    ticket,
                    proof,
                    public_line,
                    owner_only,
                } => {
                    let until =
                        op.navigation
                            .take(ticket, proof, *public_line && *owner_only, now_ms())?;
                    let prepared = self.prepare(owner, &op, selection)?;
                    if *proof != prepared.proof {
                        return Err(denied());
                    }
                    self.audit(owner, &op, selection, until)?;
                    let mut view = op
                        .navigation
                        .display(prepared.proof, op.expires, now_ms())?;
                    view["text"] = json!(prepared.text.as_str());
                    view
                }
                Command::Current { ticket, proof } | Command::Dismiss { ticket, proof } => {
                    let store = owner.store_guard()?;
                    self.ready(owner, &store, &op, |_| {
                        op.navigation.check(
                            ticket,
                            proof,
                            now_ms(),
                            matches!(&self.command, Command::Dismiss { .. }),
                        )
                    })?
                }
            };
            input.check()?;
            let _guard = owner.authority_guard(workspace::COMMAND, vault)?;
            owner.with_owner_subscription(sub, || {
                if op.stop.is_cancelled()
                    || result["expiresAtMs"].as_i64().is_none_or(|v| v <= now_ms())
                {
                    return Err(denied());
                }
                result["operationId"] = json!(op.id);
                result["subscriptionId"] = json!(sub);
                Ok(result)
            })
        })
    }
}
