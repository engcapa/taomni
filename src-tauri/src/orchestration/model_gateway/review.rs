//! Personal, per-body consent. Previews and one-shot credentials are held
//! in memory only. The durable ledger contains the request digest and status.
use super::{
    Bound, COMMAND, OrchestrationService, Result,
    access::{Access, check_count},
    contract::{Projection, digest},
    denied, now_ms,
    route::{Choice, Route},
};
use crate::orchestration::scheduler::store_msg_err;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

#[path = "gemini/dialog.rs"]
pub(super) mod dialog;
#[path = "gemini/owner.rs"]
mod owner;
pub(super) use owner::save_gemini;

pub(super) const TTL_MS: i64 = 120_000;

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Decision {
    Dispatch(DispatchDecision),
    Plan(dialog::question::Decision),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DispatchDecision {
    generation: String,
    dispatch_id: String,
    answer: Option<Answer>,
    report: Option<owner::Report>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Answer {
    operation_id: String,
    review: String,
    allow: bool,
    #[serde(default, deserialize_with = "accept_json")]
    approve_buffered_response: Option<bool>,
    route: Option<Choice>,
    #[serde(default, deserialize_with = "secret")]
    key: Option<Zeroizing<String>>,
}

fn accept_json<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<bool>, D::Error> {
    if !bool::deserialize(d)? {
        return Err(serde::de::Error::custom("explicit approval required"));
    }
    Ok(Some(true))
}

fn secret<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Zeroizing<String>>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.map(Zeroizing::new))
}

pub(super) struct Permit {
    pub route: Route,
    pub key: Zeroizing<String>,
}

pub(super) struct Challenge {
    pub state: Arc<Bound>,
    pub access: Access,
    pub stamp: super::limits::Stamp,
    // This pin only gates an additional plan. A new account choice must
    // not take ownership of, or prevent settlement of, a dispatched turn.
    dialog_choice: Option<String>,
    pub stream_bytes: std::sync::atomic::AtomicU64,
    pub operation: String,
    pub review: String,
    pub request: Projection,
    pub expires: i64,
    pub default_route: Choice,
    pub abort: CancellationToken,
}

impl Drop for Challenge {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.request.body.zeroize();
    }
}

struct Entry {
    challenge: Arc<Challenge>,
    send: Option<oneshot::Sender<Permit>>,
}

#[derive(Default)]
struct Pending {
    by_dispatch: HashMap<String, Entry>,
    replies: HashMap<String, Arc<owner::Reply>>,
    parent: CancellationToken,
}
#[derive(Default)]
pub(crate) struct Reviews(Mutex<Pending>);

impl Reviews {
    pub(super) fn child(&self) -> Result<CancellationToken> {
        Ok(self.0.lock().map_err(|_| denied())?.parent.child_token())
    }

    pub(in crate::orchestration) fn revoke(&self) {
        let mut state = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        state.parent.cancel();
        *state = Pending::default();
    }
}

pub(super) struct Registration {
    owner: Weak<OrchestrationService>,
    pub challenge: Arc<Challenge>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.challenge.abort.cancel();
        if let Some(owner) = self.owner.upgrade()
            && let Ok(mut pending) = owner.model_reviews.0.lock()
        {
            let key = &self.challenge.state.dispatch;
            if pending
                .by_dispatch
                .get(key)
                .is_some_and(|e| Arc::ptr_eq(&self.challenge, &e.challenge))
            {
                pending.by_dispatch.remove(key);
            }
        }
    }
}

