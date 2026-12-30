//! One independent, explicitly approved C observation inside the
//! workspace sandbox. The debug adapter is owned and stopped by Core.
use super::source::debug::Source;
use crate::orchestration::worker_sessions::{
    Access, Failure, Operation, OrchestrationService, Projection, Resource, Result, Review, Scope,
    denied, now_ms, receipts,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{Arc, OnceLock};
use tokio_util::sync::CancellationToken;

mod program;
mod runner;
mod series;
mod session;
#[cfg(test)]
mod session_tests;
mod transport;
#[cfg(test)]
impl Plan {
    pub(in crate::orchestration::worker_sessions) fn observed(
        &self,
        review: &Review,
        values: (i32, i32),
    ) -> Result<Projection> {
        self.projection(review, vec![values.0, values.1])
    }

    pub(in crate::orchestration::worker_sessions) fn observed_series(
        &self,
        review: &Review,
        values: Vec<i32>,
    ) -> Result<Projection> {
        if !self.is_series() {
            return Err(denied());
        }
        self.projection(review, values)
    }
}

use program::Sample;
pub(in crate::orchestration::worker_sessions) use runner::run;
const LAUNCH: &[u8] = include_bytes!("launch.py");
const OPERATIONS: [&str; 5] = [
    "dap.start",
    "dap.breakpoints",
    "dap.variables",
    "dap.evaluate",
    "dap.step",
];

pub(in crate::orchestration::worker_sessions) struct Plan {
    file: Source,
    sample: Sample,
    following: Vec<Sample>,
    subscriber: String,
    authorized: OnceLock<()>,
    operation: OnceLock<String>,
    digest: String,
}

pub(in crate::orchestration::worker_sessions) struct Observation {
    id: String,
    review: String,
    digest: String,
    values: Vec<i32>,
}

impl Plan {
    pub(in crate::orchestration::worker_sessions) fn available() -> bool {
        Source::available()
    }

    fn new(
        access: &Access,
        subscriber: &str,
        relative: String,
        line: u32,
        variable: String,
    ) -> Result<Self> {
        let file = Source::capture(access, relative)?;
        let sample = Sample::parse(&file.bytes()?, line, &variable)?;
        let digest = hex::encode(Sha256::digest(
            json!([
                "taomni.dap.c-step.v1",
                file.binding(),
                subscriber,
                access.generation,
                access.dispatch,
                access.epoch,
                access.run,
                access.task,
                access.agent,
                line,
                variable,
                OPERATIONS,
                hex::encode(Sha256::digest(LAUNCH))
            ])
            .to_string(),
        ));
        Ok(Self {
            file,
            sample,
            following: Vec::new(),
            subscriber: subscriber.to_owned(),
            authorized: OnceLock::new(),
            operation: OnceLock::new(),
            digest,
        })
    }

    pub(in crate::orchestration::worker_sessions) fn preview(&self) -> Value {
        let mut view = json!({"source":self.file.preview(),"line":self.sample.line,"nextLine":self.sample.next,
            "variable":self.sample.name,"localCount":self.sample.count,"operations":OPERATIONS,
            "debugger":"gdb-15","language":"c17","timeoutMs":super::TIMEOUT_MS,"targetDigest":self.digest});
        self.decorate(&mut view);
        view
    }
    pub(in crate::orchestration::worker_sessions) fn subscriber(&self) -> &str {
        &self.subscriber
    }
    pub(in crate::orchestration::worker_sessions) fn digest(&self) -> String {
        self.digest.clone()
    }
    pub(in crate::orchestration::worker_sessions) fn opened(&self, id: &str) -> Result<()> {
        self.authorized.get().ok_or_else(denied)?;
        self.operation.set(id.to_owned()).map_err(|_| denied())
    }
    pub(in crate::orchestration::worker_sessions) fn belongs(&self, id: &str) -> bool {
        self.operation.get().is_some_and(|op| op == id)
    }
    pub(in crate::orchestration::worker_sessions) fn check(&self) -> Result<()> {
        self.file.check()
    }
    pub(in crate::orchestration::worker_sessions) fn recheck(&self) -> Result<()> {
        let bytes = self.file.bytes()?;
        for step in std::iter::once(&self.sample).chain(&self.following) {
            if Sample::parse(&bytes, step.line, &step.name)? != *step {
                return Err(denied());
            }
        }
        Ok(())
    }
    pub(in crate::orchestration::worker_sessions) fn verify_owner(
        &self,
        owner: &OrchestrationService,
    ) -> Result<()> {
        owner.with_owner_subscription(&self.subscriber, || Ok(()))
    }

    fn projection(&self, review: &Review, observed: Vec<i32>) -> Result<Projection> {
        let id = self.operation.get().ok_or_else(denied)?;
        if !self.matches(&observed)
            || !std::ptr::eq(self, review.debug_sample()?)
            || review.token.is_empty()
        {
            return Err(denied());
        }
        Ok(Projection::Debug(Observation {
            id: id.clone(),
            review: review.token.clone(),
            digest: self.digest(),
            values: observed,
        }))
    }

    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        id: &str,
        answer: &Observation,
    ) -> Result<Value> {
        if !self.belongs(id)
            || answer.id != id
            || answer.digest != self.digest
            || !self.matches(&answer.values)
        {
            return Err(denied());
        }
        if self.is_series() {
            return self.series_response(answer);
        }
        let [before, after] = answer.values.as_slice() else {
            return Err(denied());
        };
        Ok(
            json!({"operationId":id,"action":super::DEBUG,"line":self.sample.line,
            "nextLine":self.sample.next,"variable":self.sample.name,
            "before":before,"after":after}),
        )
    }
}

