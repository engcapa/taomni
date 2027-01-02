//! One authenticated session per CEF owner. Each socket may poll the shared
//! driver but only receives events carrying its complete, original owner.
use super::{Admission, EngineLease, Platform, contexts};
use crate::{
    runtime::Owner,
    session::{Event, driver::Driver},
};
use std::{
    collections::{HashMap, VecDeque},
    io,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use uuid::Uuid;

fn refused() -> io::Error {
    io::Error::other("browser-engine-unavailable")
}

struct Slot {
    owner: Owner,
    queued: VecDeque<Event>,
    terminal: bool,
    ended: bool,
}

struct Engine {
    relay: Option<Arc<super::relay::Relay>>,
    first: Owner,
    network: taomni_browser_routing::portable::Network,
    driver: Option<Driver>,
    lease: Box<dyn EngineLease>,
    slots: HashMap<Uuid, Slot>,
    last: u32,
    paired: bool,
    stopping: bool,
}

impl Engine {
    fn accepts(&self, owner: &Owner) -> bool {
        !self.stopping
            && self.lease.current()
            && self.relay.as_ref().is_none_or(|r| r.current())
            && self.first.host == owner.host
            && self.first.identity == owner.identity
            && self.first.generation == owner.generation
            && self.first.route_revision == owner.route_revision
            && !self.slots.contains_key(&owner.surface)
            && self.slots.len() < 32
    }

    fn driver(&mut self) -> io::Result<&mut Driver> {
        self.driver.as_mut().ok_or_else(refused)
    }

    fn queue(&mut self, id: Uuid, event: Event) -> io::Result<()> {
        let slot = self.slots.get_mut(&id).ok_or_else(refused)?;
        if slot.ended || slot.queued.len() >= 32 {
            return Err(refused());
        }
        slot.terminal |= matches!(&event, Event::Page(_, data) if matches!(data[3], 3 | 12));
        slot.ended = matches!(event, Event::Disconnected(_));
        slot.queued.push_back(event);
        Ok(())
    }

    fn pump(&mut self, now: Instant) -> io::Result<()> {
        let current = self.lease.current();
        match self.driver()?.poll(now, current)? {
            None | Some(Event::Heartbeat) => (),
            Some(Event::Paired) if !self.paired => {
                self.paired = true;
                let first = self.first.clone();
                self.driver()?.open(first, now)?;
            }
            Some(event) => {
                let owner = match &event {
                    Event::Opened(id)
                    | Event::Page(id, _)
                    | Event::Transfer(id, _)
                    | Event::Resume(id, _)
                    | Event::Disconnected(id) => id,
                    _ => return Err(refused()),
                };
                if self
                    .slots
                    .get(&owner.surface)
                    .is_none_or(|s| &s.owner != owner)
                {
                    return Err(refused());
                }
                self.queue(owner.surface, event)?;
            }
        }
        Ok(())
    }

    fn reap(mut self, context: &contexts::Context, expect_shutdown: bool) -> io::Result<()> {
        // On orderly shutdown both endpoints still have to authenticate
        // the final teardown. Revoking the relay before that verdict
        // makes the monitor report an upstream disconnect on a clean exit.
        if !expect_shutdown && let Some(relay) = self.relay.take() {
            relay.revoke();
        }
        let mut driver = self.driver.take().ok_or_else(|| {
            context.quarantine();
            refused()
        })?;
        driver.revoke();
        let exit = self.lease.terminate_and_wait();
        if let Some(relay) = self.relay.take() {
            relay.revoke();
        }
        if exit.is_err() && !self.lease.retirement_verified() {
            context.quarantine();
            return exit;
        }
        // Even a revoked protocol must join both workers after confirmed exit.
        let joined = driver.join_after_exit();
        if expect_shutdown && joined.is_err() {
            context.quarantine();
        }
        exit?;
        if expect_shutdown { joined } else { Ok(()) }
    }
}

#[derive(Default)]
pub(super) struct Pool(Mutex<Option<Engine>>);

impl Pool {
    #[cfg(any(windows, test))]
    pub(super) fn take_tool_window(
        &self,
        window: Uuid,
        surface: Uuid,
        document: u32,
        request: u32,
    ) -> Option<(u32, u64)> {
        let mut guard = self.0.lock().ok()?;
        let engine = guard.as_mut()?;
        let slot = engine.slots.get(&surface)?;
        if !engine.paired
            || engine.stopping
            || slot.terminal
            || slot.ended
            || slot.owner.window != window
            || slot.owner.surface != surface
            || engine.relay.as_ref().is_some_and(|relay| !relay.current())
        {
            return None;
        }
        let pid = engine.lease.verified_tool_process()?;
        let target = engine
            .driver
            .as_mut()?
            .take_tool_window(&slot.owner, document, request)?;
        Some((pid, target))
    }

    pub(super) fn existing(&self, owner: &Owner) -> io::Result<Option<Uuid>> {
        use std::sync::TryLockError;
        let guard = match self.0.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Poisoned(_)) => return Err(refused()),
        };
        let Some(engine) = guard.as_ref() else {
            return Ok(None);
        };
        if engine.stopping || engine.slots.values().all(|slot| slot.terminal) {
            return Ok(None);
        }
        if !engine.accepts(owner) {
            return Err(refused());
        }
        Ok(engine.paired.then_some(engine.first.surface))
    }

    fn lock(&self) -> MutexGuard<'_, Option<Engine>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(super) struct Connection {
    pool: Arc<Pool>,
    context: contexts::Context,
    owner: Owner,
    detached: bool,
}

