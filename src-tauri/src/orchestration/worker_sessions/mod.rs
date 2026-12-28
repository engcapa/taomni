//! Owner-approved independent sessions. One review per current dispatch,
//! one exclusive connection per read, one delivery to the bound worker.
use super::{
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod access;
mod catalog;
mod engine;
mod metadata;
#[cfg(target_os = "linux")]
mod mysql;
mod postgres;
mod receipt_api;
mod receipts;
mod redis;
mod route;
mod worker;

use access::Access;
pub(super) use access::remember;
use catalog::Source;
use engine::{Engine, Scope};
use metadata::{Failure, Projection};
pub(crate) use receipt_api::{Request, execute};
pub(super) use receipts::recover;
use route::Route;
pub(super) use worker::matches_request;

pub(crate) const COMMAND: &str = "orchestration_database_session";
pub(super) const REDIS_KEYS: &str = "redis.list_keys";
pub(super) const REDIS_GET: &str = "redis.get";
pub(super) fn database_action(name: &str) -> bool {
    Scope::from_action(name).is_some()
}
pub(super) const MYSQL: &str = "db.mysql.describe";
pub(super) const ACTION: &str = "db.postgres.describe";
type Result<T> = std::result::Result<T, OrchestrationError>;
const MAX_PARALLEL: usize = 16;

pub(super) fn single_plan(agent: &str, optional: &[String]) -> Result<bool> {
    let Some(engine) = optional.iter().find_map(|item| Scope::from_action(item)) else {
        return Ok(false);
    };
    if !cfg!(target_os = "linux")
        || optional != [engine.action()]
        || !super::delegate_authority::supports_agent(agent)
        || !configured(engine.action())
    {
        return Err(denied());
    }
    Ok(true)
}

pub(super) fn configured(action: &str) -> bool {
    cfg!(target_os = "linux")
        && catalog::configured().is_ok_and(|rows| rows.iter().any(|v| v.scope().action() == action))
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sessionBindingRequired",
    )
}
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.sessionReadUnavailable",
    )
}

#[derive(Default)]
pub(super) struct Manager {
    reviews: Mutex<HashMap<String, Arc<Review>>>,
    active: Mutex<HashMap<String, Arc<Operation>>>,
}

struct Review {
    // The same revision observers are shared by the watcher, reader and
    // publisher. Never treat another one of these readers as a DB writer.
    gate: Mutex<()>,
    owner: Weak<OrchestrationService>,
    access: Access,
    source: Source,
    route: Route,
    token: String,
    expires: i64,
}

impl Review {
    fn while_current<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        let _reader = self.gate.lock().map_err(|_| denied())?;
        self.route.while_current(&self.source, action)
    }

    fn check(&self) -> Result<()> {
        let _reader = self.gate.lock().map_err(|_| denied())?;
        let owner = self.owner.upgrade().ok_or_else(denied)?;
        if self.access.scope != self.source.target.scope() {
            return Err(denied());
        }
        self.source.check()?;
        self.route.check()?;
        let s = owner.store_guard()?;
        self.access.verify(&owner, &s)
    }
}

struct Operation {
    approval: Arc<Review>,
    id: String,
    expires: i64,
    stop: CancellationToken,
    data: Mutex<Option<Projection>>,
}

impl Manager {
    pub(super) fn revoke(&self) {
        if let Ok(mut reviews) = self.reviews.lock() {
            reviews.clear();
        }
        if let Ok(active) = self.active.lock() {
            for op in active.values() {
                op.cancel();
            }
        }
    }

    fn retain_review(&self, review: Arc<Review>) -> Result<()> {
        let now = now_ms();
        let mut reviews = self.reviews.lock().map_err(|_| denied())?;
        reviews.retain(|_, old| old.expires > now);
        if review.expires <= now
            || (reviews.len() >= MAX_PARALLEL && !reviews.contains_key(&review.access.dispatch))
        {
            return Err(denied());
        }
        reviews.insert(review.access.dispatch.clone(), review);
        Ok(())
    }

    fn take(&self, dispatch: &str, task: &str, token: &str, vault: u64) -> Result<Arc<Review>> {
        let mut reviews = self.reviews.lock().map_err(|_| denied())?;
        let review = reviews.get(dispatch).ok_or_else(denied)?;
        if review.access.task != task
            || review.access.vault != vault
            || review.token != token
            || review.expires <= now_ms()
        {
            return Err(denied());
        }
        reviews.remove(dispatch).ok_or_else(denied)
    }

