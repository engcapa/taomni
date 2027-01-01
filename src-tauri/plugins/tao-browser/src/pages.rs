//! Core-only admission. Never construct an engine or open a listener until
//! the native supervisor holds a qualified platform lease.
use crate::{profile::Settings, runtime::Owner, session::driver::Driver};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io,
    net::{Ipv4Addr, TcpListener},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use taomni_browser_routing::portable::Network;
use taomni_plugin_api::{ErrorCode, RpcError};
use uuid::Uuid;

mod channel;
mod connected;
pub(super) mod contexts;
#[cfg(test)]
mod lifecycle;
#[cfg(test)]
mod tests;
#[cfg(all(
    windows,
    target_arch = "x86_64",
    any(test, feature = "windows-cef-candidate")
))]
pub mod windows;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Principal {
    window_instance: String,
    surface_id: String,
    host_instance: String,
    identity_id: String,
    generation: String,
    route_revision: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    owner: Principal,
    tab_id: String,
    address: String,
    ephemeral: bool,
    #[serde(default)]
    application_route: Option<Network>,
    settings_revision: Option<u64>,
    app_snapshot: Option<crate::network_status::Application>,
    review_id: Option<Uuid>,
}

struct Admission {
    owner: Owner,
    destination: url::Url,
    network: Network,
    ephemeral: bool,
}

fn rejected() -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, "browser-invalid-page")
}

fn id(value: &str) -> Result<Uuid, RpcError> {
    Uuid::parse_str(value)
        .ok()
        .filter(|x| !x.is_nil() && x.to_string() == value)
        .ok_or_else(rejected)
}

impl Request {
    fn resolve(&self, session: &super::Session) -> Result<Admission, RpcError> {
        let owner = &self.owner;
        session.current(
            &owner.host_instance,
            self.settings_revision.unwrap_or(owner.route_revision),
        )?;
        if self.settings_revision.is_some()
            && owner.route_revision != session.routes.revision(&owner.identity_id)
        {
            return Err(rejected());
        }
        let generation = id(&owner.generation)?;
        if generation != session.pages.generation
            || self.tab_id.is_empty()
            || self.tab_id.len() > 160
            || self.tab_id.chars().any(char::is_control)
            || owner.route_revision > i32::MAX as u64
        {
            return Err(rejected());
        }
        let (identity, network, destination) = if self.ephemeral {
            if owner.identity_id != "private" {
                return Err(rejected());
            }
            let (_, url) = Settings::default()
                .resolve(&self.address, None, None)
                .map_err(|_| rejected())?;
            // Each independent private page has a new, nonpersistent context.
            (Uuid::new_v4(), Network::Direct, url)
        } else {
            let (chosen, url) = session
                .settings
                .resolve_page(&self.address, Some(&owner.identity_id))
                .map_err(|_| rejected())?;
            let entry = session
                .settings
                .profile
                .identities
                .iter()
                .find(|v| v.enabled && v.id == owner.identity_id && v.id == chosen)
                .ok_or_else(rejected)?;
            let network = effective_network(
                session.routes.route(&entry.preferences.network),
                self.application_route.as_ref(),
            );
            (id(&chosen)?, network.clone(), url)
        };
        if destination.as_str() != self.address {
            return Err(rejected());
        }
        Ok(Admission {
            owner: Owner {
                host: id(&owner.host_instance)?,
                generation,
                window: id(&owner.window_instance)?,
                surface: id(&owner.surface_id)?,
                identity,
                route_revision: owner.route_revision,
            },
            destination,
            network,
            ephemeral: self.ephemeral,
        })
    }
}

// Only Core can open a page. Resolve again for each new ticket, without
// persisting the Settings route or substituting it for a private/manual tab.
pub(super) fn effective_network<'a>(
    selected: &'a Network,
    snapshot: Option<&'a Network>,
) -> &'a Network {
    match (selected, snapshot) {
        (Network::Application, Some(route)) => route,
        _ => selected,
    }
}

