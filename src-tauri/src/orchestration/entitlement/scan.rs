//! Volatile, isolated scan slots for budget approvals and read-only
//! comparison. Replacing one job never revokes another workflow.
use super::{COMMAND, OrchestrationService, OrchestrationStore, Result, changed, invalid, now_ms};
use crate::orchestration::billing_identity;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

pub(super) const MAX: usize = 1024;
pub(super) const PAGE: usize = 16;
const TTL_MS: i64 = 300_000;

// These counters allow a fast path for an unchanged database. A difference
// triggers a fresh scoped replay outside the writer, never a blind refusal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Stamp {
    local: u64,
    external: i64,
    pub authorities: [u8; 32],
}

impl Stamp {
    pub fn current(s: &OrchestrationStore) -> Result<Self> {
        let external = s
            .conn
            .query_row("PRAGMA data_version", [], |r| r.get(0))
            .map_err(|_| invalid())?;
        Ok(Self {
            local: s.conn.total_changes(),
            external,
            authorities: billing_identity::authority_version(),
        })
    }
}

#[derive(Clone)]
pub(super) struct Lease {
    pub id: String,
    pub epoch: u64,
    issued: i64,
    since: Instant,
    cancelled: Arc<AtomicBool>,
}

impl Lease {
    pub fn fresh(&self, epoch: u64, now: i64) -> bool {
        epoch == self.epoch
            && (self.issued..self.issued + TTL_MS).contains(&now)
            && self.since.elapsed().as_millis() < TTL_MS as u128
    }

    pub fn check(&self, owner: &OrchestrationService) -> Result<()> {
        if !self.fresh(self.epoch, now_ms()) || self.cancelled.load(Ordering::Acquire) {
            return Err(changed());
        }
        let _access = owner.authority_guard(COMMAND, self.epoch)?;
        Ok(())
    }

    pub fn attach(&self, view: &mut Value, checked: usize) {
        view["ticket"] = json!(self.id);
        view["checked"] = json!(checked);
        view["expiresAtMs"] = json!(self.issued + TTL_MS);
    }
}

struct Slot<T> {
    lease: Lease,
    // None while the caller owns one page. Cancellation still clears the
    // active lease without waiting for signatures or the primary connection.
    state: Option<T>,
}

pub(super) struct Queue<T>(Mutex<Option<Slot<T>>>);

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T> Queue<T> {
    fn clear(slot: &mut Option<Slot<T>>) {
        if let Some(active) = slot.take() {
            active.lease.cancelled.store(true, Ordering::Release);
        }
    }

    pub fn revoke(&self) {
        if let Ok(mut slot) = self.0.lock() {
            Self::clear(&mut slot);
        }
    }

    pub fn remove(&self, id: &str, epoch: u64) -> bool {
        self.0.lock().is_ok_and(|mut slot| {
            if slot
                .as_ref()
                .is_some_and(|s| s.lease.id == id && s.lease.epoch == epoch)
            {
                Self::clear(&mut slot);
                true
            } else {
                false
            }
        })
    }

    pub fn begin(&self, epoch: u64) -> Result<Lease> {
        let lease = Lease {
            id: uuid::Uuid::new_v4().to_string(),
            epoch,
            issued: now_ms(),
            since: Instant::now(),
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        let mut slot = self.0.lock().map_err(|_| changed())?;
        Self::clear(&mut slot);
        *slot = Some(Slot {
            lease: lease.clone(),
            state: None,
        });
        Ok(lease)
    }

    pub fn take(&self, id: &str, epoch: u64, valid: impl FnOnce(&T) -> bool) -> Result<(Lease, T)> {
        let mut slot = self.0.lock().map_err(|_| changed())?;
        let active = slot
            .as_mut()
            .filter(|s| {
                s.lease.id == id && s.lease.epoch == epoch && s.state.as_ref().is_some_and(valid)
            })
            .ok_or_else(changed)?;
        Ok((
            active.lease.clone(),
            active.state.take().ok_or_else(changed)?,
        ))
    }

    pub fn publish(&self, lease: &Lease, state: T) -> Result<()> {
        let mut slot = self.0.lock().map_err(|_| changed())?;
        let active = slot
            .as_mut()
            .filter(|s| {
                s.lease.id == lease.id && s.state.is_none() && s.lease.fresh(lease.epoch, now_ms())
            })
            .ok_or_else(changed)?;
        active.state = Some(state);
        Ok(())
    }
}