pub(super) fn request(
    state: Arc<Bound>,
    mut request: Projection,
) -> Result<(Registration, oneshot::Receiver<Permit>)> {
    if state.manifest.responses() {
        super::responses::buffered::request_limit(&state.manifest, &request)?;
    }
    let owner = state.owner()?;
    let operation = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    let expires = now.checked_add(TTL_MS).ok_or_else(denied)?;
    let (access, default_route, stamp, dialog_choice) = {
        let store = owner.store_guard()?;
        check_count(&store, &state)?;
        let access = state.access(&store)?;
        let stamp = access.limits.review(&store, &owner, now)?;
        let choice = dialog::initial_choice(&store, &state, &access);
        (access, Choice::saved(&store)?, stamp, choice)
    };
    if !super::gemini::matches_request(&state.manifest, &request, access.gemini_input.as_ref()) {
        return Err(denied());
    }
    dialog::attach(&state, &access, &mut request)?;
    let expires = access
        .gemini_input
        .as_ref()
        .and_then(|input| input.context.as_ref())
        .map_or(expires, |pair| pair.expires.min(expires));
    let review = digest(
        json!([
            "taomni.model.onetime.v1",
            owner.generation(),
            owner.instance_id(),
            state.epoch,
            operation,
            state.run,
            state.task,
            state.dispatch,
            access.epoch,
            access.account,
            access.ceiling,
            stamp,
            state.manifest.provider(),
            state.manifest.endpoint(),
            request.local_session,
            request.beta,
            request.body,
            default_route,
            expires
        ])
        .to_string()
        .as_bytes(),
    );
    let cancel = state.stop.child_token();
    let challenge = Arc::new(Challenge {
        state,
        access,
        stamp,
        dialog_choice,
        stream_bytes: std::sync::atomic::AtomicU64::new(0),
        operation,
        review,
        expires,
        default_route,
        request,
        abort: cancel,
    });
    let binding = &challenge.state;
    let (send, recv) = oneshot::channel();
    {
        let _authority = owner.authority_guard(COMMAND, binding.epoch)?;
        let mut p = owner.model_reviews.0.lock().map_err(|_| denied())?;
        if p.by_dispatch.contains_key(&binding.dispatch)
            || p.replies.contains_key(&binding.dispatch)
            || p.by_dispatch.len() >= 16
            || challenge.abort.is_cancelled()
        {
            return Err(denied());
        }
        p.by_dispatch.insert(
            binding.dispatch.clone(),
            Entry {
                challenge: challenge.clone(),
                send: Some(send),
            },
        );
    }
    let registration = Registration {
        owner: Arc::downgrade(&owner),
        challenge: challenge.clone(),
    };
    owner.commit_admitted(COMMAND,binding.epoch,|store|{
        if binding.access(store)?!=challenge.access || challenge.access.limits.review(store,&owner,now_ms())?!=challenge.stamp{return Err(denied());}
        store.append_event(Some(&binding.run),&binding.dispatch,challenge.access.epoch,"model.requested",
            &json!({"taskId":binding.task,"operationId":challenge.operation,"expiresAtMs":expires}),now)
            .map_err(|e|store_msg_err(&e))?;
        Ok(())
    })?;
    Ok((registration, recv))
}

fn status(owner: &OrchestrationService, dispatch: &str) -> Result<Value> {
    let store = owner.store_guard()?;
    let result = store
        .conn
        .query_row(
            "SELECT operation_id,state FROM effects WHERE dispatch_id=?1 AND kind='model.request'
         ORDER BY created_at DESC,rowid DESC LIMIT 1",
            [dispatch],
            |r| Ok(json!({"operationId":r.get::<_,String>(0)?,"status":r.get::<_,String>(1)?})),
        )
        .optional()
        .map_err(|_| denied())?;
    Ok(result.unwrap_or_else(|| json!({"status":"idle"})))
}

fn checked(challenge: &Challenge, epoch: u64) -> Result<()> {
    if challenge.state.epoch != epoch
        || challenge.abort.is_cancelled()
        || challenge.state.current()? != challenge.access
    {
        return Err(denied());
    }
    Ok(())
}