// The lease owns the engine process tree and policy context. Revocation
// interrupts both pipe endpoints before the I/O workers are joined.
pub(super) trait EngineLease: Send {
    fn current(&self) -> bool;
    fn sandbox_verified(&self) -> bool {
        false
    }
    fn reserve(&mut self, id: u32, owner: &Owner, destination: &url::Url) -> io::Result<()>;
    fn terminate_and_wait(&mut self) -> io::Result<()>;
}

pub(super) trait Platform: Send + Sync {
    fn current(&self, generation: Uuid) -> bool;
    fn reviewed_launch(&self) -> bool {
        false
    }
    fn transport(&self) -> &'static str {
        "restrictedFixture"
    }
    fn capabilities(&self) -> Value {
        capabilities("not-qualified")
    }
    fn route(&self, network: &Network) -> Result<&'static str, RpcError>;
    fn start(
        &self,
        owner: &Owner,
        destination: &url::Url,
        network: &Network,
        context: &contexts::Context,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)>;
}

struct Worker {
    surface: Uuid,
    window: Uuid,
    tab: String,
    identity: String,
    verified: Arc<AtomicBool>,
    revoked: Arc<AtomicBool>,
    handle: JoinHandle<io::Result<()>>,
}

pub(super) struct Pages {
    generation: Uuid,
    platform: Option<Arc<dyn Platform>>,
    workers: Vec<Worker>,
    root: Option<contexts::Ticket>,
    downloads: std::collections::HashMap<String, crate::downloads::Manager>,
}

impl Pages {
    pub(super) fn blocked(generation: Uuid) -> Self {
        Self {
            generation,
            platform: None,
            workers: Vec::new(),
            root: None,
            downloads: Default::default(),
        }
    }

    pub(super) fn bind(&mut self, platform: Arc<dyn Platform>) -> io::Result<()> {
        if !platform.current(self.generation) || self.platform.is_some() || self.root.is_some() {
            return Err(io::Error::other("browser-stale-platform"));
        }
        self.platform = Some(platform);
        Ok(())
    }

    fn qualified(&self) -> Option<&Arc<dyn Platform>> {
        self.platform.as_ref().filter(|p| {
            p.current(self.generation) && self.root.as_ref().is_none_or(|root| root.available())
        })
    }

    pub(super) fn ready(&self) -> bool {
        self.qualified().is_some()
    }

