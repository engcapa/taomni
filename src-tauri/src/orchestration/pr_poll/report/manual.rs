//! One owner-approved GitHub read. The automatic wake reducer never
//! consumes the data or comment cursor obtained by this entry point.
use super::*;
use crate::orchestration::{
    contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse},
    https_route::{Choice, Route},
};
use serde::Serialize;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

mod details;
pub(super) mod job_tail;
mod policy;
mod transport;
use policy::Credential;
pub(in crate::orchestration::pr_poll) use policy::{blocked, record_backoff};
#[cfg(test)]
mod tests;

const REVIEW_MS: i64 = 60_000;

fn limited() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::RunBusy, true, "orch.error.prRateLimited")
}
fn busy() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::RunBusy, true, "orch.error.prReadBusy")
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Target {
    generation: String,
    run_id: String,
    task_id: String,
    repo_id: String,
    pr_number: i64,
}

impl Target {
    fn query(&self, cursor: Option<Cursor>) -> Query {
        Query {
            mode: "checks".into(),
            generation: self.generation.clone(),
            run_id: self.run_id.clone(),
            task_id: self.task_id.clone(),
            repo_id: self.repo_id.clone(),
            pr_number: self.pr_number,
            cursor,
        }
    }
    fn active(&self, store: &OrchestrationStore) -> Result<Link> {
        let link = self.query(None).link(store, "desktop-human")?;
        if link.paused || link.terminated {
            return Err(stale());
        }
        Ok(link)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    mode: String,
    target: Target,
    operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Operation {
    Log {
        ticket: String,
        command: job_tail::Command,
    },
    Review {},
    ReviewFeedback {},
    Feedback {
        ticket: String,
        category: feedback::Kind,
        offset: usize,
    },
    Fetch {
        ticket: String,
        head: String,
        confirmed: bool,
        #[serde(default)]
        feedback: bool,
        #[serde(deserialize_with = "exact_route")]
        route: Choice,
    },
    Next {
        ticket: String,
        offset: usize,
    },
    Stop {
        ticket: String,
    },
}

fn exact_route<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Choice, D::Error> {
    use serde::de::Error;
    let value = Value::deserialize(deserializer)?;
    let choice: Choice = serde_json::from_value(value.clone()).map_err(D::Error::custom)?;
    if serde_json::to_value(&choice).map_err(D::Error::custom)? != value {
        return Err(D::Error::custom("unexpected PR proxy fields"));
    }
    Ok(choice)
}

#[derive(Clone)]
struct Binding {
    feedback: bool,
    target: Target,
    epoch: u64,
    link: Link,
    ticket: String,
    at: i64,
    until: Instant,
    saved: Choice,
    auth: Option<[u8; 32]>,
}

impl Binding {
    fn matches(&self, target: &Target, epoch: u64, ticket: &str) -> bool {
        self.epoch == epoch && self.ticket == ticket && &self.target == target
    }

    fn current(&self, store: &OrchestrationStore, choice: &Choice, now: i64) -> Result<()> {
        if now < self.at
            || self.target.active(store)? != self.link
            || policy::route(store)? != *choice
        {
            return Err(stale());
        }
        if blocked(store, now)? {
            return Err(limited());
        }
        Ok(())
    }
}

struct Outcome {
    log: Option<job_tail::Approval>,
    item: Item,
    route: Arc<Route>,
    expires: i64,
}

enum Stage {
    Review,
    Running {
        _stop: oneshot::Sender<()>,
        log: Option<Arc<job_tail::Progress>>,
    },
    Available(Outcome),
}

struct Session {
    binding: Binding,
    stage: Stage,
}

#[derive(Default)]
pub(in crate::orchestration::pr_poll) struct Engine {
    pub(in crate::orchestration::pr_poll) network: tokio::sync::Mutex<()>,
    session: Mutex<Option<Session>>,
}

struct Active<'a> {
    engine: &'a Engine,
    binding: Binding,
    stop: oneshot::Receiver<()>,
}

impl Drop for Active<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.engine.session.lock()
            && slot.as_ref().is_some_and(|s| {
                s.binding.ticket == self.binding.ticket && matches!(s.stage, Stage::Running { .. })
            })
        {
            *slot = None;
        }
    }
}

