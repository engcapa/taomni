//! One outstanding review for the local main window. Personal approval,
//! owner subscription and signed host pins never enter SQLite or backups.
use super::{
    Error, Input, LIFETIME, Owner, PluginRegistry, Reader, SLUG, Uuid, WIRE, lost, now_ms,
    verify_live_mutation,
};
use std::{
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(in crate::orchestration) struct Manager(Mutex<Option<Arc<Ticket>>>);

pub(super) struct Ticket {
    pub(super) operation: Uuid,
    pub(super) subscriber: String,
    pub(super) epoch: u64,
    pub(super) confirmation: Uuid,
    pub(super) deadline: Instant,
    pub(super) expires: i64,
    pub(super) reader: OnceLock<Reader>,
    pub(super) stop: CancellationToken,
    pub(super) wire: String,
    registry: Weak<PluginRegistry>,
    published: AtomicBool,
    used: AtomicBool,
}

impl Ticket {
    fn new(input: &Input<'_>, epoch: u64, registry: &Arc<PluginRegistry>) -> Self {
        Self {
            operation: input.operation,
            subscriber: input.subscriber.into(),
            epoch,
            confirmation: Uuid::new_v4(),
            deadline: Instant::now() + LIFETIME,
            expires: now_ms().saturating_add(LIFETIME.as_millis() as i64),
            reader: OnceLock::new(),
            stop: CancellationToken::new(),
            wire: format!("fleet-calculator-{}", Uuid::new_v4()),
            registry: Arc::downgrade(registry),
            published: AtomicBool::new(false),
            used: AtomicBool::new(false),
        }
    }

    fn available(&self) -> bool {
        !self.stop.is_cancelled() && now_ms() < self.expires && Instant::now() < self.deadline
    }

    fn matches(&self, input: &Input<'_>, epoch: u64) -> bool {
        input.operation == self.operation
            && input.subscriber == self.subscriber
            && self.epoch == epoch
    }

    fn same_registry(&self, registry: &Arc<PluginRegistry>) -> bool {
        Weak::ptr_eq(&self.registry, &Arc::downgrade(registry))
    }

    fn current(&self, owner: &Owner, registry: &Arc<PluginRegistry>) -> bool {
        self.available()
            && self.same_registry(registry)
            && owner.is_primary_writer()
            && !owner.is_read_only()
            && owner
                .live_plugin_registry()
                .is_some_and(|live| Arc::ptr_eq(&live, registry))
    }

    pub(super) fn live(&self, owner: &Owner, registry: &Arc<PluginRegistry>) -> bool {
        self.current(owner, registry)
            && verify_live_mutation(owner, WIRE, self.epoch).is_ok()
            && owner
                .with_owner_subscription(&self.subscriber, || Ok(()))
                .is_ok()
    }

    // Registry cancellation may call the old host. Never do it while
    // holding the slot or subscription lock, or by a renderer-supplied ID.
    fn stop_wire(&self) {
        self.stop.cancel();
        if let Some(registry) = self.registry.upgrade() {
            registry.cancel_request(SLUG, &self.wire);
        }
    }
}

impl Manager {
    pub(super) fn reserve(
        &self,
        input: &Input<'_>,
        epoch: u64,
        registry: &Arc<PluginRegistry>,
    ) -> Result<Arc<Ticket>, Error> {
        let ticket = Arc::new(Ticket::new(input, epoch, registry));
        let old = {
            let mut guard = self.0.lock().map_err(|_| lost())?;
            if guard.as_ref().is_some_and(|t| t.available()) {
                return Err(lost());
            }
            guard.replace(ticket.clone())
        };
        if let Some(old) = old {
            old.stop_wire();
        }
        Ok(ticket)
    }

    pub(super) fn claim(
        &self,
        input: &Input<'_>,
        epoch: u64,
        confirmation: Uuid,
        registry: &Arc<PluginRegistry>,
    ) -> Result<Arc<Ticket>, Error> {
        let guard = self.0.lock().map_err(|_| lost())?;
        let ticket = guard.as_ref().ok_or_else(lost)?;
        if !ticket.matches(input, epoch)
            || !ticket.same_registry(registry)
            || !ticket.available()
            || confirmation != ticket.confirmation
            || !ticket.published.load(Ordering::Acquire)
            || ticket.reader.get().is_none()
            || ticket.used.swap(true, Ordering::AcqRel)
        {
            return Err(lost());
        }
        Ok(ticket.clone())
    }

    pub(super) fn publish<T>(
        &self,
        owner: &Owner,
        registry: &Arc<PluginRegistry>,
        ticket: &Arc<Ticket>,
        review: bool,
        action: impl FnOnce() -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut guard = self.0.lock().map_err(|_| lost())?;
        if !guard.as_ref().is_some_and(|t| Arc::ptr_eq(t, ticket))
            || !ticket.current(owner, registry)
            || ticket.used.load(Ordering::Acquire) == review
            || ticket.published.load(Ordering::Acquire) == review
        {
            return Err(lost());
        }
        let value = action()?;
        if review {
            ticket.published.store(true, Ordering::Release);
        } else {
            // Consume before returning to IPC. A lost response is not replayable.
            guard.take();
        }
        Ok(value)
    }

    fn remove(&self, matches: impl FnOnce(&Arc<Ticket>) -> bool) {
        let removed = {
            let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.as_ref().is_some_and(matches) {
                return;
            }
            if let Some(ticket) = guard.as_ref() {
                ticket.stop.cancel();
            }
            guard.take()
        };
        if let Some(t) = removed {
            t.stop_wire();
        }
    }

    pub(super) fn finish(&self, ticket: &Arc<Ticket>) {
        self.remove(|t| Arc::ptr_eq(t, ticket));
    }

    pub(super) fn cancel(&self, input: &Input<'_>, epoch: u64) {
        self.remove(|t| t.matches(input, epoch));
    }

    pub(in crate::orchestration) fn unsubscribe(&self, id: &str) {
        self.remove(|t| t.subscriber == id);
    }

    pub(in crate::orchestration) fn revoke(&self) {
        self.remove(|_| true);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Phase;
    use super::*;

    #[test]
    fn r1186_rates_deadline_uses_both_monotonic_and_wall_clocks() {
        let input = Input {
            operation: Uuid::new_v4(),
            subscriber: "owner",
            phase: Phase::Review,
        };
        let registry = Arc::new(PluginRegistry::new("unopened-test-root"));
        let mut ticket = Ticket::new(&input, 7, &registry);
        ticket.expires = i64::MAX;
        ticket.deadline = Instant::now();
        assert!(!ticket.available());
        ticket.deadline = Instant::now() + LIFETIME;
        ticket.expires = now_ms();
        assert!(!ticket.available());
    }

    #[test]
    fn r1186_rates_expired_cleanup_cannot_cancel_replacement_or_reissue_a_claim() {
        let manager = Manager::default();
        let input = Input {
            operation: Uuid::new_v4(),
            subscriber: "owner",
            phase: Phase::Review,
        };
        let registry = Arc::new(PluginRegistry::new("unopened-test-root"));
        let mut ticket = Ticket::new(&input, 7, &registry);
        ticket.deadline = Instant::now();
        ticket.published.store(true, Ordering::Release);
        assert!(ticket.reader.set(Reader::detached_for_test()).is_ok());
        let ticket = Arc::new(ticket);
        *manager.0.lock().unwrap() = Some(ticket.clone());
        assert!(
            manager
                .claim(&input, 7, ticket.confirmation, &registry)
                .is_err()
        );
        let other = manager.reserve(&input, 7, &registry).unwrap();
        assert!(ticket.stop.is_cancelled());
        manager.finish(&ticket);
        assert!(!other.stop.is_cancelled());
        assert_ne!(ticket.wire, other.wire);
        assert_ne!(ticket.confirmation, other.confirmation);
    }
}