    fn reserve(&self, op: Arc<Operation>) -> Result<()> {
        let mut active = self.active.lock().map_err(|_| denied())?;
        let key = &op.approval.access.dispatch;
        if active.len() >= MAX_PARALLEL || active.contains_key(key) {
            return Err(denied());
        }
        active.insert(key.clone(), op);
        Ok(())
    }

    fn find(&self, dispatch: &str) -> Result<Option<Arc<Operation>>> {
        self.active
            .lock()
            .map_err(|_| denied())
            .map(|entries| entries.get(dispatch).cloned())
    }

    fn release(&self, op: &Operation) {
        if let Ok(mut active) = self.active.lock() {
            let key = &op.approval.access.dispatch;
            if active
                .get(key)
                .is_some_and(|v| std::ptr::eq(v.as_ref(), op))
            {
                active.remove(key);
            }
        }
    }
}

impl Operation {
    fn new(review: Arc<Review>) -> Result<Arc<Self>> {
        let now = now_ms();
        let expires = review.access.deadline.min(now.saturating_add(90_000));
        if review.expires <= now || expires <= now {
            return Err(denied());
        }
        Ok(Arc::new(Self {
            approval: review,
            id: Uuid::new_v4().to_string(),
            expires,
            stop: CancellationToken::new(),
            data: Mutex::default(),
        }))
    }

    fn start(self: &Arc<Self>, owner: &OrchestrationService) -> Result<()> {
        let review = &self.approval;
        review
            .while_current(|| {
                owner.commit_admitted(COMMAND, review.access.vault, |s| {
                    review.access.verify(owner, s)?;
                    self.open(s)?;
                    owner.worker_sessions.reserve(self.clone())
                })
            })
            .inspect_err(|_| owner.worker_sessions.release(self))
    }

    fn cancel(&self) {
        self.stop.cancel();
        if let Ok(mut data) = self.data.lock() {
            data.take();
        }
    }

    fn ensure_current(&self) -> Result<()> {
        if self.stop.is_cancelled() || now_ms() >= self.expires {
            return Err(denied());
        }
        self.approval.check()
    }

    fn publish(&self, projection: Projection) -> Result<()> {
        let review = &self.approval;
        let owner = review.owner.upgrade().ok_or_else(denied)?;
        review.while_current(|| {
            owner.commit_admitted(COMMAND, review.access.vault, |s| {
                review.access.verify(&owner, s)?;
                let mut data = self.data.lock().map_err(|_| denied())?;
                if data.is_some() || self.stop.is_cancelled() {
                    return Err(denied());
                }
                self.transition(s, "ready")?;
                *data = Some(projection);
                Ok(())
            })
        })
    }

    fn finish(&self, state: &str) {
        self.cancel();
        if let Some(owner) = self.approval.owner.upgrade() {
            // A concurrent consumer may already have committed its final
            // receipt. The SQL guard never allows replacing that decision.
            let _ = owner.commit(|s| self.transition(s, state));
            owner.worker_sessions.release(self);
        }
    }

    async fn live(self: &Arc<Self>) -> bool {
        let op = self.clone();
        tokio::task::spawn_blocking(move || op.ensure_current().is_ok())
            .await
            .unwrap_or(false)
    }

    async fn run(self: Arc<Self>) {
        let read = engine::read(self.approval.clone(), self.stop.clone());
        tokio::pin!(read);
        let outcome = loop {
            tokio::select! {
                result=&mut read=>break result,
                _=tokio::time::sleep(Duration::from_millis(200)), if !self.stop.is_cancelled()=>{
                    if !self.live().await{self.cancel();}
                }
            }
        };
        let state = match outcome {
            Err(Failure::Cancelled) => "cancelled",
            Err(Failure::Unconfirmed) => "unconfirmed",
            Err(Failure::Revoked) => "revoked",
            Err(Failure::Failed) => "failed",
            Err(Failure::Permissions) => "permissions",
            Err(Failure::Route) => "route",
            Ok(projection) => {
                let op = self.clone();
                let published = tokio::task::spawn_blocking(move || op.publish(projection).is_ok())
                    .await
                    .unwrap_or(false);
                if published {
                    loop {
                        tokio::select! {
                            _=self.stop.cancelled()=>break,
                            _=tokio::time::sleep(Duration::from_millis(500))=>{
                                if !self.live().await{break;}
                            }
                        }
                    }
                }
                if now_ms() >= self.expires {
                    "expired"
                } else {
                    "revoked"
                }
            }
        };
        let _ = tokio::task::spawn_blocking(move || self.finish(state)).await;
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