impl Engine {
    pub(super) fn revoke(&self) {
        if let Ok(mut session) = self.session.lock() {
            *session = None;
        }
    }

    fn review(
        &self,
        feedback: bool,
        owner: &OrchestrationService,
        target: Target,
        epoch: u64,
        credential: &Credential,
    ) -> Result<Value> {
        let store = owner.store_guard()?;
        let link = target.active(&store)?;
        let saved = policy::route(&store)?;
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut state = self.session.lock().map_err(|_| stale())?;
        let now = now_ms();
        if blocked(&store, now)? {
            return Err(limited());
        }
        if matches!(
            state.as_ref().map(|s| &s.stage),
            Some(Stage::Running { .. })
        ) {
            return Err(busy());
        }
        let ticket = uuid::Uuid::new_v4().to_string();
        let status = if feedback { "reviewFeedback" } else { "review" };
        let result = json!({"status":status,"ticket":ticket,"target":target,"head":link.head,"route":saved,
            "authenticated":credential.proof.is_some(),"expiresAtMs":now+REVIEW_MS});
        *state = Some(Session {
            binding: Binding {
                feedback,
                target,
                epoch,
                link,
                ticket,
                at: now,
                until: Instant::now() + Duration::from_millis(REVIEW_MS as u64),
                auth: credential.proof,
                saved,
            },
            stage: Stage::Review,
        });
        Ok(result)
    }

    fn begin(
        &self,
        feedback: bool,
        owner: &OrchestrationService,
        target: &Target,
        epoch: u64,
        ticket: &str,
        head: &str,
        route: &Route,
        credential: &Credential,
    ) -> Result<Active<'_>> {
        let mut store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut state = self.session.lock().map_err(|_| stale())?;
        let session = state.as_mut().ok_or_else(stale)?;
        let proof = &session.binding;
        let now = now_ms();
        if !matches!(session.stage, Stage::Review)
            || feedback != proof.feedback
            || !proof.matches(target, epoch, ticket)
            || proof.link.head != head
            || now >= proof.at + REVIEW_MS
            || Instant::now() >= proof.until
        {
            return Err(stale());
        }
        proof.current(&store, &proof.saved, now)?;
        credential.check(proof)?;
        route.while_current(|| store.atomic(|s| policy::persist(s, &route.choice, now)))??;
        let (cancel, stop) = oneshot::channel();
        session.stage = Stage::Running {
            _stop: cancel,
            log: None,
        };
        Ok(Active {
            engine: self,
            binding: proof.clone(),
            stop,
        })
    }

    fn stop(
        &self,
        owner: &OrchestrationService,
        target: &Target,
        ticket: &str,
        epoch: u64,
    ) -> Result<Value> {
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut slot = self.session.lock().map_err(|_| stale())?;
        if !slot
            .as_ref()
            .is_some_and(|s| s.binding.matches(target, epoch, ticket))
        {
            return Err(stale());
        }
        *slot = None;
        Ok(json!({"status":"stopped","ticket":ticket,"target":target}))
    }

    fn next(
        &self,
        owner: &OrchestrationService,
        target: &Target,
        epoch: u64,
        cursor: Cursor,
        credential: &Credential,
    ) -> Result<Value> {
        let store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut state = self.session.lock().map_err(|_| stale())?;
        let now = now_ms();
        let Some(Session {
            binding,
            stage: Stage::Available(outcome),
        }) = state.as_ref()
        else {
            return Err(stale());
        };
        if !binding.matches(target, epoch, &cursor.ticket) {
            return Err(stale());
        }
        let current = binding
            .current(&store, &outcome.route.choice, now)
            .and_then(|()| credential.check(binding))
            .and_then(|()| {
                outcome
                    .route
                    .while_current(|| outcome.page(binding, Some(cursor), now))?
            });
        if current.is_err() {
            *state = None;
        }
        current
    }
}

