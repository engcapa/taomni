//! Only an acknowledged, idle ACP turn may show its output to the
//! reviewing owner. An API success is not a task outcome. Nothing here
//! persists the answer or sends it through a provider transcript.
use super::{
    Access, Arc, Bound, COMMAND, Challenge, Deserialize, OrchestrationService, Result, Value,
    Zeroizing, denied, digest, json, now_ms, store_msg_err,
};
use crate::orchestration::{
    contract::{WorkerDoneParams, WorkerOutcome},
    store::OrchestrationStore,
};
use rusqlite::params;
use std::time::Duration;

const RESULT_MS: i64 = 300_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Report {
    operation_id: String,
    review: String,
    task_id: String,
    revision: String,
    accepted: bool,
    confirmed: bool,
    #[serde(default, deserialize_with = "super::dialog::present")]
    next: Option<super::dialog::Next>,
}

pub(super) struct Reply {
    state: Arc<Bound>,
    access: Access,
    choice: Option<String>,
    operation: String,
    request: String,
    review: String,
    text: Zeroizing<String>,
    expires: i64,
}

impl Reply {
    fn check(&self, s: &OrchestrationStore, epoch: u64) -> Result<bool> {
        let b = &self.state;
        if epoch != b.epoch || self.expires <= now_ms() || b.access(s)? != self.access {
            return Err(denied());
        }
        let input = self.access.gemini_input.as_ref().ok_or_else(denied)?;
        let (idle,running):(bool,bool)=s.conn.query_row(
            "SELECT d.slot_held=0 AND ss.foreground_state='idle'
                   AND EXISTS(SELECT 1 FROM reservation_turn_links link WHERE link.dispatch_id=d.id
                       AND link.reservation_turn_id='turn-1' AND link.native_turn_id='acp-3'),
                    d.slot_held=1 AND ss.foreground_state='running'
             FROM effects e JOIN (
               SELECT operation_id,dispatch_id,epoch,profile_generation,provider FROM gemini_response_usage
               UNION ALL
               SELECT operation_id,dispatch_id,epoch,profile_generation,provider FROM deepseek_response_usage
             ) m ON m.operation_id=e.operation_id
             JOIN dispatches d ON d.id=m.dispatch_id AND d.epoch=m.epoch
             JOIN sessions ss ON ss.id='sess-'||d.id AND ss.dispatch_id=d.id AND ss.context_generation=d.epoch
             WHERE d.id=?1 AND e.dispatch_id=d.id AND e.task_id=?2 AND e.run_id=?3
               AND e.operation_id=?4 AND e.request_id=?5 AND e.target_ref=?6
               AND e.state='confirmed' AND e.kind='model.request'
               AND m.provider=?9 AND ss.provider=?9 AND d.agent_id=?10 AND m.profile_generation=?7 AND ss.native_session_ref=?8
               AND NOT EXISTS(SELECT 1 FROM effects x WHERE x.task_id=e.task_id
                   AND x.kind='model.request' AND x.operation_id!=e.operation_id)",
            params![b.dispatch,b.task,b.run,self.operation,self.request,b.manifest.model,s.generation(),input.session,b.manifest.provider(),b.manifest.agent()],
            |r|Ok((r.get(0)?,r.get(1)?))
        ).map_err(|_|denied())?;
        if !idle && !running {
            return Err(denied());
        }
        Ok(idle)
    }

    fn origin(&self) -> super::dialog::Origin<'_> {
        super::dialog::Origin {
            bound: &self.state,
            access: &self.access,
            review: &self.review,
            answer: &self.text,
            operation: &self.operation,
            request: &self.request,
            choice: self.choice.as_deref(),
            expires: self.expires,
        }
    }

    fn revision(&self) -> Result<String> {
        Ok(self
            .access
            .gemini_input
            .as_ref()
            .ok_or_else(denied)?
            .revision
            .to_string())
    }
}

fn remove(owner: &OrchestrationService, dispatch: &str, ticket: &str) {
    if let Ok(mut pending) = owner.model_reviews.0.lock()
        && pending
            .replies
            .get(dispatch)
            .is_some_and(|r| r.review == ticket)
    {
        pending.replies.remove(dispatch);
    }
}

pub(in crate::orchestration::model_gateway) fn save_gemini(
    challenge: &Arc<Challenge>,
    text: Zeroizing<String>,
) -> Result<()> {
    let state = &challenge.state;
    let owner = state.owner()?;
    let input = challenge.access.gemini_input.as_ref().ok_or_else(denied)?;
    if !state.manifest.owner_turn()
        || challenge.request.local_session.as_ref() != Some(&input.session)
        || challenge.abort.is_cancelled()
        || text.is_empty()
    {
        return Err(denied());
    }
    let expires = now_ms().checked_add(RESULT_MS).ok_or_else(denied)?;
    let expires = input
        .context
        .as_ref()
        .map_or(expires, |pair| pair.expires.min(expires));
    let review = digest(
        json!([
            if state.manifest.deepseek() {
                "taomni.deepseek.owner.v1"
            } else {
                "taomni.gemini.owner.v1"
            },
            owner.instance_id(),
            state.epoch,
            challenge.review,
            input.revision,
            input.session,
            expires,
            uuid::Uuid::new_v4().to_string()
        ])
        .to_string()
        .as_bytes(),
    );
    let reply = Arc::new(Reply {
        state: state.clone(),
        access: challenge.access.clone(),
        choice: challenge.dialog_choice.clone(),
        operation: challenge.operation.clone(),
        request: challenge.review.clone(),
        review: review.clone(),
        text,
        expires,
    });
    let runtime = tokio::runtime::Handle::try_current().map_err(|_| denied())?;
    {
        let store = owner.store_guard()?;
        // A returned acknowledgement must still precede end_turn.
        if reply.check(&store, state.epoch)? {
            return Err(denied());
        }
        let _auth = owner.authority_guard(COMMAND, state.epoch)?;
        let mut pending = owner.model_reviews.0.lock().map_err(|_| denied())?;
        if !pending
            .by_dispatch
            .get(&state.dispatch)
            .is_some_and(|entry| Arc::ptr_eq(&entry.challenge, challenge) && entry.send.is_none())
            || pending.replies.contains_key(&state.dispatch)
            || pending.replies.len() >= 16
            || challenge.abort.is_cancelled()
            || state.stop.is_cancelled()
        {
            return Err(denied());
        }
        pending.replies.insert(state.dispatch.clone(), reply);
    }
    // Never keep the answer, the owner or API key alive in the sleeper.
    let weak = Arc::downgrade(&owner);
    let dispatch = state.dispatch.clone();
    let stop = state.stop.clone();
    runtime.spawn(async move {
        tokio::select! {
            _=stop.cancelled()=>{},
            _=tokio::time::sleep(Duration::from_millis(RESULT_MS as u64))=>{},
        }
        if let Some(owner) = weak.upgrade() {
            remove(&owner, &dispatch, &review);
        }
    });
    Ok(())
}

