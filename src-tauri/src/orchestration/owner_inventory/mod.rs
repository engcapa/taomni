//! Shared single-disclosure lifecycle. The type selects the exact action,
//! receipt marker, payload, consent and original subscription's private slot.
//! No caller may choose a different source, receive a new payload on a
//! comparison or reuse approval after a subscription or Vault transition.
use super::{
    command_authority::verify_live_mutation,
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use crate::kernel_registry::Failure;
use serde_json::{Value, json};
use std::{
    marker::PhantomData,
    time::{Duration, Instant},
};
use uuid::Uuid;

mod authorization;
#[cfg(test)]
#[path = "clock_tests.rs"]
mod clock_tests;
#[cfg(test)]
pub(super) use authorization::validate;
pub(super) use authorization::{admit, finish};

pub(super) const COMMAND: &str = "domain.execute";
const TTL_MS: i64 = 30_000;
pub(super) const CHECKS: u8 = 9;
const INTERVAL_MS: i64 = 3_000;
pub(super) type Result<T> = std::result::Result<T, OrchestrationError>;
pub(super) type Observation<T> = std::result::Result<T, Failure>;

pub(super) fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.scopeDenied")
}

pub(super) enum Release {
    List,
    Summarize,
}

pub(super) trait Source: Sized {
    const ACTION: &'static str;
    const MARKER: &'static str;
    const LIMIT: usize;
    const POLICY: &'static str;
    const RELEASE: Release;
    const FIELD: &'static str;
    fn consent() -> String;
    fn error(reason: Failure) -> OrchestrationError;
    fn read(live: &dyn Fn() -> bool) -> Observation<Self>;
    fn valid(&self) -> bool;
    fn fingerprint(&self) -> [u8; 32];
    fn project(self) -> Value;
    fn with_pending<T>(
        owner: &OrchestrationService,
        subscription: &str,
        action: impl FnOnce(&mut Pending<Self>) -> Result<T>,
    ) -> Result<T>;
}

// Advertising the request type never probes live kernel registrations.
pub(super) fn advertised(owner: &OrchestrationService, label: &str) -> bool {
    cfg!(target_os = "linux")
        && label == "main"
        && owner.is_primary_writer()
        && !owner.is_read_only()
        && !owner.is_vault_locked()
}

#[derive(Clone, Copy)]
pub(super) enum Stage {
    Waiting,
    Reading,
    Visible {
        fingerprint: [u8; 32],
        remaining: u8,
        last: Instant,
        authorized: i64,
    },
}
pub(super) struct Review {
    id: String,
    epoch: u64,
    started: i64,
    // Capture every observation, not just the original confirmation.
    // A later rollback cannot reuse a still-unexpired review.
    observed_at: i64,
    pub(super) until: Instant,
    operation: String,
    pub(super) stage: Stage,
}

// Owned by one subscription record. Dropping that record invalidates any
// in-flight read and discards its private comparison state.
pub(super) struct Pending<S: Source>(pub(super) Option<Review>, PhantomData<S>);
impl<S: Source> Default for Pending<S> {
    fn default() -> Self {
        Self(None, PhantomData)
    }
}
impl<S: Source> Pending<S> {
    pub(super) fn offer(&mut self, epoch: u64) -> Value {
        let started = now_ms();
        let item = Review {
            id: Uuid::new_v4().to_string(),
            epoch,
            started,
            observed_at: started,
            until: Instant::now() + Duration::from_millis(TTL_MS as u64),
            operation: Uuid::new_v4().to_string(),
            stage: Stage::Waiting,
        };
        let view = json!({"review":item.id,"expiresAtMs":item.started+TTL_MS,"limit":S::LIMIT,
            "checkLimit":CHECKS,"intervalMs":INTERVAL_MS});
        self.0 = Some(item);
        view
    }

    fn active(&mut self, id: &str, epoch: u64) -> Result<&mut Review> {
        self.active_at(id, epoch, now_ms(), Instant::now())
    }

    fn active_at(
        &mut self,
        id: &str,
        epoch: u64,
        wall: i64,
        monotonic: Instant,
    ) -> Result<&mut Review> {
        let item = self
            .0
            .as_ref()
            .filter(|item| item.id == id && item.epoch == epoch)
            .ok_or_else(denied)?;
        // Retire only the exact matching ticket. A stale request must not
        // withdraw a newer review. A clock fault or elapsed deadline is
        // terminal, even if a later wall-clock sample returns inside TTL.
        if monotonic >= item.until
            || wall < item.observed_at
            || !(item.started..item.started + TTL_MS).contains(&wall)
        {
            self.0 = None;
            return Err(denied());
        }
        let item = self.0.as_mut().ok_or_else(denied)?;
        item.observed_at = wall;
        Ok(item)
    }

    pub(super) fn cancel(&mut self, id: &str, epoch: u64) {
        self.0.take_if(|item| item.id == id && item.epoch == epoch);
    }