pub(crate) fn execute(
    owner: &OrchestrationService,
    window: &str,
    epoch: u64,
    decision: Decision,
) -> Result<Value> {
    let decision = match decision {
        Decision::Dispatch(d) => d,
        Decision::Plan(d) => return d.execute(owner, window, epoch),
    };
    let dispatch = decision.dispatch_id;
    if window != "main"
        || !owner.is_primary_writer()
        || owner.generation() != decision.generation
        || !super::super::provider_private::valid_dispatch_id(&dispatch)
    {
        return Err(denied());
    }
    let live = {
        let _auth = owner.authority_guard(COMMAND, epoch)?;
        let pending = owner.model_reviews.0.lock().map_err(|_| denied())?;
        pending
            .by_dispatch
            .get(&dispatch)
            .map(|e| (e.challenge.clone(), e.send.is_some()))
    };
    if let Some(report) = decision.report {
        if decision.answer.is_some() || live.is_some() {
            return Err(denied());
        }
        return owner::finish(owner, &dispatch, epoch, report);
    }
    let mut result = if let Some(answer) = decision.answer {
        let (challenge, waiting) = live.ok_or_else(denied)?;
        if answer.operation_id != challenge.operation || answer.review != challenge.review {
            return Err(denied());
        }
        checked(&challenge, epoch)?;
        if answer.approve_buffered_response
            != (answer.allow && challenge.state.manifest.buffered()).then_some(true)
        {
            return Err(denied());
        }
        if !answer.allow {
            if answer.key.is_some() || answer.route.is_some() {
                return Err(denied());
            }
            if challenge.state.manifest.owner_turn() {
                let p = owner.model_reviews.0.lock().map_err(|_| denied())?;
                if p.replies.contains_key(&dispatch) {
                    return Err(denied());
                }
                if !p
                    .by_dispatch
                    .get(&dispatch)
                    .is_some_and(|e| Arc::ptr_eq(&e.challenge, &challenge))
                {
                    return Err(denied());
                }
                challenge.abort.cancel();
            }
            challenge.abort.cancel();
            json!({"operationId":challenge.operation,"status":"cancelRequested"})
        } else {
            if !waiting || now_ms() >= challenge.expires {
                return Err(denied());
            }
            let key = answer
                .key
                .filter(|k| challenge.state.manifest.accepts_key(k))
                .ok_or_else(denied)?;
            if challenge.request.body.contains(key.as_str())
                || challenge
                    .request
                    .beta
                    .as_ref()
                    .is_some_and(|b| b.contains(key.as_str()))
            {
                return Err(denied());
            }
            let route = answer.route.ok_or_else(denied)?.resolve(owner)?;
            route.check()?;
            // Do not change the saved route while a competing decision or a
            // disconnected listener can still win. Only a committed send owns it.
            {
                let store = owner.store_guard()?;
                if challenge.state.access(&store)? != challenge.access
                    || challenge.access.limits.review(&store, owner, now_ms())? != challenge.stamp
                    || Choice::saved(&store)? != challenge.default_route
                {
                    return Err(denied());
                }
                check_count(&store, &challenge.state)?;
            }
            let _auth = owner.authority_guard(COMMAND, epoch)?;
            let mut pending = owner.model_reviews.0.lock().map_err(|_| denied())?;
            let entry = pending
                .by_dispatch
                .get_mut(&dispatch)
                .filter(|e| {
                    Arc::ptr_eq(&e.challenge, &challenge)
                        && !challenge.abort.is_cancelled()
                        && now_ms() < challenge.expires
                })
                .ok_or_else(denied)?;
            entry
                .send
                .take()
                .ok_or_else(denied)?
                .send(Permit { route, key })
                .map_err(|_| denied())?;
            json!({"operationId":challenge.operation,"status":"accepted"})
        }
    } else if let Some((challenge, waiting)) = live {
        checked(&challenge, epoch)?;
        if waiting && now_ms() >= challenge.expires {
            return Err(denied());
        }
        let mut view = json!({
            "status":if waiting{"pending"}else{"sending"},"operationId":challenge.operation,
            "taskId":challenge.state.task,"review":challenge.review,"model":challenge.state.manifest.model,
            "ceiling":challenge.access.ceiling,"accountAlias":challenge.access.account,"expiresAtMs":challenge.expires,"endpoint":challenge.state.manifest.endpoint(),
            "provider":challenge.state.manifest.provider(), "availabilityCheck":challenge.stamp.trial,
            "responseStream":challenge.request.stream,
            "verifiedBytes":challenge.stream_bytes.load(std::sync::atomic::Ordering::Acquire)
        });
        if challenge.state.manifest.buffered() {
            view["codexTransport"] = json!("bufferedJson");
        }
        if let Some(binding) = challenge
            .access
            .gemini_input
            .as_ref()
            .and_then(|input| input.context.as_ref())
            .filter(|binding| binding.paired)
        {
            view["contextReview"] = json!(binding.review);
        }
        if waiting {
            view["body"] = json!(challenge.request.body);
            view["beta"] = json!(challenge.request.beta);
            view["route"] = json!(challenge.default_route);
        }
        view
    } else if let Some(reply) = owner::read(owner, &dispatch, epoch)? {
        reply
    } else {
        status(owner, &dispatch)?
    };
    let _auth = owner.authority_guard(COMMAND, epoch)?;
    result["dispatchId"] = json!(dispatch);
    result["generation"] = json!(decision.generation);
    Ok(result)
}