impl Outcome {
    fn page(&self, binding: &Binding, cursor: Option<Cursor>, now: i64) -> Result<Value> {
        if now < self.item.at || now >= self.expires {
            return Err(stale());
        }
        // Project only the manual sample. Never replace the watch's durable
        // hash, deadline, failure streak, queue, or comment cursor.
        let mut local = binding.link.clone();
        local.at = self.item.at;
        local.checks = Some(self.item.summary.hash.clone());
        local.due = Some(self.expires);
        local.failures = 0;
        let mut page =
            binding
                .target
                .query(cursor)
                .page(&local, Some(&self.item), binding.epoch, now)?;
        if page["status"] != "observed" {
            return Err(stale());
        }
        page["nextPollAtMs"] = Value::Null;
        Ok(json!({"status":"manual","page":page}))
    }
}

impl OrchestrationService {
    pub(crate) async fn manual_pr_request(
        self: &Arc<Self>,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        epoch: u64,
    ) -> OrchestrationResponse {
        match self.run_manual_pr_request(actor, req, epoch).await {
            Ok((seq, body)) => OrchestrationResponse::success(&req.request_id, seq, body, None),
            Err(error) => OrchestrationResponse::failure(&req.request_id, error, None),
        }
    }

    async fn run_manual_pr_request(
        self: &Arc<Self>,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        epoch: u64,
    ) -> Result<(u64, Value)> {
        require_owner(self, actor, req)?;
        if req.protocol != ORCHESTRATION_PROTOCOL_V1
            || req.request_id.trim().is_empty()
            || req.request_id.len() > 256
        {
            return Err(stale());
        }
        let Request {
            mode,
            target,
            operation,
        } = serde_json::from_value(req.params.clone()).map_err(|_| stale())?;
        if mode != "manual" {
            return Err(stale());
        }
        {
            let store = self.store_guard()?;
            admission::authorize(&store, actor, req)?;
            let _authority = self.authority_guard(COMMAND, epoch)?;
            if !matches!(operation, Operation::Stop { .. }) {
                target.active(&store)?;
            }
        }
        let engine = &self.pr_reports.1;
        let result = match operation {
            Operation::Log { ticket, command } => {
                engine
                    .log_request(self, &target, epoch, ticket, command)
                    .await?
            }
            Operation::Review {} => {
                engine.review(false, self, target, epoch, &Credential::resolve(self)?)?
            }
            Operation::ReviewFeedback {} => {
                engine.review(true, self, target, epoch, &Credential::resolve(self)?)?
            }
            Operation::Feedback {
                ticket,
                category,
                offset,
            } => engine.details(
                self,
                &target,
                epoch,
                &ticket,
                category,
                offset,
                &Credential::resolve(self)?,
            )?,
            Operation::Stop { ticket } => engine.stop(self, &target, &ticket, epoch)?,
            Operation::Next { ticket, offset } => engine.next(
                self,
                &target,
                epoch,
                Cursor { ticket, offset },
                &Credential::resolve(self)?,
            )?,
            Operation::Fetch {
                ticket,
                head,
                confirmed,
                route,
                feedback,
            } => {
                if !confirmed {
                    return Err(stale());
                }
                let _network = engine.network.try_lock().map_err(|_| busy())?;
                let host = Arc::clone(self);
                let access = tokio::task::spawn_blocking(move || route.resolve(&host))
                    .await
                    .map_err(|_| stale())??;
                let credential = Credential::resolve(self)?;
                let mut work = engine.begin(
                    feedback,
                    self,
                    &target,
                    epoch,
                    &ticket,
                    &head,
                    &access,
                    &credential,
                )?;
                let response = work.read(self, Arc::new(access), credential, None).await?;
                engine.expire(Arc::downgrade(self), ticket);
                response
            }
        };
        let store = self.store_guard()?;
        let _authority = self.authority_guard(COMMAND, epoch)?;
        Ok((store.watermark_seq().map_err(|_| stale())?, result))
    }
}