impl Review {
    pub(in crate::orchestration::worker_sessions) fn debug_sample(&self) -> Result<&Plan> {
        match &self.resource {
            Resource::Debug(plan) if self.access.scope == Scope::Debug => Ok(plan.as_ref()),
            _ => Err(denied()),
        }
    }

    pub(in crate::orchestration::worker_sessions) fn debug_bound(
        &self,
        id: &str,
        answer: &Projection,
    ) -> Result<()> {
        let Projection::Debug(sample) = answer else {
            return Err(denied());
        };
        if sample.review != self.token {
            return Err(denied());
        }
        self.debug_sample()?.response(id, sample)?;
        Ok(())
    }

    fn live_debug(&self, stop: &CancellationToken) -> Result<Arc<Operation>> {
        if stop.is_cancelled() {
            return Err(denied());
        }
        let owner = self.owner.upgrade().ok_or_else(denied)?;
        let op = owner
            .worker_sessions
            .find(&self.access.dispatch)?
            .ok_or_else(denied)?;
        if !std::ptr::eq(self, op.approval.as_ref())
            || op.stop.is_cancelled()
            || op.expires <= now_ms()
        {
            return Err(denied());
        }
        self.check()?;
        let store = owner.store_guard()?;
        op.verify_bound_receipt(&store, false)?;
        Ok(op)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::worker_sessions) struct Request {
    subscription_id: String,
    command: Action,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    Inspect {
        relative_path: String,
        line: u32,
        variable: String,
    },
    InspectSteps {
        relative_path: String,
        line: u32,
        variable: String,
        step_count: u32,
    },
    Start(series::Consent),
    StartSteps {
        approval: series::Consent,
        batch: series::Batch,
    },
    Withdraw {
        review: String,
    },
    Status {},
    Stop {
        operation_id: String,
    },
}

impl Request {
    pub(in crate::orchestration::worker_sessions) fn apply(
        self,
        owner: &Arc<OrchestrationService>,
        access: Access,
        approve: impl FnOnce(Access, Resource) -> Result<Value>,
        spawn: impl FnOnce(Arc<Operation>),
    ) -> Result<Value> {
        let sub = &self.subscription_id;
        if owner.is_read_only() || sub.is_empty() || sub.len() > 128 || access.scope != Scope::Debug
        {
            return Err(denied());
        }
        owner.with_owner_subscription(sub, || Ok(()))?;
        let vault = access.vault;
        let manager = &owner.worker_sessions;
        let take = |token: &str| -> Result<Arc<Review>> {
            let review =
                manager.take_for(&access.dispatch, &access.task, token, vault, super::COMMAND)?;
            review.access.verify_current(access.clone())?;
            if review.debug_sample()?.subscriber != *sub {
                return Err(denied());
            }
            Ok(review)
        };
        let inspect =
            |relative_path: String, line, variable, count: Option<u32>| -> Result<Value> {
                if manager.find(&access.dispatch)?.is_some() {
                    return Err(denied());
                }
                let mut plan = Plan::new(&access, sub, relative_path, line, variable)?;
                if let Some(steps) = count {
                    plan.extend(steps)?;
                }
                let mut view = approve(access.clone(), Resource::Debug(Box::new(plan)))?;
                view["agentId"] = json!(access.agent);
                view["runId"] = json!(access.run);
                if count.is_some() {
                    view["dispatchId"] = json!(access.dispatch);
                }
                Ok(view)
            };
        let mut result = match self.command {
            Action::Inspect {
                relative_path,
                line,
                variable,
            } => inspect(relative_path, line, variable, None)?,
            Action::InspectSteps {
                relative_path,
                line,
                variable,
                step_count,
            } => inspect(relative_path, line, variable, Some(step_count))?,
            Action::Withdraw { review } => {
                drop(take(&review)?);
                json!({"status":"withdrawn","review":review})
            }
            Action::Start(approval) => {
                series::start(take(&approval.review)?, owner, approval, None, spawn)?
            }
            Action::StartSteps { approval, batch } => {
                series::start(take(&approval.review)?, owner, approval, Some(batch), spawn)?
            }
            Action::Status {} => {
                let store = owner.store_guard()?;
                access.verify(owner, &store)?;
                let items = receipts::matching_history(&store, &access.task, [super::DEBUG])?;
                let mut current = Value::Null;
                if let Some(op) = manager.find(&access.dispatch)? {
                    op.approval.access.verify_current(access.clone())?;
                    if op.approval.debug_sample()?.subscriber == *sub
                        && !op.stop.is_cancelled()
                        && op.expires > now_ms()
                    {
                        op.approval.verify(owner, &store)?;
                        op.approval.debug_sample()?.recheck()?;
                        let data = op.data.lock().map_err(|_| denied())?;
                        op.verify_bound_receipt(&store, data.is_some())?;
                        current = json!({"operationId":op.id,"targetDigest":op.approval.resource.digest(),"expiresAtMs":op.expires,"state":if data.is_some(){"ready"}else{"reading"}});
                        op.approval.debug_sample()?.decorate(&mut current);
                        if let Some(projection) = data.as_ref() {
                            op.approval.debug_bound(&op.id, projection)?;
                            current["sample"] =
                                op.approval.resource.response(&op.id, projection)?;
                        }
                    }
                }
                json!({"status":"history","items":items,"current":current})
            }
            Action::Stop { operation_id } => {
                let op = manager.find(&access.dispatch)?.ok_or_else(denied)?;
                if op.id != operation_id || op.approval.debug_sample()?.subscriber != *sub {
                    return Err(denied());
                }
                op.approval.access.verify_current(access)?;
                let state = owner.commit_admitted(super::COMMAND, vault, |store| {
                    op.approval.verify(owner, store)?;
                    let ready = op.data.lock().map_err(|_| denied())?.is_some();
                    op.verify_bound_receipt(store, ready)?;
                    let state = if ready { "revoked" } else { "cancelling" };
                    op.cancel();
                    op.transition(store, state)?;
                    Ok(state)
                })?;
                json!({"status":state,"operationId":operation_id})
            }
        };
        let _guard = owner.authority_guard(super::COMMAND, vault)?;
        owner.with_owner_subscription(sub, || {
            result["subscriptionId"] = json!(sub);
            Ok(result)
        })
    }
}
