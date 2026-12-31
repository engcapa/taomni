//! Second factor for one Linux revision comparison on a verified SSH
//! connection. Only the in-flight handshake can install a challenge or
//! declare it successful. No worker method accepts an authorization.
use super::{
    Engine, Failure, Operation, OrchestrationService, OrchestrationStore, REMOTE, REVISION, Result,
    Review, Scope, catalog::Target, denied, now_ms,
};
use crate::plugin::{PluginRegistry, agent_mfa::Broker};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use taomni_mfa_api::ssh_authentication::{Binding, REVIEW_MS, WINDOW_MS};
use tokio::sync::oneshot;
use uuid::Uuid;
use zeroize::Zeroizing;

mod approval;
mod receipts;
pub(crate) use approval::{Request, execute};

const PENDING: &str = "awaitingAuthentication";
const SUBMITTING: &str = "authenticating";
const POLICY: &str = "mfa.authorize_authentication";

struct Round {
    id: String,
    created: i64,
    expires: i64,
    until: Instant,
    connection: Arc<AtomicBool>,
}

impl Round {
    fn current(&self, now: i64) -> bool {
        self.created <= now
            && now < self.expires
            && Instant::now() < self.until
            && self.connection.load(Ordering::Acquire)
    }
}

struct Proof {
    subscription: String,
    round: Arc<Round>,
    at: i64,
    digest: String,
}

struct Approved {
    proof: Arc<Proof>,
    registry: Arc<PluginRegistry>,
    profile: PathBuf,
}

#[derive(Default)]
enum State {
    #[default]
    Initial,
    Waiting {
        round: Arc<Round>,
        view: Option<(Uuid, String)>,
        sender: oneshot::Sender<Approved>,
    },
    Submitted(Arc<Proof>),
    Verified(Arc<Proof>),
    Closed,
}

#[derive(Default)]
pub(super) struct Slot(Mutex<State>);

fn target(op: &Operation) -> Result<&Target> {
    let remote = op.approval.remote().map_err(|_| denied())?;
    let target = &remote.source.target;
    if op.approval.access.scope != Scope::SshRevision
        || target.engine != Engine::Ssh
        || target.authenticator_id().is_none()
        || !target
            .ssh
            .as_ref()
            .is_some_and(|pin| pin.valid(Engine::Ssh))
        || op.approval.resource.trust().is_none()
        || op.stop.is_cancelled()
        || now_ms() >= op.expires
    {
        return Err(denied());
    }
    Ok(target)
}

fn resolve(review: &Arc<Review>) -> Result<Arc<Operation>> {
    let owner = review.owner.upgrade().ok_or_else(denied)?;
    let op = owner
        .worker_sessions
        .find(&review.access.dispatch)?
        .ok_or_else(denied)?;
    if !Arc::ptr_eq(&op.approval, review) {
        return Err(denied());
    }
    target(&op)?;
    Ok(op)
}

// The gate, route and main writer are held only for the decision or a
// receipt transition. Never hold them across the SSH or module call.
fn transact<T>(op: &Operation, f: impl FnOnce(&OrchestrationStore) -> Result<T>) -> Result<T> {
    let review = &op.approval;
    let owner = review.owner.upgrade().ok_or_else(denied)?;
    review.while_current(|| {
        owner.commit_admitted(REMOTE, review.access.vault, |s| {
            target(op)?;
            review.verify(&owner, s)?;
            f(s)
        })
    })
}

pub(super) struct Waiting {
    receiver: oneshot::Receiver<Approved>,
    until: Instant,
}

pub(super) fn begin(op: &Operation, connection: Arc<AtomicBool>) -> Result<Waiting> {
    transact(op, |s| {
        receipts::phase(op, s, "reading", None)?;
        let mut slot = op.authentication.0.lock().map_err(|_| denied())?;
        if !matches!(*slot, State::Initial) || !connection.load(Ordering::Acquire) {
            return Err(denied());
        }
        let now = now_ms();
        let expires = op.expires.min(now.saturating_add(REVIEW_MS));
        if expires <= now {
            return Err(denied());
        }
        let until = Instant::now() + Duration::from_millis((expires - now) as u64);
        let round = Arc::new(Round {
            id: Uuid::new_v4().to_string(),
            created: now,
            expires,
            until,
            connection,
        });
        let (sender, receiver) = oneshot::channel();
        receipts::advance(op, s, "reading", PENDING)?;
        *slot = State::Waiting {
            round,
            view: None,
            sender,
        };
        Ok(Waiting { receiver, until })
    })
}

fn current(op: &Operation, proof: &Arc<Proof>) -> Result<()> {
    let owner = op.approval.owner.upgrade().ok_or_else(denied)?;
    op.approval.while_current(|| {
        let store = owner.store_guard()?;
        target(op)?;
        op.approval.verify(&owner, &store)?;
        owner.with_owner_subscription(&proof.subscription, || Ok(()))?;
        receipts::phase(op, &store, SUBMITTING, Some(proof))?;
        let slot = op.authentication.0.lock().map_err(|_| denied())?;
        if !proof.round.current(now_ms())
            || !matches!(&*slot, State::Submitted(original) if Arc::ptr_eq(original, proof))
        {
            return Err(denied());
        }
        Ok(())
    })
}

