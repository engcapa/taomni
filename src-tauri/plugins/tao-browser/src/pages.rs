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

#[cfg(any(
    test,
    all(feature = "posix-cef-candidate", unix),
    all(feature = "windows-cef-candidate", windows)
))]
mod bootstrap;
mod channel;
mod connected;
pub(super) mod contexts;
pub(crate) use contexts::directory as transfer_directory;
mod diagnostics;
pub(crate) mod launch;
#[cfg(test)]
mod lifecycle;
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64"),
    feature = "posix-cef-candidate"
))]
mod linux;
#[cfg(all(feature = "posix-cef-candidate", target_os = "macos"))]
mod macos;
pub(crate) mod media;
mod owners;
#[cfg(all(
    feature = "posix-cef-candidate",
    any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(
            target_os = "macos",
            any(target_arch = "x86_64", target_arch = "aarch64")
        )
    )
))]
pub(super) mod posix;
mod relay;
mod temporary;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::handoff_fixture;
#[cfg(all(
    windows,
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(test, feature = "windows-cef-candidate")
))]
pub mod windows;
#[cfg(all(test, not(windows)))]
#[path = "pages/windows/installed/renderer_watch.rs"]
mod windows_renderer_watch;

#[derive(Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Principal {
    window_instance: String,
    surface_id: String,
    host_instance: String,
    identity_id: String,
    generation: String,
    route_revision: u64,
}

#[derive(Clone, Deserialize, PartialEq)]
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
    launch: Option<taomni_browser_routing::launch::Exchange>,
}

