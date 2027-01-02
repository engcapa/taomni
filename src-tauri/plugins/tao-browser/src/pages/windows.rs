//! Windows x64 candidate. The default binary has no provider. Only the native
//! installation and policy owner may supply an authenticated bootstrap. There
//! is no environment, CLI, manifest or WebView selector for this entry.
use super::{EngineLease, Platform};
use crate::{
    egress::{self, AppPolicy, Egress},
    runtime::Owner,
    session::driver::Driver,
};
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::Instant,
};
use taomni_browser_routing::{portable::Network, proxy_challenge::RELAY_REALM_PREFIX};
use taomni_egress_forwarder::Route;
use taomni_plugin_api::{ErrorCode, RpcError};
use url::Url;
use uuid::Uuid;
mod installed;
mod job;
mod observation;
pub use installed::serve_installed;
#[cfg(feature = "windows-cef-candidate")]
pub(crate) use installed::tls_document;
pub use job::{Channels, Job};

#[track_caller]
fn failed() -> io::Error {
    observation::failure(std::panic::Location::caller().line());
    #[cfg(test)]
    return io::Error::other(format!(
        "windows-browser-admission at {}",
        std::panic::Location::caller()
    ));
    #[cfg(not(test))]
    io::Error::other("windows-browser-admission")
}

/// The caller holds the signed installation, route snapshot, profile and
/// platform approval. Invalidating any of them must invalidate this owner.
pub trait Supervisor: Send + Sync {
    fn profile_blocked(&self) -> bool {
        false
    }
    fn current(&self, generation: Uuid) -> bool;
    fn reviewed_launch(&self) -> bool {
        false
    }
    // Test supervisors and the legacy workbench never opt in. The installed
    // host must independently qualify and monitor a diagnostic process tree.
    fn diagnostic_blocked(&self) -> Option<&'static str> {
        Some("appcontainer-bootstrap-required")
    }
    fn diagnose(&self, _request: Diagnostic<'_>) -> io::Result<()> {
        Err(failed())
    }
    fn native_network(&self) -> bool {
        false
    }
    fn datagrams(&self) -> bool {
        false
    }
    fn application(&self) -> AppPolicy<'_>;
    fn permits(&self, _network: &Network) -> bool {
        true
    }
    fn egress(&self, route: &Route<'_>, _destination: &Url) -> io::Result<Egress> {
        Egress::start(route).map_err(|_| failed())
    }
    /// Only return after admission of the pinned 158 browser, D3D11 GPU,
    /// storage and isolated standard AppContainer network process. Leave
    /// the browser waiting for the final G reply. No URL travels on argv.
    fn launch(&self, job: &mut Job, request: Launch<'_>) -> io::Result<Attached>;
}

pub(super) fn launch_paths(
    context: &super::contexts::Context,
) -> io::Result<(std::path::PathBuf, Option<std::path::PathBuf>)> {
    Ok((
        job::local_name(context.root())?,
        context.cache().map(job::local_name).transpose()?,
    ))
}

pub struct Launch<'a> {
    pub owner: &'a Owner,
    pub initial: &'a Url,
    pub root_cache: &'a Path,
    pub identity_cache: Option<&'a Path>,
    pub relay_port: Option<u16>,
    context: &'a super::contexts::Context,
    network: &'a Network,
}

/// Constructed only after the Core has redeemed its one-time proposal.
/// It cannot describe a page, a persistent cache or a proxy credential.
pub struct Diagnostic<'a> {
    owner: &'a Owner,
    network: &'a Network,
    context: &'a super::contexts::Context,
    control: &'a super::diagnostics::Control,
}

pub struct Attached {
    pub channels: Channels,
    pub observer: Box<dyn Observer>,
}

/// A live observer is necessary even after Windows accepted the PID. A GPU
/// restart, replaced token or failed policy check permanently ends the lease.
pub trait Observer: Send {
    fn admitted(&self, browser_pid: u32) -> bool;
    fn reserve(&mut self, id: u32, owner: &Owner, destination: &Url) -> io::Result<()>;
    fn verify_exit(&mut self, exit_code: u32) -> io::Result<()>;
}

struct Windows(Arc<dyn Supervisor>);

