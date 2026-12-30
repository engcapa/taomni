//! A public readiness check through a dedicated, approved SSH account.
//! No raw forward or listener command is exposed to a worker. The original
//! main-window subscriber starts, inspects and stops its own short lease.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use std::time::Instant;
use tokio::sync::Notify;

pub(super) const TTL_MS: i64 = 30_000;
pub(super) const PORT: u16 = 48117;
pub(super) const ADDRESS: &str = "127.0.0.1";

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Service {
    protocol: String,
    address: String,
    port: u16,
    ttl_secs: u32,
}

impl Service {
    pub(super) fn valid(&self) -> bool {
        self.protocol == "http-ready-v1"
            && self.address == ADDRESS
            && self.port == PORT
            && i64::from(self.ttl_secs) * 1000 == TTL_MS
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all_fields = "camelCase", deny_unknown_fields)]
pub(super) enum Command {
    #[serde(rename = "tunnel.review")]
    Review {
        subscriber: String,
        target_ref: String,
        route: route::Choice,
    },
    #[serde(rename = "tunnel.start")]
    Start {
        subscriber: String,
        target_ref: String,
        review: String,
        bind_addr: String,
        service: Service,
        host_changed: bool,
        confirmed: bool,
    },
    #[serde(rename = "tunnel.list")]
    List { subscriber: String },
    #[serde(rename = "tunnel.read")]
    Read {
        subscriber: String,
        operation_id: String,
        port: u16,
    },
    #[serde(rename = "tunnel.stop")]
    Stop {
        subscriber: String,
        operation_id: String,
    },
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Phase {
    Starting,
    Listening(u16),
    Requested(u16),
    Transferring,
    Closed,
}

struct Activation {
    operation: String,
    until: Instant,
}

pub(super) struct Grant {
    subscriber: String,
    approval: OnceLock<String>,
    active: OnceLock<Activation>,
    phase: Mutex<Phase>,
    wake: Notify,
}

impl Grant {
    fn new(subscriber: String) -> Self {
        Self {
            subscriber,
            approval: OnceLock::new(),
            active: OnceLock::new(),
            phase: Mutex::new(Phase::Starting),
            wake: Notify::new(),
        }
    }

    pub(super) fn subscriber(&self) -> &str {
        &self.subscriber
    }

    pub(super) fn verify(&self, owner: &OrchestrationService) -> Result<()> {
        if !cfg!(target_os = "linux")
            || owner.is_read_only()
            || self.subscriber.is_empty()
            || self.subscriber.len() > 128
            || self.active.get().is_some_and(|a| a.until <= Instant::now())
        {
            return Err(denied());
        }
        owner.with_owner_subscription(&self.subscriber, || Ok(()))
    }

    pub(super) fn opened(&self, operation: &str) -> Result<()> {
        if self.approval.get().is_none() || operation.is_empty() {
            return Err(denied());
        }
        self.active
            .set(Activation {
                operation: operation.to_owned(),
                until: Instant::now() + Duration::from_millis(TTL_MS as u64),
            })
            .map_err(|_| denied())
    }

    pub(super) fn left(&self) -> Result<Duration> {
        self.active
            .get()
            .and_then(|a| a.until.checked_duration_since(Instant::now()))
            .ok_or_else(denied)
    }

    pub(super) fn sent(&self) -> bool {
        self.phase
            .lock()
            .map_or(true, |p| matches!(*p, Phase::Transferring | Phase::Closed))
    }

    pub(super) fn matches(&self, operation: &str) -> bool {
        self.active
            .get()
            .is_some_and(|a| a.operation == operation && a.until > Instant::now())
    }

    fn approved(&self, review: &Review) -> bool {
        self.approval.get() == Some(&review.token)
    }