struct Admission {
    denials: Option<media::Denials>,
    start: Option<launch::Start>,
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
            let (chosen, url) = if self.address == "about:blank" {
                use taomni_browser_routing::launch::Exchange;
                if !match &self.launch {
                    Some(Exchange::ReviewBrowserLaunch(review)) => review.immediate,
                    Some(Exchange::StartBrowser(grant)) => grant.proposal.review.immediate,
                    None => false,
                } {
                    return Err(rejected());
                }
                (
                    owner.identity_id.clone(),
                    url::Url::parse("about:blank").map_err(|_| rejected())?,
                )
            } else {
                session
                    .settings
                    .resolve_page(&self.address, Some(&owner.identity_id))
                    .map_err(|_| rejected())?
            };
            let entry = session
                .settings
                .profile
                .identities
                .iter()
                .find(|v| v.enabled && v.id == owner.identity_id && v.id == chosen)
                .ok_or_else(rejected)?;
            let network = effective_network(
                session
                    .routes
                    .route_for(&session.settings, &entry.id, &entry.preferences.network),
                self.application_route.as_ref(),
            );
            (id(&chosen)?, network.clone(), url)
        };
        if destination.as_str() != self.address {
            return Err(rejected());
        }
        Ok(Admission {
            denials: (!self.ephemeral).then(|| session.denials.clone()),
            start: None,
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
    #[cfg(any(windows, test))]
    fn verified_tool_process(&self) -> Option<u32> {
        None
    }
    fn current(&self) -> bool;
    // A non-zero exit still fails its receipt. Only a separately proven
    // retirement of this exact process tree may release the data lease.
    fn retirement_verified(&self) -> bool {
        false
    }
    fn sandbox_verified(&self) -> bool {
        false
    }
    fn reserve(&mut self, id: u32, owner: &Owner, destination: &url::Url) -> io::Result<()>;
    fn terminate_and_wait(&mut self) -> io::Result<()>;
}

pub(super) trait Platform: Send + Sync {
    // A signed module can serve settings even when ownership of a previous
    // CEF profile has not been settled. Never issue a page in that state.
    fn profile_blocked(&self) -> bool {
        false
    }
    fn current(&self, generation: Uuid) -> bool;
    fn reviewed_launch(&self) -> bool {
        false
    }
    fn diagnostic_blocked(&self, _network: &Network) -> Option<&'static str> {
        Some("platform-unavailable")
    }
    fn diagnose(
        &self,
        _owner: &Owner,
        _network: &Network,
        _context: &contexts::Context,
        _control: &diagnostics::Control,
    ) -> io::Result<()> {
        Err(io::Error::other("diagnostic-unavailable"))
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
    #[cfg(any(windows, test))]
    root: std::sync::Weak<contexts::Root>,
    surface: Uuid,
    window: Uuid,
    tab: String,
    identity: String,
    route: &'static str,
    verified: Arc<AtomicBool>,
    revoked: Arc<AtomicBool>,
    handle: JoinHandle<io::Result<()>>,
}

pub(super) struct Pages {
    generation: Uuid,
    platform: Option<Arc<dyn Platform>>,
    workers: Vec<Worker>,
    owners: owners::Owners,
    diagnostics: diagnostics::Windows,
    retirements: Arc<channel::Retirements>,
    pub(crate) downloads: crate::downloads::live::Registry,
}

impl Pages {
    pub(super) const SETTLING: &'static str = "browser-engine-settling";

    pub(super) fn identity_blocked(&self, identity: &str) -> Option<&'static str> {
        self.owners.issue(id(identity).ok()?)
    }
    pub(super) fn blocked(generation: Uuid) -> Self {
        Self {
            generation,
            platform: None,
            workers: Vec::new(),
            owners: Default::default(),
            diagnostics: Default::default(),
            retirements: Default::default(),
            downloads: Default::default(),
        }
    }

    pub(super) fn bind(&mut self, platform: Arc<dyn Platform>) -> io::Result<()> {
        if !platform.current(self.generation) || self.platform.is_some() || !self.owners.idle() {
            return Err(io::Error::other("browser-stale-platform"));
        }
        self.platform = Some(platform);
        Ok(())
    }

    fn qualified(&self) -> Option<&Arc<dyn Platform>> {
        self.platform.as_ref().filter(|p| {
            p.current(self.generation) && !p.profile_blocked() && self.owners.available()
        })
    }

    pub(super) fn retirements(&self) -> Value {
        self.retirements.snapshot()
    }

    pub(super) fn blocked_reason(&self) -> Option<&'static str> {
        if self
            .platform
            .as_ref()
            .is_none_or(|p| !p.current(self.generation))
        {
            return Some("G-CEF-01");
        }
        if self.platform.as_ref().is_some_and(|p| p.profile_blocked()) {
            return Some("browser-profile-quarantined");
        }
        self.owners.blocked()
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
        session.observe_application(request.app_snapshot.clone())?;
        let mut page = request.resolve(session)?;
        if let Some(reason) = session.pages.owners.issue(page.owner.identity) {
            let waiting = reason == "browser-profile-retiring"
                && matches!(
                    request.launch.as_ref(),
                    Some(taomni_browser_routing::launch::Exchange::ReviewBrowserLaunch(_))
                );
            return Err(RpcError::new(
                ErrorCode::InvalidState,
                if waiting { Self::SETTLING } else { reason },
            ));
        }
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
            if let Some(proposal) = launch::exchange(session, &mut request, &mut page, &selected)? {
                return serde_json::to_value(proposal).map_err(|_| rejected());
            }
            if let Some(start) = &page.start
                && start.mode == taomni_browser_routing::launch::Mode::Diagnostic
            {
                if session.local.repair_required
                    || start.relay.is_some()
                    || start.expected.is_some()
                {
                    return Err(denied());
                }
                let this = &mut session.pages;
                return this
                    .diagnostics
                    .begin(diagnostics::Startup {
                        store: &session.store,
                        owners: &mut this.owners,
                        platform,
                        selected: request.owner.identity_id,
                        requested: &page.owner,
                        route: page.network,
                        launch: start.launch,
                    })
                    .map_err(|_| denied());
            }
            session.consume_review(
                &request.owner.identity_id,
                &request.address,
                window,
                request.review_id,
                &selected,
            )?;
        } else if request.launch.is_some()
            || request
                .app_snapshot
                .as_ref()
                .is_some_and(|s| s.authenticated)
        {
            return Err(denied());
        }
        let this = &mut session.pages;
        let root = this
            .owners
            .acquire(
                &session.store,
                &session.settings.profile.default_id,
                &page.owner,
                page.ephemeral,
            )
            .map_err(|_| denied())?;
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
        let retirements = this.retirements.clone();
        let downloads = (!page.ephemeral && platform.reviewed_launch()).then(|| {
            this.downloads
                .attach(session.store.data_path(), &page.owner)
        });
        let recovery = downloads
            .as_ref()
            .map(|_| session.recovery.attach(&page.owner, &page.destination));
        #[cfg(any(windows, test))]
        let focus_root = Arc::downgrade(&root);
        let handle = thread::Builder::new()
            .name("browser-page".into())
            .spawn(move || {
                channel::serve(
                    listener,
                    (proof, token),
                    downloads,
                    recovery,
                    page,
                    root,
                    platform,
                    &stop,
                    &receipt,
                    &retirements,
                )
            })
            .map_err(|_| denied())?;
        this.workers.push(Worker {
            #[cfg(any(windows, test))]
            root: focus_root,
            surface,
            window,
            tab: request.tab_id,
            identity: request.owner.identity_id,
            route,
            verified,
            revoked,
            handle,
        });
        Ok(json!({"surfaceId":surface.to_string(), "port":port,
            "serverProof":proof.to_string(),"token":token.to_string()}))
    }

    #[cfg(any(windows, test))]
    pub(super) fn take_tool_window(
        &self,
        window: Uuid,
        surface: Uuid,
        document: u32,
        request: u32,
    ) -> Option<(u32, u64)> {
        let worker = self.workers.iter().find(|worker| {
            worker.window == window
                && worker.surface == surface
                && !worker.handle.is_finished()
                && !worker.revoked.load(Ordering::Acquire)
                && worker.verified.load(Ordering::Acquire)
        })?;
        let root = worker.root.upgrade()?;
        if !root.available() || !self.qualified()?.reviewed_launch() {
            return None;
        }
        root.pool
            .take_tool_window(window, surface, document, request)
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
        self.downloads.active_count(id)
    }

    // Only a live worker with an admission receipt can report a route.
    // A second pending surface must not inherit another surface's receipt.
    pub(super) fn actual_route(&self, id: &str) -> &'static str {
        let mut running = self
            .workers
            .iter()
            .filter(|worker| worker.identity == id && !worker.handle.is_finished());
        let Some(first) = running.next() else {
            return "notRunning";
        };
        if first.revoked.load(Ordering::Acquire)
            || !first.verified.load(Ordering::Acquire)
            || running.any(|worker| {
                worker.route != first.route
                    || worker.revoked.load(Ordering::Acquire)
                    || !worker.verified.load(Ordering::Acquire)
            })
        {
            return "unknown";
        }
        first.route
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

    pub(super) fn diagnostics(&self, data: &std::path::Path) -> Value {
        json!({"windows":self.diagnostics.state(),"pendingCleanup":temporary::retry(data,false).unwrap_or(1)})
    }

    pub(super) fn stop_diagnostic(&mut self, id: Uuid) -> io::Result<()> {
        self.diagnostics.stop(id)
    }

    pub(super) fn cleanup(&mut self, data: &std::path::Path) -> io::Result<()> {
        temporary::retry(data, true).and_then(|n| {
            if n == 0 {
                Ok(())
            } else {
                Err(io::Error::other("browser-cleanup-pending"))
            }
        })
    }

    pub(super) fn diagnostic_reason(&self, network: &Network) -> Option<&'static str> {
        self.qualified()
            .map_or(Some("G-CEF-01"), |p| p.diagnostic_blocked(network))
    }

    pub(super) fn revoke_identity(&mut self, id: &str) {
        self.diagnostics.revoke(Some(id));
        for worker in self.workers.iter().filter(|w| w.identity == id) {
            worker.revoked.store(true, Ordering::Release);
        }
        for worker in self.workers.extract_if(.., |w| w.identity == id) {
            let _ = worker.handle.join();
        }
    }

    pub(super) fn revoke(&mut self) {
        self.diagnostics.revoke(None);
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