fn find(owner: &OrchestrationService, dispatch: &str) -> Result<Option<Arc<Reply>>> {
    let state = owner.model_reviews.0.lock().map_err(|_| denied())?;
    Ok(state.replies.get(dispatch).cloned())
}

pub(super) fn read(
    owner: &OrchestrationService,
    dispatch: &str,
    epoch: u64,
) -> Result<Option<Value>> {
    let Some(reply) = find(owner, dispatch)? else {
        return Ok(None);
    };
    let store = owner.store_guard()?;
    let idle = reply.check(&store, epoch)?;
    let _auth = owner.authority_guard(COMMAND, epoch)?;
    if !find(owner, dispatch)?
        .as_ref()
        .is_some_and(|r| Arc::ptr_eq(r, &reply))
        || reply.expires <= now_ms()
        || reply.state.stop.is_cancelled()
    {
        return Err(denied());
    }
    let manifest = &reply.state.manifest;
    if !idle {
        return Ok(Some(
            json!({"status": if manifest.deepseek() {"awaitingDeepSeekIdle"} else {"awaitingGeminiIdle"},"operationId":reply.operation}),
        ));
    }
    let mut result = json!({
        "status": if manifest.deepseek() {"deepSeekResult"} else {"geminiResult"},"operationId":reply.operation,"review":reply.review,
        "taskId":reply.state.task,"revision":reply.revision()?,
        "provider":manifest.provider(),"model":manifest.model,
        "accountAlias":reply.access.account,"text":reply.text.as_str(),"expiresAtMs":reply.expires
    });
    if manifest.gemini()
        && let Some(offer) = super::dialog::offer(&store, &reply.origin())?
    {
        result["dialog"] = offer;
    }
    Ok(Some(result))
}

pub(super) fn finish(
    owner: &OrchestrationService,
    dispatch: &str,
    epoch: u64,
    report: Report,
) -> Result<Value> {
    let reply = find(owner, dispatch)?.ok_or_else(denied)?;
    if !report.confirmed
        || (report.next.is_some() && !report.accepted)
        || report.operation_id != reply.operation
        || report.review != reply.review
        || report.task_id != reply.state.task
        || report.revision != reply.revision()?
    {
        return Err(denied());
    }
    let mut retained = None;
    let result = owner.commit_admitted(COMMAND, epoch, |s| {
        if !reply.check(s, epoch)?
            || !find(owner, dispatch)?.is_some_and(|r| Arc::ptr_eq(&r, &reply))
            || reply.state.stop.is_cancelled()
            || reply.expires <= now_ms()
        {
            return Err(denied());
        }
        let now = now_ms();
        let deepseek = reply.state.manifest.deepseek();
        let draft = if let Some(next) = &report.next {
            if deepseek {
                return Err(denied());
            }
            let (context, draft) = super::dialog::prepare(s, &reply.origin(), next)?;
            retained = Some(context);
            Some(draft)
        } else {
            None
        };
        let (mut receipt, _) = s.worker_done(
            &WorkerDoneParams {
                task_id: reply.state.task.clone(),
                dispatch_id: dispatch.to_owned(),
                revision: report.revision,
                outcome: if report.accepted {
                    WorkerOutcome::Succeeded
                } else {
                    WorkerOutcome::Failed
                },
                evidence_refs: vec![format!(
                    "{}:{}",
                    if deepseek {
                        "deepseek-review"
                    } else {
                        "gemini-review"
                    },
                    reply.operation
                )],
            },
            now,
        )?;
        s.append_event(
            Some(&reply.state.run),
            dispatch,
            reply.access.epoch,
            if deepseek {
                "model.deepseek_reviewed"
            } else {
                "model.gemini_reviewed"
            },
            &json!({"operationId":reply.operation,"accepted":report.accepted}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        if let Some(plan) = draft {
            retained.as_ref().ok_or_else(denied)?.valid(s, now_ms())?;
            if reply.state.stop.is_cancelled() {
                return Err(denied());
            }
            receipt["next"] = plan;
        }
        receipt["operationId"] = json!(reply.operation);
        receipt["generation"] = json!(owner.generation());
        receipt["review"] = json!(reply.review);
        Ok(receipt)
    })?;
    if let Some(context) = retained {
        context.keep_until_expiry();
    }
    remove(owner, dispatch, &reply.review);
    let _auth = owner.authority_guard(COMMAND, epoch)?;
    Ok(result)
}
