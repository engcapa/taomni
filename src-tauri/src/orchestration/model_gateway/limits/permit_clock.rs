//! A durable permit is a record of the owner decision, not a clock or a
//! new permission after restart. The process-local lifetime cannot be
//! recreated from SQLite, and observation of expiry/rollback retires it.
use super::{Permit, Result, TTL, blocked};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

// Entries contain only exact local authority identities and clocks; never
// credentials, request bodies, usage, or charges. Refuse a new check on
// exhaustion instead of evicting live independent owners/accounts.
const MAX_LIVE: usize = 1024;

type Key = (String, Permit);

struct Lifetime {
    issued: Instant,
    deadline: Instant,
    observed: i64,
    epoch: Weak<AtomicU64>,
}

#[derive(Default)]
struct Registry {
    entries: HashMap<Key, Lifetime>,
}

static LIVE: OnceLock<Mutex<Registry>> = OnceLock::new();

fn registry() -> &'static Mutex<Registry> {
    LIVE.get_or_init(|| Mutex::new(Registry::default()))
}

pub(super) fn now() -> Instant {
    #[cfg(test)]
    if let Some(at) = TEST_NOW.with(|slot| slot.get()) {
        return at;
    }
    Instant::now()
}

#[cfg(test)]
thread_local! {
    static TEST_NOW: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn at<T>(instant: Instant, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Instant>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_NOW.with(|slot| slot.set(self.0));
        }
    }
    let _restore = Restore(TEST_NOW.with(|slot| slot.replace(Some(instant))));
    run()
}

pub(super) fn register(
    scope: &str,
    permit: &Permit,
    epoch: &Arc<AtomicU64>,
    issued: Instant,
) -> Result<()> {
    registry()
        .lock()
        .map_err(|_| blocked())?
        .insert(scope, permit, epoch, issued, now())
}

pub(super) fn current(scope: &str, permit: &Permit, wall: i64) -> bool {
    registry()
        .lock()
        .is_ok_and(|mut registry| registry.current(scope, permit, wall, now()))
}

pub(super) fn take(scope: &str, permit: &Permit, wall: i64) -> bool {
    registry().lock().is_ok_and(|mut registry| {
        registry.current(scope, permit, wall, now())
            && registry
                .entries
                .remove(&(scope.to_owned(), permit.clone()))
                .is_some()
    })
}

pub(super) fn retire(scope: &str, permit: &Permit) {
    // Poisoned state is already ineligible for any subsequent read.
    if let Ok(mut registry) = registry().lock() {
        registry.entries.remove(&(scope.to_owned(), permit.clone()));
    }
}

impl Registry {
    fn insert(
        &mut self,
        scope: &str,
        permit: &Permit,
        epoch: &Arc<AtomicU64>,
        issued: Instant,
        observed: Instant,
    ) -> Result<()> {
        let deadline = issued
            .checked_add(Duration::from_millis(TTL as u64))
            .ok_or_else(blocked)?;
        if observed < issued
            || observed >= deadline
            || permit.approved.checked_add(TTL) != Some(permit.expires)
            || epoch.load(Ordering::Acquire) != permit.epoch
        {
            return Err(blocked());
        }
        // Sweep expired/dead epochs using the real monotonic clock; the
        // individual observation may be injected by a deterministic test.
        let sweep = Instant::now();
        self.entries.retain(|(_, grant), lifetime| {
            lifetime.deadline > sweep
                && lifetime
                    .epoch
                    .upgrade()
                    .is_some_and(|epoch| epoch.load(Ordering::Acquire) == grant.epoch)
        });
        let key = (scope.to_owned(), permit.clone());
        if self.entries.len() >= MAX_LIVE || self.entries.contains_key(&key) {
            return Err(blocked());
        }
        self.entries.insert(
            key,
            Lifetime {
                issued,
                deadline,
                observed: permit.approved,
                epoch: Arc::downgrade(epoch),
            },
        );
        Ok(())
    }

    fn current(&mut self, scope: &str, permit: &Permit, wall: i64, now: Instant) -> bool {
        let key = (scope.to_owned(), permit.clone());
        let Some(lifetime) = self.entries.get_mut(&key) else {
            return false;
        };
        if now < lifetime.issued
            || now >= lifetime.deadline
            || wall < permit.approved
            || wall >= permit.expires
            || wall < lifetime.observed
            || !lifetime
                .epoch
                .upgrade()
                .is_some_and(|current| current.load(Ordering::Acquire) == permit.epoch)
        {
            // No read path may register a missing key; only a new explicit
            // owner decision with a new original revision can do that.
            self.entries.remove(&key);
            return false;
        }
        lifetime.observed = wall;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r3020_registry_capacity_denies_new_check_without_evicting_live_exact_identity() {
        let epoch = Arc::new(AtomicU64::new(1));
        let now = Instant::now();
        let mut registry = Registry::default();
        let permit = |revision| Permit {
            generation: "g".into(),
            instance: "instance".into(),
            epoch: 1,
            revision: format!("revision-{revision}"),
            credential: "digest".into(),
            approved: 501,
            expires: 501 + TTL,
        };
        for index in 0..MAX_LIVE {
            registry
                .insert("account", &permit(index), &epoch, now, now)
                .unwrap();
        }
        assert_eq!(registry.entries.len(), MAX_LIVE);
        assert!(
            registry
                .insert("other-account", &permit(MAX_LIVE), &epoch, now, now)
                .is_err()
        );
        assert!(registry.current("account", &permit(0), 502, now));
        assert!(!registry.current("other-account", &permit(0), 502, now));
        assert!(!registry.current("account", &permit(0), 501 + TTL, now));
        assert_eq!(registry.entries.len(), MAX_LIVE - 1);
        registry
            .insert("other-account", &permit(MAX_LIVE), &epoch, now, now)
            .unwrap();
        assert!(registry.current("other-account", &permit(MAX_LIVE), 502, now));
        assert!(!registry.current("account", &permit(0), 502, now));
    }
}