struct Lease {
    job: Arc<Job>,
    pid: u32,
    control: File,
    observer: Box<dyn Observer>,
    egress: Option<Egress>,
}

impl EngineLease for Lease {
    fn verified_tool_process(&self) -> Option<u32> {
        self.current().then_some(self.pid)
    }
    fn sandbox_verified(&self) -> bool {
        self.current()
    }
    fn current(&self) -> bool {
        self.job.pid() == Some(self.pid) && self.observer.admitted(self.pid)
    }
    fn reserve(&mut self, id: u32, owner: &Owner, destination: &Url) -> io::Result<()> {
        if !self.current() || id < 2 {
            return Err(failed());
        }
        self.observer.reserve(id, owner, destination)?;
        self.current().then_some(()).ok_or_else(failed)
    }
    fn terminate_and_wait(&mut self) -> io::Result<()> {
        self.job.finish()?;
        self.observer.verify_exit(self.job.exit_code()?)?;
        if matches!(&self.egress, Some(Egress::Relay(proxy)) if proxy.denied_origin()) {
            return Err(io::Error::other("browser-unexpected-egress"));
        }
        Ok(())
    }
}

fn approve(control: &mut impl Write, egress: &Egress) -> io::Result<()> {
    let Egress::Relay(proxy) = egress else {
        return control.write_all(b"G");
    };
    approve_token(control, &proxy.token())
}

fn approve_token(
    control: &mut impl Write,
    token: &taomni_egress_forwarder::ProxyToken,
) -> io::Result<()> {
    let realm = token
        .realm
        .strip_prefix(RELAY_REALM_PREFIX)
        .ok_or_else(failed)?;
    let mut packet = [0u8; 97];
    packet[0] = b'G';
    let result = (|| {
        for (target, field) in packet[1..].chunks_exact_mut(32).zip([
            realm,
            token.username.as_str(),
            token.password.as_str(),
        ]) {
            if field.len() != 32
                || !field
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(failed());
            }
            target.copy_from_slice(field.as_bytes());
        }
        // The GPU decision and relay data are one control message. Never
        // write an ambiguous suffix to a partially closed approval pipe.
        if control.write(&packet)? != packet.len() {
            return Err(failed());
        }
        Ok(())
    })();
    use zeroize::Zeroize;
    packet.zeroize();
    result
}

