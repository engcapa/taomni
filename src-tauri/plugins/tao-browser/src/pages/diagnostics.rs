//! Separate runtime and owner for each confirmed diagnostic window.
//! No browser page listener, tab target or session settings enter this path.
use super::{Platform, contexts::Context, owners::Owners};
use crate::{runtime::Owner, store::Store};
use serde_json::{Value, json};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use taomni_browser_routing::portable::Network;
use uuid::Uuid;

fn denied() -> io::Error {
    io::Error::other("browser-diagnostic-unavailable")
}

#[derive(Default)]
pub(super) struct Control {
    revoked: AtomicBool,
    verified: AtomicBool,
    failed: AtomicBool,
}

impl Control {
    pub(super) fn current(&self) -> bool {
        !self.revoked.load(Ordering::Acquire)
    }

    // Only after the platform has verified process roles, route and the
    // permanent native warning in an independent blank window.
    pub(super) fn verified(&self) {
        self.verified.store(true, Ordering::Release);
    }

    fn status(&self) -> &'static str {
        if self.failed.load(Ordering::Acquire) {
            "failed"
        } else if self.verified.load(Ordering::Acquire) {
            "unsandboxed"
        } else {
            "verifying"
        }
    }
}

struct Window {
    id: Uuid,
    selected: String,
    control: Arc<Control>,
    worker: JoinHandle<io::Result<()>>,
}

impl Window {
    fn stop(self) -> io::Result<()> {
        self.control.revoked.store(true, Ordering::Release);
        self.worker.join().map_err(|_| denied())?
    }
}

#[derive(Default)]
pub(super) struct Windows(Vec<Window>);

pub(super) struct Startup<'a> {
    pub store: &'a Store,
    pub owners: &'a mut Owners,
    pub platform: Arc<dyn Platform>,
    pub selected: String,
    pub requested: &'a Owner,
    pub route: Network,
    pub launch: Uuid,
}

impl Windows {
    pub(super) fn begin(&mut self, start: Startup<'_>) -> io::Result<Value> {
        self.0.retain(|w| !w.worker.is_finished());
        if self.0.len() >= 4
            || start.platform.diagnostic_blocked(&start.route).is_some()
            || !start.platform.current(start.requested.generation)
            || start.launch.get_version_num() != 4
            || !matches!(start.route, Network::Direct | Network::Manual { .. })
        {
            return Err(denied());
        }
        let owner = Owner {
            host: start.requested.host,
            generation: start.requested.generation,
            window: Uuid::new_v4(),
            surface: Uuid::new_v4(),
            identity: Uuid::new_v4(),
            route_revision: start.requested.route_revision,
        };
        let root = start.owners.acquire(start.store, "", &owner, true)?;
        let mut context = root.context(&owner, true)?;
        context.launch = start.launch;
        let control = Arc::new(Control::default());
        let signal = control.clone();
        let id = Uuid::new_v4();
        let worker = thread::Builder::new()
            .name("browser-diagnostic".into())
            .spawn(move || {
                let result = run(
                    start.platform.as_ref(),
                    &owner,
                    &start.route,
                    &context,
                    &signal,
                );
                if result.is_err() {
                    signal.failed.store(true, Ordering::Release);
                }
                result
            })?;
        self.0.push(Window {
            id,
            selected: start.selected,
            control,
            worker,
        });
        Ok(json!({"status":"diagnostic"}))
    }

    pub(super) fn state(&self) -> Vec<Value> {
        self.0
            .iter()
            .filter_map(|w| {
                let status = w.control.status();
                if w.worker.is_finished() && status == "unsandboxed" {
                    return None;
                }
                let status = if w.worker.is_finished() {
                    "failed"
                } else {
                    status
                };
                Some(json!({"id":w.id,"status":status}))
            })
            .collect()
    }

    pub(super) fn stop(&mut self, id: Uuid) -> io::Result<()> {
        let index = self.0.iter().position(|w| w.id == id).ok_or_else(denied)?;
        let window = self.0.remove(index);
        let failed = window.control.failed.load(Ordering::Acquire);
        let result = window.stop();
        if failed { Ok(()) } else { result }
    }

    pub(super) fn revoke(&mut self, selected: Option<&str>) {
        for window in self
            .0
            .extract_if(.., |w| selected.is_none_or(|id| w.selected == id))
        {
            let _ = window.stop();
        }
    }
}

fn run(
    platform: &dyn Platform,
    owner: &Owner,
    route: &Network,
    context: &Context,
    control: &Control,
) -> io::Result<()> {
    if !control.current() {
        return Ok(());
    }
    if !context.admits(owner, true)
        || context.relay.is_some()
        || !platform.current(owner.generation)
        || platform.diagnostic_blocked(route).is_some()
    {
        return Err(denied());
    }
    // A platform unable to confirm *all* process exits must quarantine
    // the context before returning, just as on a normal launch.
    platform.diagnose(owner, route, context, control)?;
    if control.current() && !control.verified.load(Ordering::Acquire) {
        return Err(denied());
    }
    Ok(())
}

impl Drop for Windows {
    fn drop(&mut self) {
        self.revoke(None);
    }
}

#[cfg(test)]
mod tests;