pub(super) struct Answer {
    op: Arc<Operation>,
    proof: Arc<Proof>,
    pub(super) value: Zeroizing<String>,
}

impl Answer {
    // Once submitted the primary audit is no longer in the reading phase.
    // Only this exact challenge can validate an answer for this connection.
    pub(super) async fn recheck(&self) -> std::result::Result<(), Failure> {
        let op = self.op.clone();
        let proof = self.proof.clone();
        tokio::task::spawn_blocking(move || {
            if !Arc::ptr_eq(&resolve(&op.approval)?, &op) {
                return Err(denied());
            }
            op.approval.check()?;
            current(&op, &proof)
        })
        .await
        .map_err(|_| Failure::Revoked)?
        .map_err(|_| Failure::Revoked)
    }

    pub(super) fn fresh(&self) -> bool {
        let now = now_ms();
        self.proof.round.current(now)
            && !self.op.stop.is_cancelled()
            && now >= self.proof.at
            && now / WINDOW_MS == self.proof.at / WINDOW_MS
            && now % WINDOW_MS < WINDOW_MS - 2_000
    }

    pub(super) async fn accepted(self) -> std::result::Result<(), Failure> {
        tokio::task::spawn_blocking(move || verified(self.op, self.proof))
            .await
            .map_err(|_| Failure::Revoked)?
            .map_err(|_| Failure::Revoked)
    }
}

fn verified(op: Arc<Operation>, proof: Arc<Proof>) -> Result<()> {
    transact(&op, |s| {
        let mut slot = op.authentication.0.lock().map_err(|_| denied())?;
        if !proof.round.current(now_ms())
            || !matches!(&*slot, State::Submitted(p) if Arc::ptr_eq(p, &proof))
        {
            return Err(denied());
        }
        op.approval
            .owner
            .upgrade()
            .ok_or_else(denied)?
            .with_owner_subscription(&proof.subscription, || Ok(()))?;
        receipts::phase(&op, s, SUBMITTING, Some(&proof))?;
        receipts::accepted(&op, s, &proof)?;
        *slot = State::Verified(proof);
        Ok(())
    })
}

#[cfg(test)]
impl Waiting {
    // Exercise only the receipt transition after a typed driver outcome.
    // There is no production path from the UI or a worker to this helper.
    pub(super) fn verify_driver_outcome(mut self, op: &Arc<Operation>) -> Result<()> {
        let approved = self.receiver.try_recv().map_err(|_| denied())?;
        current(op, &approved.proof)?;
        verified(op.clone(), approved.proof)
    }
}

fn prepare(op: Arc<Operation>, approved: Approved) -> Result<Answer> {
    let proof = approved.proof;
    current(&op, &proof)?;
    let source = target(&op)?;
    let pin = source.ssh.as_ref().ok_or_else(denied)?;
    let binding = Binding {
        account_id: source.authenticator_id().ok_or_else(denied)?.to_owned(),
        issuer: format!("Taomni SSH {}", pin.host_key_sha256),
        account_name: source.account_label(),
        operation_id: op.id.clone(),
        round_id: proof.round.id.clone(),
        context_digest: proof.digest.clone(),
        issued_at_ms: proof.round.created,
        expires_at_ms: proof.round.expires,
        window: (proof.at / WINDOW_MS) as u64,
    };
    let deadline = proof
        .round
        .until
        .min(Instant::now() + Duration::from_secs(5));
    if !binding.valid_at(now_ms()) {
        return Err(denied());
    }
    let broker = Broker::bind(&approved.registry, &approved.profile).map_err(|_| denied())?;
    let value = broker
        .issue(binding, deadline, &op.stop, || current(&op, &proof).is_ok())
        .map_err(|_| denied())?;
    current(&op, &proof)?;
    Ok(Answer { op, proof, value })
}

pub(super) async fn respond(
    review: Arc<Review>,
    connection: Arc<AtomicBool>,
) -> std::result::Result<Answer, Failure> {
    let (op, wait) = tokio::task::spawn_blocking(move || {
        let op = resolve(&review)?;
        let wait = begin(&op, connection)?;
        Ok::<_, super::OrchestrationError>((op, wait))
    })
    .await
    .map_err(|_| Failure::Revoked)?
    .map_err(|_| Failure::Revoked)?;
    let approved = tokio::time::timeout_at(wait.until.into(), wait.receiver)
        .await
        .map_err(|_| Failure::Permissions)?
        .map_err(|_| Failure::Revoked)?;
    tokio::task::spawn_blocking(move || prepare(op, approved))
        .await
        .map_err(|_| Failure::Revoked)?
        .map_err(|_| Failure::Permissions)
}
