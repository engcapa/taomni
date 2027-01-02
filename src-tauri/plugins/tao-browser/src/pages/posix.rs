//! Shared installed host. Neither display probing nor route resolution
//! grants the right to navigate. The OS owner releases that barrier.
#[cfg(target_os = "linux")]
use super::linux as system;
#[cfg(target_os = "macos")]
use super::macos as system;
use super::{EngineLease, Platform, contexts::Context, diagnostics::Control, owners};
use crate::{runtime::Owner, session::driver::Driver};
use serde_json::{Value, json};
use std::{io, path::Path, sync::Arc};
use taomni_browser_routing::{portable::Network, portable::ProxyKind, proxy_endpoint::Endpoint};
use taomni_plugin_api::{ErrorCode, RpcError};
use uuid::Uuid;
pub(super) mod inventory;
mod observation;
mod supervisor;

fn failed() -> io::Error {
    io::Error::other("browser-installed-runtime")
}

struct Installed {
    quarantined: bool,
    restricted: bool,
    comparison: bool,
    generation: Uuid,
    data: std::path::PathBuf,
    inventory: Arc<inventory::Inventory>,
    display: Result<system::Display, &'static str>,
}

impl Installed {
    fn locate(root: &Path, generation: Uuid, pin: &str) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let qa = root.ends_with("com.taomni.app.qa");
        let installed = cfg!(feature = "posix-cef-release") && root.ends_with("com.taomni.app");
        let control = cfg!(feature = "posix-cef-relay-control");
        if generation.is_nil()
            || !(qa || installed)
            || control
                && (!qa
                    || cfg!(feature = "posix-cef-release")
                    || option_env!("TAOMNI_CEF_COMPARISON_CONTROLS").is_some())
        {
            return Err(failed());
        }
        let base = root.join("plugins/tao-browser");
        let install = base.join("versions").join(env!("CARGO_PKG_VERSION"));
        if std::env::current_exe()?.canonicalize()? != install.join("taomni-plugin-tao-browser") {
            return Err(failed());
        }
        let inventory = Arc::new(inventory::Inventory::load(&install, pin)?);
        let data = base.join("data");
        // The executable and signed inventory above must always validate.
        // A profile recovery failure blocks CEF, not the settings host.
        let quarantined = inventory::recover(&data)
            .and_then(|()| owners::recover(&data, inventory::recover))
            .is_err();
        let comparison = super::bootstrap::restricted_control(&data)?;
        Ok(Self {
            quarantined,
            comparison: comparison || control,
            restricted: comparison || control,
            generation,
            data,
            inventory,
            display: system::Display::probe(),
        })
    }

    fn available(&self) -> Option<&'static str> {
        if self.quarantined {
            return Some("browser-profile-quarantined");
        }
        self.display
            .as_ref()
            .err()
            .copied()
            .or_else(system::unavailable)
    }
}

pub fn serve_installed() -> io::Result<()> {
    // Production indexes authenticate the final signed, flattened app. The
    // Core binds this hash to the verified archive on every launch/restart.
    // QA builds retain their independent compile-time comparison pin.
    #[cfg(feature = "posix-cef-release")]
    let pin = std::env::var("TAOMNI_SIGNED_BROWSER_INDEX_SHA256").map_err(|_| failed())?;
    #[cfg(not(feature = "posix-cef-release"))]
    let pin = option_env!("TAOMNI_CEF_RUNTIME_SHA256")
        .ok_or_else(failed)?
        .to_owned();
    crate::serve_factory(true, move |generation, root| {
        let host = Installed::locate(root, generation, &pin)?;
        Ok(Some(Arc::new(host)))
    })
}

impl Platform for Installed {
    fn profile_blocked(&self) -> bool {
        self.quarantined
    }
    fn reviewed_launch(&self) -> bool {
        true
    }
    fn current(&self, generation: Uuid) -> bool {
        self.generation == generation
    }
    fn transport(&self) -> &'static str {
        if self.available().is_some() {
            "unavailable"
        } else if self.restricted {
            "restrictedFixture"
        } else {
            "chromeDefault"
        }
    }
    fn capabilities(&self) -> Value {
        let mut caps = super::capabilities("awaiting-engine-receipts");
        match &self.display {
            Ok(display) => caps["display"] = json!({"state":"available","reason":display.name()}),
            Err(reason) => caps["display"] = json!({"state":"unsupported","reason":reason}),
        }
        if self.restricted {
            for key in ["nativeDirect", "webRtc", "webTransport"] {
                caps[key] = json!({"state":"unsupported","reason":"requires-packet-filter"});
            }
        }
        if let Some(reason) = self.available() {
            for key in [
                "nativeDirect",
                "proxy",
                "webRtc",
                "webTransport",
                "observation",
            ] {
                caps[key] = json!({"state":"unsupported","reason":reason});
            }
        }
        if let Some(reason) = self
            .available()
            .or_else(system::diagnostic_blocked)
            .or(self.comparison.then_some("restricted-comparison"))
        {
            caps["sandboxDiagnostic"] = json!({"state":"unsupported","reason":reason});
        } else {
            caps["sandboxDiagnostic"] =
                json!({"state":"available","reason":"requires-confirmation"});
        }
        caps
    }
    fn route(&self, network: &Network) -> Result<&'static str, RpcError> {
        let reject = |text| RpcError::new(ErrorCode::InvalidState, text);
        if let Some(reason) = self.available() {
            return Err(reject(reason));
        }
        match network {
            Network::Direct => Ok("direct"),
            Network::Manual { kind, host, port } => {
                let scheme = match kind {
                    ProxyKind::Http => "http",
                    ProxyKind::Socks5 => "socks5",
                };
                Endpoint::parse(scheme, host, *port).map_err(reject)?;
                Ok("proxy")
            }
            _ => Err(reject("browser-route-unavailable")),
        }
    }
    fn diagnostic_blocked(&self, network: &Network) -> Option<&'static str> {
        self.available()
            .or_else(system::diagnostic_blocked)
            .or(self.comparison.then_some("restricted-comparison"))
            .or_else(|| self.route(network).is_err().then_some("route-unavailable"))
    }

    fn start(
        &self,
        owner: &Owner,
        destination: &url::Url,
        network: &Network,
        context: &Context,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)> {
        if !self.current(owner.generation)
            || self.route(network).is_err()
            || crate::profile::page_web(destination.as_str()).is_err()
        {
            return Err(failed());
        }
        supervisor::normal(self, owner, context, network, destination)
    }
    fn diagnose(
        &self,
        owner: &Owner,
        network: &Network,
        context: &Context,
        control: &Control,
    ) -> io::Result<()> {
        if !self.current(owner.generation) || self.diagnostic_blocked(network).is_some() {
            return Err(failed());
        }
        supervisor::diagnose(self, owner, context, network, control)
    }
}
