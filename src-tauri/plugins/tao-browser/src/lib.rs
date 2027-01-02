//! Official control host. No CEF binary, engine permission or egress in
//! provisional builds. Only the SDK can establish profile ownership.
pub mod browsing;
pub mod downloads;
pub mod egress;
mod links;
mod local_policy;
mod network_status;
mod pages;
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
pub use pages::posix::serve_installed;
#[cfg(all(
    windows,
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(test, feature = "windows-cef-candidate")
))]
pub use pages::windows;
mod profile;
mod recovery;
pub mod runtime;
pub mod session;
mod store;
#[cfg(test)]
mod tests;

use profile::{Edit, Settings};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io,
    sync::{Arc, Mutex},
    time::Duration,
};
use store::Store;
use taomni_plugin_api::{ErrorCode, RpcError};
use taomni_plugin_sdk::{HostConfig, Operation, PluginHandler};
use uuid::Uuid;

const METHODS: [&str; 6] = [
    "browser/state",
    "browser/edit",
    "browser/resolve",
    "browser/openPage",
    "links/open",
    "links/claim",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    host_instance: String,
    revision: u64,
    identity_id: String,
    edit: Edit,
    review: Option<network_status::Review>,
    app_snapshot: Option<network_status::Application>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Resolve {
    host_instance: String,
    revision: u64,
    identity_id: Option<String>,
    #[serde(default)]
    ephemeral: bool,
    input: String,
    app_snapshot: Option<network_status::Application>,
    window_instance: Option<Uuid>,
    active_surface: Option<Uuid>,
    #[serde(default)]
    application_route: Option<taomni_browser_routing::portable::Network>,
}

struct Session {
    host_instance: String,
    revision: u64,
    settings: Settings,
    store: Store,
    local: local_policy::Local,
    denials: pages::media::Denials,
    routes: network_status::Routes,
    launches: pages::launch::Book,
    inbox: links::Inbox,
    pages: pages::Pages,
    recovery: recovery::Recovery,
}
impl Session {
    #[cfg(test)]
    fn open(root: &std::path::Path) -> io::Result<Self> {
        Self::leased(root, Uuid::new_v4())
    }
    fn leased(root: &std::path::Path, generation: Uuid) -> io::Result<Self> {
        let (store, mut settings) = Store::open(root)?;
        Ok(Self {
            recovery: recovery::Recovery::open(&store, &settings, generation),
            local: local_policy::Local::read(&store, &mut settings, generation),
            denials: pages::media::Denials::open(&store),
            routes: network_status::Routes::default(),
            launches: Default::default(),
            store,
            inbox: links::Inbox::default(),
            pages: pages::Pages::blocked(generation),
            settings,
            host_instance: Uuid::new_v4().to_string(),
            revision: 0,
        })
    }
    fn current(&self, instance: &str, revision: u64) -> Result<(), RpcError> {
        if instance != self.host_instance || revision != self.revision {
            return Err(RpcError::new(ErrorCode::InvalidState, "browser-stale"));
        }
        Ok(())
    }
    fn state(&self) -> Value {
        let reason = self.pages.blocked_reason();
        let mut settings = json!(self.settings);
        if !self.settings.bindings.is_empty() {
            settings["bindings"] = json!(self.settings.bindings);
        }
        json!({"hostInstance": self.host_instance, "revision":self.revision,
            "networkStatus": self.network_status(),
            "version":env!("CARGO_PKG_VERSION"),"settings":settings,
            "engine":if reason.is_none() {"ready"} else {"blocked"},
            "reason":reason,"agent":false})
    }
    fn handle(
        &mut self,
        method: &str,
        params: Value,
        check: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<Value, RpcError> {
        let invalid = |_| RpcError::from_code(ErrorCode::InvalidParams);
        let reject = |reason| RpcError::new(ErrorCode::InvalidParams, reason);
        match method {
            "browser/state" => {
                if !params.is_null() {
                    let query: network_status::Query =
                        serde_json::from_value(params).map_err(invalid)?;
                    self.observe_application(query.app_snapshot)?;
                }
                Ok(self.state())
            }
            // Reserved for Core. Generic module dispatch cannot call
            // browser/openPage, and the public window endpoint parses
            // only its own typed launch, cancellation and download requests.
            #[cfg(any(windows, test))]
            "browser/openPage" if params["intent"] == "focusDevTools" => {
                #[derive(serde::Deserialize)]
                #[serde(rename_all = "camelCase", deny_unknown_fields)]
                struct Target {
                    #[serde(rename = "intent")]
                    _intent: String,
                    window_instance: Uuid,
                    surface_id: Uuid,
                    document: u32,
                    request: u32,
                }
                let target: Target = serde_json::from_value(params).map_err(invalid)?;
                check()?;
                let (pid, window) = self
                    .pages
                    .take_tool_window(
                        target.window_instance,
                        target.surface_id,
                        target.document,
                        target.request,
                    )
                    .ok_or_else(|| reject("browser-stale-tool"))?;
                Ok(json!({"pid":pid,"window":window}))
            }
            "browser/openPage" if params["intent"] == "suspendRoutes" => {
                check()?;
                self.suspend_routes(params)?;
                Ok(json!({"retired":true}))
            }
            "browser/openPage" if params == json!({"intent":"retireVault"}) => {
                check()?;
                self.launches.clear();
                self.inbox = Default::default();
                self.routes = Default::default();
                self.host_instance = Uuid::new_v4().to_string();
                self.pages.revoke();
                Ok(json!({"retired":true}))
            }
            "browser/openPage" if params.get("intent").is_some() => {
                use downloads::live::Service;
                let request: Service = serde_json::from_value(params).map_err(invalid)?;
                let (host, identity) = request.owner();
                if !self.pages.ready()
                    || host.to_string() != self.host_instance
                    || !self
                        .settings
                        .profile
                        .identities
                        .iter()
                        .any(|item| item.id == identity.to_string() && item.enabled)
                {
                    return Err(reject("download-owner"));
                }
                check()?;
                let downloads = &self.pages.downloads;
                match request {
                    Service::DownloadControl(op) => downloads.control(op),
                    Service::PublishDownload(op) => downloads.publish(op),
                }
                .map_err(reject)?;
                Ok(json!({"acknowledged":true}))
            }
            "browser/openPage" => pages::Pages::open(
                self,
                serde_json::from_value(params).map_err(invalid)?,
                check,
            ),
            "links/open" => {
                check()?;
                let mut params = params;
                let snapshot = params
                    .as_object_mut()
                    .and_then(|v| v.remove("appSnapshot"))
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(invalid)?;
                self.observe_application(snapshot)?;
                self.inbox
                    .open(params, &self.settings, self.revision, |id| {
                        let Some(identity) = self
                            .settings
                            .profile
                            .identities
                            .iter()
                            .find(|i| i.id == id && i.enabled)
                        else {
                            return false;
                        };
                        let selected = &identity.preferences.network;
                        let target = self.routes.route_for(&self.settings, id, selected);
                        self.pages.ready()
                            && self.pages.identity_blocked(id).is_none()
                            && self.pages.route(target).is_ok_and(|v| v != "blocked")
                            && local_policy::Risk::for_network(target).is_some_and(|risk| {
                                self.local.accepted(
                                    id,
                                    risk,
                                    &self.routes.binding_for(&self.settings, id, selected),
                                )
                            })
                    })
                    .map_err(reject)
            }
            "links/claim" => {
                check()?;
                self.inbox.claim(params, self.revision).map_err(reject)
            }
            "browser/edit" => {
                let change: Change = serde_json::from_value(params).map_err(invalid)?;
                self.edit(change, check)
            }
            "browser/resolve" => {
                let r: Resolve = serde_json::from_value(params).map_err(invalid)?;
                self.current(&r.host_instance, r.revision)?;
                self.observe_application(r.app_snapshot)?;
                let (id, url) = if r.ephemeral {
                    if r.identity_id.is_some() {
                        return Err(reject("invalid-private-context"));
                    }
                    let (_, url) = Settings::default()
                        .resolve(&r.input, None, None)
                        .map_err(reject)?;
                    ("private".to_string(), url)
                } else {
                    self.settings
                        .resolve_page(&r.input, r.identity_id.as_deref())
                        .map_err(reject)?
                };
                let network = if r.ephemeral {
                    &taomni_browser_routing::portable::Network::Direct
                } else {
                    &self
                        .settings
                        .profile
                        .identities
                        .iter()
                        .find(|item| item.id == id && item.enabled)
                        .ok_or_else(|| reject("unknown-identity"))?
                        .preferences
                        .network
                };
                let network = network.clone();
                let effective = self.routes.route_for(&self.settings, &id, &network);
                let issue = self.pages.identity_blocked(&id);
                let route = if issue.is_some() {
                    "blocked"
                } else {
                    self.pages.route(pages::effective_network(
                        effective,
                        r.application_route.as_ref(),
                    ))?
                };
                check()?;
                let private_active = r.ephemeral
                    && r.window_instance
                        .zip(r.active_surface)
                        .is_some_and(|(window, surface)| self.pages.owns_private(window, surface));
                let review = if route == "blocked" || private_active {
                    None
                } else {
                    self.preview_review(&id, url.as_str(), r.window_instance, &network)?
                };
                Ok(
                    json!({"identityId":id,"address":url.as_str(),"origin":url.origin().ascii_serialization(),
                    "routeRevision":self.routes.revision(&id),"review":review,
                    "effective":route,"reason":(route == "blocked").then_some(issue.unwrap_or("G-CEF-01"))}),
                )
            }
            _ => Err(RpcError::from_code(ErrorCode::MethodNotFound)),
        }
    }
}
struct Handler(Mutex<Session>);
impl PluginHandler for Handler {
    fn invoke(
        &self,
        operation: &Operation,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        let params = params.unwrap_or(Value::Null);
        let mut policy = None;
        let mut invoke = |request| {
            let mut session = self
                .0
                .lock()
                .map_err(|_| RpcError::from_code(ErrorCode::InvalidState))?;
            operation.check_current()?;
            let binding = (session.revision, session.local.revision());
            if policy
                .replace(binding)
                .is_some_and(|previous| previous != binding)
            {
                return Err(local_policy::stale());
            }
            session.handle(method, request, || operation.check_current())
        };
        if method != "browser/openPage"
            || params.pointer("/launch/phase").and_then(Value::as_str)
                != Some("reviewBrowserLaunch")
        {
            return invoke(params);
        }
        // A review has no one-use ticket yet. Release the session lock so
        // that close, cancellation, route edits and owner changes can win.
        // Replay neither a granted launch nor a failed or stale operation.
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        loop {
            let result = invoke(params.clone());
            if !result
                .as_ref()
                .is_err_and(|e| e.message == pages::Pages::SETTLING)
                || std::time::Instant::now() >= deadline
            {
                return result;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
    }
}
pub fn serve_stdio() -> io::Result<()> {
    serve_with(None)
}

fn serve_with(platform: Option<Arc<dyn pages::Platform>>) -> io::Result<()> {
    serve_factory(false, |_, _| Ok(platform))
}

fn serve_factory(
    network: bool,
    platform: impl FnOnce(Uuid, &std::path::Path) -> io::Result<Option<Arc<dyn pages::Platform>>>,
) -> io::Result<()> {
    taomni_plugin_sdk::serve_stdio_with(
        HostConfig {
            plugin_id: "taomni-plugin-tao-browser".into(),
            plugin_version: env!("CARGO_PKG_VERSION").into(),
            commands: METHODS.into_iter().map(String::from).collect(),
            permissions: if network {
                ["fs.dataDir".into(), "network.egress".into()].into()
            } else {
                ["fs.dataDir".into()].into()
            },
            required_services: Default::default(),
            optional_services: Default::default(),
            operation_timeout: Duration::from_secs(10),
            snapshot_timeout: Duration::from_secs(30),
        },
        |storage| {
            let lease = storage.ok_or_else(|| io::Error::other("browser-profile-required"))?;
            let generation =
                Uuid::parse_str(lease.context().generation.as_str()).map_err(io::Error::other)?;
            let mut session = Session::leased(lease.root().path(), generation)?;
            if let Some(platform) = platform(generation, lease.root().path())? {
                session.pages.bind(platform)?;
            }
            Ok(Arc::new(Handler(Mutex::new(session))))
        },
    )
}