impl Platform for Windows {
    fn profile_blocked(&self) -> bool {
        self.0.profile_blocked()
    }
    fn reviewed_launch(&self) -> bool {
        self.0.reviewed_launch()
    }
    fn transport(&self) -> &'static str {
        if self.0.native_network() {
            "chromeDefault"
        } else {
            "restrictedFixture"
        }
    }
    fn capabilities(&self) -> serde_json::Value {
        let mut caps = super::capabilities("awaiting-engine-receipts");
        // The signed desktop uses the standard AppContainer. It never
        // requires a list of lab endpoints or a comparison WFP provider.
        // Availability still needs independent traffic evidence.
        if !self.0.native_network() {
            for name in ["nativeDirect", "webRtc", "webTransport"] {
                caps[name] =
                    serde_json::json!({"state":"unsupported","reason":"requires-packet-filter"});
            }
        } else if !self.0.datagrams() {
            for name in ["webRtc", "webTransport"] {
                caps[name] = serde_json::json!({"state":"unsupported","reason":"requires-registered-peer-and-wfp"});
            }
        }
        caps["sandboxDiagnostic"] = match self.0.diagnostic_blocked() {
            Some(reason) => serde_json::json!({"state":"unsupported","reason":reason}),
            None => serde_json::json!({"state":"available","reason":"requires-confirmation"}),
        };
        caps
    }
    fn diagnostic_blocked(&self, network: &Network) -> Option<&'static str> {
        self.0
            .diagnostic_blocked()
            .or_else(|| self.route(network).is_err().then_some("route-unavailable"))
    }

    fn diagnose(
        &self,
        owner: &Owner,
        network: &Network,
        context: &super::contexts::Context,
        control: &super::diagnostics::Control,
    ) -> io::Result<()> {
        if !self.current(owner.generation)
            || self.diagnostic_blocked(network).is_some()
            || !context.admits(owner, true)
            || context.relay.is_some()
            || !control.current()
        {
            return Err(failed());
        }
        self.0.diagnose(Diagnostic {
            owner,
            network,
            context,
            control,
        })
    }
    fn current(&self, generation: Uuid) -> bool {
        !generation.is_nil() && self.0.current(generation)
    }

    fn route(&self, network: &Network) -> Result<&'static str, RpcError> {
        if !self.0.permits(network) {
            return Err(RpcError::from_code(ErrorCode::PermissionDenied));
        }
        match egress::resolve(network, || self.0.application()) {
            Ok(Route::Direct) => Ok("direct"),
            Ok(Route::Proxy { .. }) => Ok("proxy"),
            Err(reason) => Err(RpcError::new(ErrorCode::InvalidState, reason)),
        }
    }

    fn start(
        &self,
        owner: &Owner,
        destination: &Url,
        network: &Network,
        context: &super::contexts::Context,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)> {
        let root_cache = context.root();
        let identity_cache = context.cache();
        if !self.0.permits(network)
            || !self.current(owner.generation)
            || crate::profile::page_web(destination.as_str()).is_err()
            || !root_cache.is_absolute()
            || identity_cache
                .is_some_and(|cache| cache != root_cache.join(owner.identity.to_string()))
        {
            return Err(failed());
        }
        let (root_cache, identity_cache) = launch_paths(context)?;
        let route = egress::resolve(network, || self.0.application()).map_err(|_| failed())?;
        let native = self.0.native_network() && crate::profile::ordinary_page(destination);
        // A fixed native proxy is not a Direct egress. Both native route
        // variants are encoded separately in the TAO3 launch record.
        let egress = (context.relay.is_none() && !native)
            .then(|| self.0.egress(&route, destination))
            .transpose()?;
        let relay_port = match (&egress, &context.relay) {
            (None, None) if native => None,
            (Some(Egress::Direct), None) if matches!(route, Route::Direct) => None,
            (Some(Egress::Relay(forwarder)), None) => Some(forwarder.addr().port()),
            (None, Some(relay)) if relay.current() && matches!(route, Route::Proxy { .. }) => {
                Some(relay.port)
            }
            _ => return Err(failed()),
        };
        let mut job = Job::new()?;
        job.owner_nonce = Some(context.runtime_nonce()?);
        let attached = self.0.launch(
            &mut job,
            Launch {
                owner,
                initial: destination,
                root_cache: &root_cache,
                identity_cache: identity_cache.as_deref(),
                relay_port,
                context,
                network,
            },
        );
        let job = Arc::new(job);
        let result = (|| -> io::Result<(Driver, Box<dyn EngineLease>)> {
            let attached = attached?;
            let channels = attached.channels;
            let pid = job.verify_pipe(&channels.control)?;
            if job.verify_pipe(&channels.session)? != pid || !self.current(owner.generation) {
                return Err(failed());
            }
            let mut lease = Lease {
                job: job.clone(),
                pid,
                control: channels.control,
                observer: attached.observer,
                egress,
            };
            if !lease.current() {
                return Err(failed());
            }
            let (reader, writer) = job::duplex(&job, channels.session)?;
            if let Some(relay) = &context.relay {
                approve_token(&mut lease.control, &relay.token)?;
            } else if native {
                lease.control.write_all(b"G")?;
            } else {
                approve(
                    &mut lease.control,
                    lease.egress.as_ref().ok_or_else(failed)?,
                )?;
            }
            let driver = Driver::attach(owner.clone(), reader, writer, Instant::now())?;
            Ok((driver, Box::new(lease)))
        })();
        if result.is_err() && job.finish().is_err() {
            // Unconfirmed descendants may still own files in the CEF root.
            context.quarantine();
        }
        result
    }
}

/// Native-only composition point for an independently qualified host.
/// The ordinary module entry continues to call the blocked serve_stdio().
pub fn serve(supervisor: Arc<dyn Supervisor>) -> io::Result<()> {
    crate::serve_with(Some(Arc::new(Windows(supervisor))))
}

#[cfg(test)]
mod integration;
#[cfg(test)]
mod tests;