    pub(super) fn route(&self, network: &Network) -> Result<&'static str, RpcError> {
        match self.qualified() {
            None => Ok("blocked"),
            Some(platform) => platform.route(network),
        }
    }

    pub(super) fn open(
        session: &mut super::Session,
        mut request: Request,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<Value, RpcError> {
        session.observe_application(request.app_snapshot.take())?;
        let page = request.resolve(session)?;
        let platform = session
            .pages
            .qualified()
            .cloned()
            .ok_or_else(|| RpcError::new(ErrorCode::InvalidState, "G-CEF-01"))?;
        let denied = || RpcError::new(ErrorCode::InvalidState, "browser-page-unavailable");
        let expected = match page.network {
            Network::Direct => "direct",
            Network::Manual { .. } => "proxy",
            Network::Application => "application",
            Network::Reconfigure => return Err(denied()),
        };
        let route = platform.route(&page.network)?;
        if !matches!(route, "direct" | "proxy") || expected != "application" && expected != route {
            return Err(denied());
        }
        let this = &mut session.pages;
        this.workers.retain(|w| !w.handle.is_finished());
        let surface = page.owner.surface;
        let window = page.owner.window;
        if this.workers.len() >= 32
            || this
                .workers
                .iter()
                .any(|w| w.surface == surface || w.window == window && w.tab == request.tab_id)
        {
            return Err(denied());
        }
        check()?;
        if platform.reviewed_launch() {
            let selected = if page.ephemeral {
                Network::Direct
            } else {
                session
                    .settings
                    .profile
                    .identities
                    .iter()
                    .find(|i| i.id == request.owner.identity_id)
                    .ok_or_else(rejected)?
                    .preferences
                    .network
                    .clone()
            };
            if request.settings_revision.is_none() || request.application_route.is_some() {
                return Err(rejected());
            }
            session.consume_review(
                &request.owner.identity_id,
                &request.address,
                window,
                request.review_id,
                &selected,
            )?;
        }
        let this = &mut session.pages;
        let root = match this.root.as_ref().and_then(contexts::Ticket::active) {
            Some(root) => root,
            None => {
                if this.root.as_ref().is_some_and(|ticket| !ticket.available()) {
                    return Err(denied());
                }
                let root = contexts::Root::claim(session.store.data_path(), &page.owner)
                    .map_err(|_| denied())?;
                this.root = Some(root.ticket());
                root
            }
        };
        if !page.ephemeral {
            // A fresh profile's default identity was originally in memory.
            // Persist its ID before associating any engine data with it.
            session.store.save(&session.settings, || Ok(()))?;
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| denied())?;
        let port = listener.local_addr().map_err(|_| denied())?.port();
        let proof = Uuid::new_v4();
        let token = Uuid::new_v4();
        let revoked = Arc::new(AtomicBool::new(false));
        let stop = revoked.clone();
        let verified = Arc::new(AtomicBool::new(false));
        let receipt = verified.clone();
        let handle = thread::Builder::new()
            .name("browser-page".into())
            .spawn(move || {
                channel::serve(
                    listener,
                    (proof, token),
                    page,
                    root,
                    platform,
                    &stop,
                    &receipt,
                )
            })
            .map_err(|_| denied())?;
        this.workers.push(Worker {
            surface,
            window,
            tab: request.tab_id,
            identity: request.owner.identity_id,
            verified,
            revoked,
            handle,
        });
        Ok(json!({"surfaceId":surface.to_string(), "port":port,
            "serverProof":proof.to_string(),"token":token.to_string()}))
    }

    pub(super) fn owns_private(&self, window: Uuid, surface: Uuid) -> bool {
        self.workers.iter().any(|w| {
            w.window == window
                && w.surface == surface
                && w.identity == "private"
                && !w.handle.is_finished()
                && !w.revoked.load(Ordering::Acquire)
        })
    }

    pub(super) fn count(&self, id: &str) -> usize {
        self.workers
            .iter()
            .filter(|w| w.identity == id && !w.handle.is_finished())
            .count()
    }

    pub(super) fn active_downloads(&self, id: &str) -> usize {
        self.downloads
            .get(id)
            .map_or(0, |manager| manager.active_count())
    }

    pub(super) fn sandbox(&self, id: &str) -> &'static str {
        if self.count(id) == 0 {
            return "notRunning";
        }
        if self
            .workers
            .iter()
            .filter(|w| w.identity == id && !w.handle.is_finished())
            .all(|w| w.verified.load(Ordering::Acquire))
        {
            "enabled"
        } else {
            "unknown"
        }
    }

    pub(super) fn last_failure(&self, id: &str) -> Option<&'static str> {
        self.workers
            .iter()
            .rev()
            .find(|w| w.identity == id)
            .filter(|w| w.handle.is_finished() && !w.verified.load(Ordering::Acquire))
            .map(|_| "engine-startup-failed")
    }

    pub(super) fn transport(&self) -> &'static str {
        self.qualified().map_or("unavailable", |p| p.transport())
    }

    pub(super) fn capabilities(&self) -> Value {
        self.qualified()
            .map_or_else(|| capabilities("G-CEF-01"), |p| p.capabilities())
    }

    pub(super) fn revoke_identity(&mut self, id: &str) {
        for worker in self.workers.iter().filter(|w| w.identity == id) {
            worker.revoked.store(true, Ordering::Release);
        }
        for worker in self.workers.extract_if(.., |w| w.identity == id) {
            let _ = worker.handle.join();
        }
    }

    pub(super) fn revoke(&mut self) {
        for worker in &self.workers {
            worker.revoked.store(true, Ordering::Release);
        }
        for worker in self.workers.drain(..) {
            let _ = worker.handle.join();
        }
    }
}

fn capabilities(reason: &str) -> Value {
    let mut value = json!({});
    for id in [
        "nativeDirect",
        "proxy",
        "webRtc",
        "webTransport",
        "devices",
        "sandboxDiagnostic",
        "display",
        "observation",
    ] {
        value[id] = json!({"state":"unknown","reason":reason});
    }
    value
}

impl Drop for Pages {
    fn drop(&mut self) {
        self.revoke();
    }
}