impl Connection {
    pub(super) fn open(
        pool: Arc<Pool>,
        mut context: contexts::Context,
        platform: &dyn Platform,
        page: &Admission,
        live: impl Fn() -> bool,
    ) -> io::Result<Self> {
        let owner = &page.owner;
        let mut guard = pool.lock();
        let deadline = Instant::now() + Duration::from_secs(10);
        if guard
            .as_ref()
            .is_some_and(|engine| !engine.paired && engine.accepts(owner))
        {
            let first = guard.as_ref().ok_or_else(refused)?.first.clone();
            loop {
                if !live() || Instant::now() >= deadline {
                    return Err(refused());
                }
                drop(guard);
                std::thread::sleep(Duration::from_millis(4));
                guard = pool.lock();
                let engine = guard.as_ref().ok_or_else(refused)?;
                if engine.first != first || !engine.accepts(owner) {
                    return Err(refused());
                }
                if engine.paired {
                    break;
                }
            }
        }
        if !context.admits(owner, page.ephemeral) || !platform.current(owner.generation) || !live()
        {
            return Err(refused());
        }
        if let Some(start) = &page.start {
            if start.expected != guard.as_ref().map(|engine| engine.first.surface) {
                return Err(refused());
            }
            context.launch = start.launch;
            context.relay = start
                .relay
                .as_ref()
                .map(|offer| super::relay::Relay::claim(offer, start.launch).map(Arc::new))
                .transpose()?;
        }
        if let Some(engine) = guard.as_mut() {
            if !engine.accepts(owner) || !engine.paired || engine.network != page.network {
                return Err(refused());
            }
            let next = engine.last.checked_add(1).ok_or_else(refused)?;
            // The private control plane must reserve the same ID and target
            // before the data channel can signal O. A partial write makes the
            // whole session ambiguous. Never retry or reuse that handle.
            if engine
                .lease
                .reserve(next, owner, &page.destination)
                .and_then(|()| engine.driver()?.open(owner.clone(), Instant::now()))
                .is_err()
            {
                if let Some(engine) = guard.take() {
                    let _ = engine.reap(&context, false);
                } else {
                    context.quarantine();
                }
                return Err(refused());
            }
            engine.last = next;
        } else {
            let (driver, lease) =
                platform.start(owner, &page.destination, &page.network, &context)?;
            *guard = Some(Engine {
                relay: context.relay.clone(),
                first: owner.clone(),
                network: page.network.clone(),
                driver: Some(driver),
                lease,
                last: 1,
                slots: HashMap::new(),
                paired: false,
                stopping: false,
            });
        }
        guard.as_mut().ok_or_else(refused)?.slots.insert(
            owner.surface,
            Slot {
                owner: owner.clone(),
                queued: VecDeque::new(),
                terminal: false,
                ended: false,
            },
        );
        drop(guard);
        Ok(Self {
            pool,
            context,
            owner: owner.clone(),
            detached: false,
        })
    }

    fn with<T>(&self, f: impl FnOnce(&mut Engine) -> io::Result<T>) -> io::Result<T> {
        let mut guard = self.pool.lock();
        let engine = guard.as_mut().ok_or_else(refused)?;
        if self.detached
            || !self.context.current()
            || !engine.lease.current()
            || engine.relay.as_ref().is_some_and(|r| !r.current())
            || engine
                .slots
                .get(&self.owner.surface)
                .is_none_or(|s| s.owner != self.owner)
        {
            return Err(refused());
        }
        f(engine)
    }