    fn describe(&self, op: &Operation) -> Result<Value> {
        if !self.matches(&op.id) || op.stop.is_cancelled() {
            return Err(denied());
        }
        let (state, port) = match *self.phase.lock().map_err(|_| denied())? {
            Phase::Starting => ("starting", None),
            Phase::Listening(port) => ("listening", Some(port)),
            Phase::Requested(_) | Phase::Transferring => ("reading", None),
            Phase::Closed => ("closed", None),
        };
        Ok(
            json!({"operationId":op.id,"state":state,"bindAddr":ADDRESS,"port":port,
            "expiresAtMs":op.expires,"targetRef":op.approval.resource.digest()}),
        )
    }

    fn request(&self, port: u16) -> Result<()> {
        let mut phase = self.phase.lock().map_err(|_| denied())?;
        if port == 0 || *phase != Phase::Listening(port) {
            return Err(denied());
        }
        *phase = Phase::Requested(port);
        self.wake.notify_one();
        Ok(())
    }

    pub(super) async fn wait_for_read(&self, port: u16) -> Result<()> {
        {
            let mut phase = self.phase.lock().map_err(|_| denied())?;
            if *phase != Phase::Starting || port == 0 {
                return Err(denied());
            }
            *phase = Phase::Listening(port);
        }
        self.wake.notified().await;
        let mut phase = self.phase.lock().map_err(|_| denied())?;
        if *phase != Phase::Requested(port) {
            return Err(denied());
        }
        *phase = Phase::Transferring;
        Ok(())
    }

    pub(super) fn complete(&self, review: &Review, ready: bool) -> Result<Projection> {
        let active = self.active.get().ok_or_else(denied)?;
        let mut phase = self.phase.lock().map_err(|_| denied())?;
        if *phase != Phase::Transferring
            || !self.approved(review)
            || !self.matches(&active.operation)
        {
            return Err(denied());
        }
        *phase = Phase::Closed;
        Ok(Projection::Health(Health {
            operation: active.operation.clone(),
            review: review.token.clone(),
            target: review.resource.digest(),
            ready,
        }))
    }
}

impl Review {
    pub(super) fn tunnel(&self) -> Result<&Grant> {
        let remote = self.remote().map_err(|_| denied())?;
        if self.access.scope != Scope::TunnelHealth
            || remote.source.target.scope() != self.access.scope
            || remote.trust.is_none()
        {
            return Err(denied());
        }
        remote.tunnel.as_deref().ok_or_else(denied)
    }

    pub(super) fn current_tunnel(&self) -> Result<()> {
        self.check()?;
        let owner = self.owner.upgrade().ok_or_else(denied)?;
        let op = owner
            .worker_sessions
            .find(&self.access.dispatch)?
            .ok_or_else(denied)?;
        if !std::ptr::eq(self, op.approval.as_ref()) || !self.tunnel()?.approved(self) {
            return Err(denied());
        }
        let store = owner.store_guard()?;
        op.verify_bound_receipt(&store, false)
    }
}

pub(super) struct Health {
    operation: String,
    review: String,
    target: String,
    ready: bool,
}

impl Health {
    pub(super) fn belongs_to(&self, op: &Operation) -> bool {
        self.operation == op.id
            && self.review == op.approval.token
            && self.target == op.approval.resource.digest()
            && op.approval.tunnel().is_ok_and(|grant| {
                grant.matches(&self.operation)
                    && grant.approved(&op.approval)
                    && grant
                        .phase
                        .lock()
                        .is_ok_and(|phase| *phase == Phase::Closed)
            })
    }

