//! Official control host. No CEF binary, engine permission or egress in
//! provisional builds. Only the SDK can establish profile ownership.
pub mod browsing;
pub mod downloads;
pub mod egress;
mod links;
mod pages;
#[cfg(all(unix, feature = "posix-cef-release"))]
pub use pages::posix;
#[cfg(all(
    windows,
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(test, feature = "windows-cef-candidate")
))]
pub use pages::windows;
mod profile;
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
    #[serde(default)]
    application_route: Option<taomni_browser_routing::portable::Network>,
}

struct Session {
    host_instance: String,
    revision: u64,
    settings: Settings,
    store: Store,
    inbox: links::Inbox,
    pages: pages::Pages,
}
impl Session {
    #[cfg(test)]
    fn open(root: &std::path::Path) -> io::Result<Self> {
        Self::leased(root, Uuid::new_v4())
    }
    fn leased(root: &std::path::Path, generation: Uuid) -> io::Result<Self> {
        let (store, settings) = Store::open(root)?;
        Ok(Self {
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
        let ready = self.pages.ready();
        json!({"hostInstance": self.host_instance, "revision":self.revision,
            "version":env!("CARGO_PKG_VERSION"),"settings":self.settings,
            "engine":if ready {"ready"} else {"blocked"},
            "reason":if ready {None} else {Some("G-CEF-01")},"agent":false})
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
            "browser/state" if params.is_null() || params == json!({}) => Ok(self.state()),
            "browser/openPage" => pages::Pages::open(
                self,
                serde_json::from_value(params).map_err(invalid)?,
                check,
            ),
            "links/open" => {
                check()?;
                self.inbox
                    .open(params, &self.settings, self.revision)
                    .map_err(reject)
            }
            "links/claim" => {
                check()?;
                self.inbox.claim(params, self.revision).map_err(reject)
            }
            "browser/edit" => {
                let change: Change = serde_json::from_value(params).map_err(invalid)?;
                self.current(&change.host_instance, change.revision)?;
                let mut next = self.settings.clone();
                next.edit(&change.identity_id, change.edit)
                    .map_err(reject)?;
                self.store.save(&next, check)?;
                self.pages.revoke();
                self.settings = next;
                self.revision += 1;
                Ok(self.state())
            }
            "browser/resolve" => {
                let r: Resolve = serde_json::from_value(params).map_err(invalid)?;
                self.current(&r.host_instance, r.revision)?;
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
                let route = self.pages.route(pages::effective_network(
                    network,
                    r.application_route.as_ref(),
                ))?;
                check()?;
                Ok(
                    json!({"identityId":id,"address":url.as_str(),"origin":url.origin().ascii_serialization(),
                    "effective":route,"reason":(route == "blocked").then_some("G-CEF-01")}),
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
        let mut session = self
            .0
            .lock()
            .map_err(|_| RpcError::from_code(ErrorCode::InvalidState))?;
        operation.check_current()?;
        session.handle(method, params.unwrap_or(Value::Null), || {
            operation.check_current()
        })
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