    fn claim(&mut self, id: &str, epoch: u64, compare: bool) -> Result<Claim> {
        let item = self.active(id, epoch)?;
        let (previous, authorized) = match (compare, item.stage) {
            (false, Stage::Waiting) => (None, item.observed_at),
            (
                true,
                Stage::Visible {
                    fingerprint,
                    remaining,
                    last,
                    authorized,
                },
            ) if remaining > 0 && last.elapsed() >= Duration::from_millis(INTERVAL_MS as u64) => {
                (Some((fingerprint, remaining - 1)), authorized)
            }
            _ => return Err(denied()),
        };
        item.stage = Stage::Reading;
        Ok(Claim {
            previous,
            operation: item.operation.clone(),
            authorized,
        })
    }
}

struct Claim {
    previous: Option<([u8; 32], u8)>,
    operation: String,
    authorized: i64,
}

impl Claim {
    // Journal the owner's consent before discovery, not a count, device,
    // subscription, result or proof of successful delivery.
    fn record<S: Source>(&self, store: &OrchestrationStore) -> Result<()> {
        let changed = store
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             SELECT ?1,'desktop:main',?2,'authorized',?3,?4 WHERE NOT EXISTS
             (SELECT 1 FROM audit_log WHERE operation_id=?1)",
                rusqlite::params![self.operation, S::POLICY, S::consent(), self.authorized],
            )
            .map_err(|_| denied())?;
        if changed != 1 {
            return Err(denied());
        }
        self.verify::<S>(store)
    }

    fn verify<S: Source>(&self, store: &OrchestrationStore) -> Result<()> {
        let ok: bool = store
            .conn
            .query_row(
                "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main' AND policy=?2
              AND decision='authorized' AND result=?3 AND created_at=?4
              THEN 1 END)=1 FROM audit_log WHERE operation_id=?1",
                rusqlite::params![self.operation, S::POLICY, S::consent(), self.authorized],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        // All review wall observations are taken in Pending::active under
        // the scoped slot. That ratchet begins before authorization and
        // brackets each audit check; a separate unsaved timestamp here
        // would otherwise miss a subsequent rollback to an earlier sample.
        if !ok {
            return Err(denied());
        }
        Ok(())
    }

    fn publish<S: Source>(&self, item: &mut Review, observed: S) -> Result<Value> {
        if !matches!(item.stage, Stage::Reading)
            || item.operation != self.operation
            || !observed.valid()
        {
            return Err(denied());
        }
        let mut reply = json!({"review":item.id,"expiresAtMs":item.started+TTL_MS});
        let fingerprint = observed.fingerprint();
        let remaining = if let Some((expected, remaining)) = self.previous {
            if fingerprint != expected {
                return Err(S::error(Failure::Changed));
            }
            reply["current"] = json!(true);
            reply["checksLeft"] = json!(remaining);
            remaining
        } else {
            reply[S::FIELD] = observed.project();
            CHECKS
        };
        item.stage = Stage::Visible {
            fingerprint,
            remaining,
            last: Instant::now(),
            authorized: self.authorized,
        };
        Ok(reply)
    }
}

pub(super) fn collect<S: Source>(
    owner: &OrchestrationService,
    subscription: &str,
    id: &str,
    epoch: u64,
    compare: bool,
    read: impl FnOnce(&dyn Fn() -> bool) -> Observation<S>,
) -> Result<Value> {
    let claim = {
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        S::with_pending(owner, subscription, |p| p.claim(id, epoch, compare))?
    };
    let check = || {
        verify_live_mutation(owner, COMMAND, epoch)?;
        if !owner.is_primary_writer() || owner.is_read_only() {
            return Err(denied());
        }
        S::with_pending(owner, subscription, |p| {
            let item = p.active(id, epoch)?;
            if !matches!(item.stage, Stage::Reading) || item.operation != claim.operation {
                return Err(denied());
            }
            Ok(())
        })
    };
    let result = (|| {
        check()?;
        if compare {
            let store = owner.store_guard()?;
            claim.verify::<S>(&store)?;
        } else {
            owner.commit_admitted(COMMAND, epoch, |store| {
                check()?;
                claim.record::<S>(store)
            })?;
        }
        check()?;
        // No authority lock, database transaction or subscription lock
        // may be held while traversing the fixed kernel metadata tree.
        let snapshot = read(&|| check().is_ok()).map_err(S::error)?;
        let store = owner.store_guard()?;
        claim.verify::<S>(&store)?;
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        check()?;
        S::with_pending(owner, subscription, |p| {
            claim.publish(p.active(id, epoch)?, snapshot)
        })
    })();
    if result.is_err() {
        let _ = S::with_pending(owner, subscription, |p| {
            p.cancel(id, epoch);
            Ok(())
        });
    }
    result
}