    pub(super) fn sandbox_verified(&self) -> bool {
        self.with(|engine| Ok(engine.lease.sandbox_verified()))
            .unwrap_or(false)
    }

    pub(super) fn current(&self) -> bool {
        self.with(|_| Ok(())).is_ok()
    }

    pub(super) fn poll(&self) -> io::Result<Option<Event>> {
        self.with(|engine| {
            let id = self.owner.surface;
            let slot = engine.slots.get_mut(&id).ok_or_else(refused)?;
            if let Some(event) = slot.queued.pop_front() {
                return Ok(Some(event));
            }
            engine.pump(Instant::now())?;
            Ok(engine
                .slots
                .get_mut(&id)
                .ok_or_else(refused)?
                .queued
                .pop_front())
        })
    }

    pub(super) fn transfer(&self, bytes: &[u8]) -> io::Result<()> {
        self.with(|engine| {
            if engine.slots[&self.owner.surface].terminal {
                return Ok(());
            }
            engine
                .driver()?
                .transfer(&self.owner, bytes, Instant::now())
        })
    }

    pub(super) fn disconnect(&self) -> io::Result<()> {
        self.with(|engine| {
            if engine.slots[&self.owner.surface].terminal {
                return Ok(());
            }
            engine.driver()?.disconnect(&self.owner, Instant::now())
        })
    }

    pub(super) fn send(&self, bytes: &[u8]) -> io::Result<bool> {
        self.with(|engine| {
            // Another page may already have pumped our terminal receipt.
            // Never forward, rebind or acknowledge a command after that.
            if engine.slots[&self.owner.surface].terminal {
                return Ok(false);
            }
            engine.driver()?.send(&self.owner, bytes, Instant::now())
        })
    }

    /// The original process can exit immediately after writing Q. Drain
    /// only that terminal response from the already-bound pipe. No page
    /// traffic, re-pair, heartbeat dispatch or new reservation is possible.
    pub(super) fn shutdown_received(&mut self) -> io::Result<bool> {
        let mut guard = self.pool.lock();
        let engine = guard.as_mut().ok_or_else(refused)?;
        if self.detached
            || !self.context.current()
            || !engine.stopping
            || engine.slots.len() != 1
            || engine
                .slots
                .get(&self.owner.surface)
                .is_none_or(|s| !s.ended || s.owner != self.owner || !s.queued.is_empty())
        {
            return Err(refused());
        }
        if !engine.driver()?.drain_shutdown(Instant::now())? {
            return Ok(false);
        }
        // Keep the pool locked through exit verification and quarantine. A
        // racing open must never reuse the root between Q and the verdict.
        let engine = guard.take().ok_or_else(refused)?;
        self.detached = true;
        engine.reap(&self.context, true)?;
        Ok(true)
    }

    /// Returns true only for the final tab, whose socket must wait for Q.
    pub(super) fn finish(&mut self) -> io::Result<bool> {
        let last = self.with(|engine| {
            if !engine.slots[&self.owner.surface].ended {
                return Err(refused());
            }
            if engine.slots.len() > 1 {
                engine.slots.remove(&self.owner.surface);
                return Ok(false);
            }
            engine.stopping = true;
            engine.driver()?.stop(Instant::now())?;
            Ok(true)
        })?;
        self.detached = !last;
        Ok(last)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if self.detached {
            return;
        }
        let mut guard = self.pool.lock();
        // A worker from a failed generation cannot reap a replacement.
        if guard.as_ref().is_some_and(|engine| {
            engine
                .slots
                .get(&self.owner.surface)
                .is_some_and(|slot| slot.owner == self.owner)
        }) && let Some(engine) = guard.take()
        {
            let _ = engine.reap(&self.context, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_contention_can_settle_but_a_poisoned_engine_cannot_be_reused() {
        let pool = Pool::default();
        let owner = Owner {
            identity: Uuid::new_v4(),
            host: Uuid::new_v4(),
            generation: Uuid::new_v4(),
            surface: Uuid::new_v4(),
            window: Uuid::new_v4(),
            route_revision: 1,
        };
        assert_eq!(pool.existing(&owner).unwrap(), None);
        let guard = pool.lock();
        assert_eq!(pool.existing(&owner).unwrap(), None);
        drop(guard);
        std::thread::scope(|s| {
            assert!(
                s.spawn(|| {
                    let _guard = pool.lock();
                    panic!("simulated owner failure");
                })
                .join()
                .is_err()
            );
        });
        assert!(pool.existing(&owner).is_err());
    }
}