    pub(super) fn response(&self, target: &catalog::Target, id: &str) -> Result<Value> {
        if self.operation != id
            || self.target != target.digest()
            || target.scope() != Scope::TunnelHealth
        {
            return Err(denied());
        }
        Ok(json!({"operationId":id,"action":TUNNEL_HEALTH,"ready":self.ready}))
    }
}

impl Command {
    pub(super) fn apply(
        self,
        owner: &Arc<OrchestrationService>,
        access: Access,
        approve: impl FnOnce(Access, Resource) -> Result<Value>,
        take: impl FnOnce(&str) -> Result<Arc<Review>>,
        launch: impl FnOnce(Arc<Operation>),
    ) -> Result<Value> {
        if !cfg!(target_os = "linux") || access.scope != Scope::TunnelHealth || owner.is_read_only()
        {
            return Err(denied());
        }
        let subscriber_id = match &self {
            Self::Review { subscriber, .. }
            | Self::Start { subscriber, .. }
            | Self::List { subscriber }
            | Self::Read { subscriber, .. }
            | Self::Stop { subscriber, .. } => subscriber,
        }
        .clone();
        let subscriber = &subscriber_id;
        if subscriber.is_empty() || subscriber.len() > 128 {
            return Err(denied());
        }
        owner.with_owner_subscription(subscriber, || Ok(()))?;
        let find = |id: Option<&str>| -> Result<Option<Arc<Operation>>> {
            let Some(op) = owner.worker_sessions.find(&access.dispatch)? else {
                return Ok(None);
            };
            if op.approval.tunnel()?.subscriber() != subscriber || id.is_some_and(|v| v != op.id) {
                return Err(denied());
            }
            op.approval.access.verify_current(access.clone())?;
            Ok(Some(op))
        };
        match self {
            Self::Review {
                subscriber,
                target_ref,
                route,
            } => {
                let source = Source::capture_for(owner, &target_ref, REMOTE)?;
                if source.target.scope() != access.scope {
                    return Err(denied());
                }
                let mut resource =
                    Resource::connection(owner, source, route.resolve(owner)?, None)?;
                let Resource::Connection(remote) = &mut resource else {
                    return Err(denied());
                };
                remote.tunnel = Some(Box::new(Grant::new(subscriber)));
                approve(access, resource)
            }
            Self::Start {
                ref subscriber,
                target_ref,
                review,
                service,
                bind_addr,
                host_changed,
                confirmed,
            } => {
                let approved = take(&review)?;
                let grant = approved.tunnel()?;
                let remote = approved.remote().map_err(|_| denied())?;
                approved.access.verify_current(access)?;
                if !confirmed
                    || bind_addr != ADDRESS
                    || !service.valid()
                    || grant.subscriber() != subscriber
                    || approved.resource.digest() != target_ref
                    || remote
                        .source
                        .target
                        .ssh
                        .as_ref()
                        .and_then(|p| p.health.as_ref())
                        != Some(&service)
                    || approved.resource.trust().map(ssh::Trust::blocked) != Some(host_changed)
                {
                    return Err(denied());
                }
                grant.approval.set(review.clone()).map_err(|_| denied())?;
                let op = Operation::new(approved)?;
                op.start(owner)?;
                let response = json!({"status":"started","operationId":op.id,"expiresAtMs":op.expires,
                    "review":review,"targetRef":target_ref,"subscriber":subscriber,"service":service,"bindAddr":bind_addr});
                launch(op);
                Ok(response)
            }
            Self::List { .. } => {
                let mut items = Vec::new();
                if let Some(op) = find(None)? {
                    op.ensure_current()?;
                    items.push(op.approval.tunnel()?.describe(&op)?);
                }
                Ok(json!({"status":"tunnels","subscriber":subscriber,"items":items}))
            }
            Self::Read {
                ref operation_id,
                port,
                ..
            } => {
                let op = find(Some(operation_id))?.ok_or_else(denied)?;
                op.approval.current_tunnel()?;
                op.approval.tunnel()?.request(port)?;
                Ok(
                    json!({"status":"requested","operationId":operation_id,"subscriber":subscriber,"port":port}),
                )
            }
            Self::Stop {
                ref operation_id, ..
            } => {
                let op = find(Some(operation_id))?.ok_or_else(denied)?;
                let state = owner.commit_admitted(REMOTE, access.vault, |s| {
                    let state = if op.data.lock().map_err(|_| denied())?.is_some() {
                        "revoked"
                    } else {
                        "cancelling"
                    };
                    op.cancel();
                    op.transition(s, state)?;
                    Ok(state)
                })?;
                Ok(json!({"status":state,"operationId":operation_id,"subscriber":subscriber}))
            }
        }
    }
}
