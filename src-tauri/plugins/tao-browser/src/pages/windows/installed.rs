//! Windows x64 installed host, bound to a signed package and exact inventory.
//! Only the isolated QA profile can use the pinned loopback fixtures.
use super::{
    AppPolicy, Attached, Job, Launch, Network, Observer, Owner, Supervisor, Windows, failed, job,
};
use crate::pages::bootstrap::WebScope;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use url::Url;
use uuid::Uuid;
use windows_sys::Win32::System::Pipes::PeekNamedPipe;
mod census;
mod diagnostic;
mod filter;
#[cfg(all(test, feature = "windows-cef-local-qualification"))]
mod qualification;
mod runtime;
mod security;
mod sockets;
mod wire;
use super::observation;
use census::Census;
use runtime::Inventory;
pub(super) use runtime::Runtime;

struct Installed {
    fixtures: bool,
    peers: Option<filter::Peers>,
    generation: Uuid,
    install: PathBuf,
    index: Inventory,
    // Deny reuse, replacement and deletion of an orphaned legacy lease.
    // Other profiles and module management do not depend on its runtime.
    _orphaned: Vec<File>,
    quarantined: bool,
}
impl Installed {
    fn desktop(&self) -> bool {
        !self.fixtures
            && cfg!(any(
                feature = "windows-cef-release",
                feature = "windows-cef-stock-comparison"
            ))
    }

    fn locate(generation: Uuid, root: &Path, pin: &str) -> io::Result<Self> {
        let profile = root.canonicalize()?;
        let qa = profile.ends_with("com.taomni.app.qa");
        let production = cfg!(feature = "windows-cef-release");
        let stock = cfg!(feature = "windows-cef-stock-comparison");
        if production && cfg!(feature = "windows-cef-comparison")
            || (production || stock)
                && (option_env!("TAOMNI_CEF_DATAGRAM_AUTHORITIES").is_some()
                    || option_env!("TAOMNI_CEF_WEB_COMPARISON").is_some()
                    || option_env!("TAOMNI_CEF_COMPARISON_CONTROLS").is_some())
        {
            return Err(failed());
        }
        let fixtures = !production && !cfg!(feature = "windows-cef-comparison");
        if generation.is_nil() || !(qa || (production && profile.ends_with("com.taomni.app"))) {
            return Err(failed());
        }
        let install = profile
            .join("plugins/tao-browser/versions")
            .join(env!("CARGO_PKG_VERSION"));
        let image = std::env::current_exe()?.canonicalize()?;
        if image != install.join("taomni-plugin-tao-browser.exe") {
            return Err(failed());
        }
        let index = Inventory::load(&install, pin)?;
        let data = profile.join("plugins/tao-browser/data");
        let mut orphaned = Vec::new();
        let mut primary = false;
        let mut recover = |base: &Path| {
            if let Some(marker) = runtime::recover_or_pin(base, generation, &index)? {
                primary |= base == data;
                orphaned.push(marker);
            }
            Ok(())
        };
        // Primary V2 profiles can still own secondary caches. Do not even
        // migrate such a cache while the primary lease remains unproved.
        // A live, malformed or otherwise unverified owner blocks every
        // engine. The already authenticated host can still show settings.
        let quarantined = recover(&data)
            .and_then(|()| super::super::owners::recover(&data, recover))
            .is_err()
            || primary;
        Ok(Self {
            _orphaned: orphaned,
            quarantined,
            fixtures,
            peers: if cfg!(feature = "windows-cef-comparison")
                && super::super::bootstrap::restricted_control(&data)?
            {
                None
            } else {
                filter::Peers::installed(qa)
            },
            generation,
            install,
            index,
        })
    }
}

pub fn serve_installed() -> io::Result<()> {
    #[cfg(all(feature = "windows-cef-release", target_arch = "aarch64"))]
    let pin = option_env!("TAOMNI_CEF_ARM_INDEX").ok_or_else(failed)?;
    #[cfg(all(feature = "windows-cef-release", target_arch = "x86_64"))]
    let pin = taomni_browser_routing::windows_release::INDEX_SHA256;
    #[cfg(not(feature = "windows-cef-release"))]
    let pin = option_env!("TAOMNI_CEF_RUNTIME_SHA256").ok_or_else(failed)?;
    crate::serve_factory(true, move |generation, root| {
        let native = Installed::locate(generation, root, pin)?;
        if native.fixtures {
            TLS_PORTS
                .set([native.index.tls, native.index.reject])
                .map_err(|_| failed())?;
        }
        Ok(Some(Arc::new(Windows(Arc::new(native)))))
    })
}

fn send(pipe: &mut File, packet: &[u8]) -> io::Result<()> {
    if pipe.write(packet)? != packet.len() {
        return Err(failed());
    }
    Ok(())
}
fn append(packet: &mut Vec<u8>, text: &str) -> io::Result<()> {
    if text.len() > 8192 || text.contains('\0') {
        return Err(failed());
    }
    packet.extend_from_slice(&(text.len() as u32).to_le_bytes());
    packet.extend_from_slice(text.as_bytes());
    Ok(())
}
fn path_str(path: &Path) -> io::Result<&str> {
    let text = path.to_str().ok_or_else(failed)?;
    if text.is_empty() || text.len() > 1024 {
        return Err(failed());
    }
    Ok(text)
}
fn receive(pipe: &mut File) -> io::Result<Option<u8>> {
    let mut size = 0;
    // SAFETY: only query the number of bytes on the already authenticated pipe.
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if size == 0 {
        return Ok(None);
    }
    let mut event = [0];
    pipe.read_exact(&mut event)?;
    Ok(Some(event[0]))
}
// Set exactly once, after verifying this executable and its signed inventory.
// No environment variable or request can add another loopback endpoint.
static TLS_PORTS: std::sync::OnceLock<[u16; 2]> = std::sync::OnceLock::new();

pub(crate) fn tls_document(url: &Url) -> bool {
    TLS_PORTS.get().is_some_and(|ports| pinned_tls(url, *ports))
}

fn pinned_tls(url: &Url, ports: [u16; 2]) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some_and(|p| ports.contains(&p))
        && url.username().is_empty()
        && url.password().is_none()
        && !taomni_egress_forwarder::is_reserved_address(url)
}

fn fixture(index: &Inventory, destination: &Url) -> bool {
    destination.as_str().len() <= 8192
        && (destination
            .as_str()
            .starts_with(&format!("http://document.taomni.test:{}/", index.site))
            || pinned_tls(destination, [index.tls, index.reject]))
}

fn seed(profile: &Path) -> io::Result<()> {
    let state = profile.join("Local State");
    match OpenOptions::new().create_new(true).write(true).open(&state) {
        Ok(mut file) => {
            file.write_all(br#"{"net":{"network_service_sandbox":true}}"#)?;
            file.sync_all()
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let file = File::open(&state)?;
            if !crate::store::unique(&file)
                || crate::store::redirected(&std::fs::symlink_metadata(state)?)
                || file.metadata()?.len() > 8 * 1024 * 1024
            {
                return Err(failed());
            }
            let data: serde_json::Value = serde_json::from_reader(file)?;
            if data
                .pointer("/net/network_service_sandbox")
                .is_some_and(|v| v != true)
            {
                return Err(failed());
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

struct Watch {
    #[cfg(all(
        feature = "windows-cef-comparison",
        not(feature = "windows-cef-release")
    ))]
    watch_receipt: Option<PathBuf>,
    census: Census,
    runtime: Option<Arc<Runtime>>,
    profile: PathBuf,
    devices: bool,
    pipe: File,
    reports: [u32; 6],
    last: Instant,
    closed: u32,
    failed: bool,
}
impl Drop for Watch {
    fn drop(&mut self) {
        // Successful verify_exit took this slot. Before admission the Job
        // still pins the runtime and is solely responsible for draining it.
        // After Job::finish, a retained slot means a protocol or exit failure.
        if let Some(runtime) = self.runtime.as_mut().and_then(Arc::get_mut) {
            runtime.leave_for_recovery();
        }
    }
}

impl Watch {
    fn intent(&mut self, signal: u8) -> io::Result<()> {
        #[cfg(test)]
        eprintln!("child intent {}", signal as char);
        let index = match signal {
            b'g' => 0,
            b'n' => 1,
            b's' => 2,
            b'r' => 3,
            b'a' if self.devices => 4,
            b'v' if self.devices => 5,
            _ => return Err(failed()),
        };
        observation::child(index);
        self.reports[index] = self.reports[index].checked_add(1).ok_or_else(failed)?;
        if index < 2 && self.reports[index] > 1 {
            return Err(failed());
        }
        Ok(())
    }
    fn check(&mut self, gpu: bool) -> io::Result<()> {
        let runtime = self.runtime.as_ref().ok_or_else(failed)?;
        let boundary = runtime
            .boundary
            .get()
            .ok_or_else(failed)?
            .lock()
            .map_err(|_| failed())?;
        observation::stage("verify-boundary");
        boundary.verify()?;
        observation::stage("job");
        self.census.check(runtime, &self.profile, &boundary, gpu)?;
        if !self.devices
            && self
                .census
                .observed
                .values()
                .any(|role| matches!(role, b'a' | b'v'))
        {
            return Err(failed());
        }
        self.last = Instant::now();
        Ok(())
    }
    fn admit(&mut self, until: Instant) -> io::Result<()> {
        let mut network = false;
        while Instant::now() < until {
            match receive(&mut self.pipe)? {
                None => std::thread::sleep(Duration::from_millis(2)),
                Some(event @ (b'N' | b'G')) => {
                    #[cfg(test)]
                    eprintln!("admission {}", event as char);
                    let gpu = event == b'G';
                    if gpu != network || self.reports[1] != 1 || (gpu && self.reports[0] != 1) {
                        return Err(failed());
                    }
                    // No document exists while Chromium finishes launching its
                    // sandboxed utility processes. Nothing is admitted on timeout.
                    let deadline = (Instant::now() + Duration::from_secs(4)).min(until);
                    #[cfg(test)]
                    let mut last = String::new();
                    loop {
                        match self.check(gpu) {
                            Ok(()) => break,
                            Err(e) if Instant::now() >= deadline => return Err(e),
                            Err(_e) => {
                                #[cfg(test)]
                                if last != _e.to_string() {
                                    last = _e.to_string();
                                    eprintln!("awaiting child {last}");
                                }
                                std::thread::sleep(Duration::from_millis(10));
                            }
                        }
                    }
                    if gpu {
                        return Ok(());
                    }
                    observation::stage("gpu-intent");
                    send(&mut self.pipe, b"N")?;
                    network = true;
                }
                Some(signal) => self.intent(signal)?,
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
    fn signals(&mut self) -> io::Result<bool> {
        let mut changed = false;
        while let Some(event) = receive(&mut self.pipe)? {
            match event {
                b'C' => self.closed += 1,
                b'E' => {
                    let lo = receive(&mut self.pipe)?.ok_or_else(failed)?;
                    let hi = receive(&mut self.pipe)?.ok_or_else(failed)?;
                    let magnitude = u16::from_le_bytes([lo, hi]);
                    if !(1..=999).contains(&magnitude) {
                        return Err(failed());
                    }
                    // The page reports its own load failure. The sandbox,
                    // process census and orderly close remain mandatory.
                    changed = true;
                    #[cfg(test)]
                    eprintln!("CEF navigation error -{magnitude}");
                }
                b'X' => return Err(failed()),
                intent => {
                    self.intent(intent)?;
                    changed = true;
                }
            }
        }
        Ok(changed)
    }
    fn audit(&mut self) -> io::Result<()> {
        #[cfg(all(
            feature = "windows-cef-comparison",
            not(feature = "windows-cef-release")
        ))]
        if let Some(install) = self.watch_receipt.take() {
            let result = observation::observe_watch(&install, || self.audit_children());
            if result.is_ok() {
                self.watch_receipt = Some(install);
            }
            return result;
        }
        self.audit_children()
    }
    fn audit_children(&mut self) -> io::Result<()> {
        if self.failed {
            return Err(failed());
        }
        if self.signals()? || self.last.elapsed() >= Duration::from_millis(45) {
            let start = Instant::now();
            loop {
                let result = self.check(true);
                // A second launch can be announced between draining the pipe
                // and reading the Job. Compare the census with all queued
                // intents before deciding whether a new token may settle.
                let more = self.signals()?;
                let observed = self
                    .census
                    .observed
                    .values()
                    .filter(|&&r| r == b'r')
                    .count();
                let announced = self.reports[3] as usize;
                let settling = self.census.pending();
                let pending = observed < announced;
                let limit = renderer_limit(announced, observed, settling)?;
                match result {
                    Ok(()) if !pending && !more => break,
                    Err(e) if e.kind() != io::ErrorKind::WouldBlock || settling == 0 => {
                        return Err(e);
                    }
                    _ => {}
                }
                if start.elapsed() >= limit {
                    #[cfg(all(
                        feature = "windows-cef-comparison",
                        not(feature = "windows-cef-release")
                    ))]
                    observation::stage("renderer-settle");
                    #[cfg(test)]
                    eprintln!(
                        "renderer timeout verified={observed} pending={settling} announced={announced}"
                    );
                    return Err(failed());
                }
                // The engine mutex stays locked, so neither page commands
                // nor frames are released while the new token settles.
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        Ok(())
    }
}
// A live renderer pinned in our Job can need the same time as the GPU
// and network service to finish startup. A missing or unannounced process
// never benefits from that token-verification window.
fn renderer_limit(announced: usize, observed: usize, settling: usize) -> io::Result<Duration> {
    let remaining = announced.checked_sub(observed).ok_or_else(failed)?;
    if settling > remaining {
        return Err(failed());
    }
    Ok(if settling != 0 && settling == remaining {
        Duration::from_secs(4)
    } else {
        Duration::from_millis(900)
    })
}

struct Active {
    watch: Mutex<Watch>,
    first: Owner,
    last: u32,
    fixture_origin: Option<url::Origin>,
    scope: WebScope,
}
impl Observer for Active {
    fn admitted(&self, pid: u32) -> bool {
        let Ok(mut watch) = self.watch.lock() else {
            return false;
        };
        if watch.census.browser != pid
            || watch
                .audit()
                .inspect_err(|_e| {
                    #[cfg(test)]
                    eprintln!("watch failed {_e}");
                })
                .is_err()
        {
            watch.failed = true;
            return false;
        }
        true
    }
    fn reserve(&mut self, id: u32, owner: &Owner, url: &Url) -> io::Result<()> {
        if id != self.last.checked_add(1).ok_or_else(failed)?
            || owner.identity != self.first.identity
            || owner.host != self.first.host
            || owner.generation != self.first.generation
            || owner.route_revision != self.first.route_revision
            || !match &self.fixture_origin {
                Some(origin) => url.origin() == *origin,
                None => crate::profile::ordinary_page(url),
            }
            || crate::profile::page_web(url.as_str()).is_err()
        {
            return Err(failed());
        }
        let watch = self.watch.get_mut().map_err(|_| failed())?;
        watch.audit()?;
        let packet = if self.fixture_origin.is_some() {
            let mut packet = id.to_le_bytes().to_vec();
            append(&mut packet, url.as_str())?;
            packet
        } else {
            crate::pages::bootstrap::reserve(id, url, self.scope)?
        };
        send(&mut watch.pipe, &packet)?;
        self.last = id;
        Ok(())
    }
    fn verify_exit(&mut self, code: u32) -> io::Result<()> {
        #[cfg(all(
            feature = "windows-cef-comparison",
            not(feature = "windows-cef-release")
        ))]
        if let Some(install) = self
            .watch
            .get_mut()
            .map_err(|_| failed())?
            .watch_receipt
            .take()
        {
            return observation::observe_watch(&install, || self.finish_exit(code));
        }
        self.finish_exit(code)
    }
}

impl Active {
    fn finish_exit(&mut self, code: u32) -> io::Result<()> {
        observation::stage("exit-code");
        let watch = self.watch.get_mut().map_err(|_| failed())?;
        #[cfg(test)]
        eprintln!(
            "exit {code}, seen {:?}, intent {:?} closed {}",
            watch.census.observed, watch.reports, watch.closed
        );
        if code != 0 || watch.failed {
            #[cfg(test)]
            watch.census.trace_exits();
            return Err(failed());
        }
        observation::stage("exit-ack");
        loop {
            match receive(&mut watch.pipe)? {
                Some(b'C') => watch.closed += 1,
                Some(b'Q') if watch.closed == self.last => break,
                _ => return Err(failed()),
            }
        }
        observation::stage("exit-census");
        watch.census.complete()?;
        #[cfg(all(test, feature = "windows-cef-local-qualification"))]
        if !watch.census.connected {
            return Err(failed());
        }
        #[cfg(test)]
        eprintln!(
            "job drained, {} child processes verified, {} endpoint samples, connected={}",
            watch.census.observed.len(),
            watch.census.samples,
            watch.census.connected
        );
        observation::stage("exit-intents");
        for (i, role) in b"gnsrav".iter().enumerate() {
            if watch.reports[i] as usize
                != watch
                    .census
                    .observed
                    .values()
                    .filter(|v| *v == role)
                    .count()
            {
                return Err(failed());
            }
        }
        observation::stage("exit-ownership");
        Arc::try_unwrap(watch.runtime.take().ok_or_else(failed)?)
            .map_err(|_| failed())?
            .retire()
    }
}
impl Supervisor for Installed {
    fn profile_blocked(&self) -> bool {
        self.quarantined
    }
    fn diagnostic_blocked(&self) -> Option<&'static str> {
        diagnostic::blocked(self)
    }
    fn diagnose(&self, request: super::Diagnostic<'_>) -> io::Result<()> {
        observation::observe(&self.install, true, || diagnostic::run(self, request))
    }
    fn reviewed_launch(&self) -> bool {
        true
    }
    fn current(&self, generation: Uuid) -> bool {
        generation == self.generation
    }
    fn native_network(&self) -> bool {
        self.desktop() || self.peers.is_some()
    }
    fn datagrams(&self) -> bool {
        self.desktop() || self.peers.as_ref().is_some_and(filter::Peers::datagrams)
    }
    fn application(&self) -> AppPolicy<'_> {
        AppPolicy::Unavailable
    }
    fn permits(&self, network: &Network) -> bool {
        matches!(network, Network::Direct | Network::Manual { .. })
    }
    fn egress(&self, route: &super::Route<'_>, destination: &Url) -> io::Result<super::Egress> {
        if crate::profile::ordinary_page(destination) {
            if self.native_network() {
                return Err(failed());
            }
            use taomni_egress_forwarder::LocalProxyForwarder;
            return match WebScope::for_transport(true) {
                WebScope::Browser => LocalProxyForwarder::for_browser_web(route),
                WebScope::PublicControl => LocalProxyForwarder::for_public_web(route),
            }
            .map(super::Egress::Relay)
            .map_err(|_| failed());
        }
        if !self.fixtures
            || !fixture(&self.index, destination)
            || matches!(route, super::Route::Proxy {host, port, kind, ..}
                if *host != "127.0.0.1" || *port != self.index.proxy || *kind != "http")
        {
            return Err(failed());
        }
        match route {
            // Chromium 158 workers can initiate WebTransport despite
            // --disable-quic. With a fixed HTTP proxy Chromium refuses that
            // transport before opening UDP. Both direct paths connect from
            // this host to the signed numeric endpoint, without an upstream.
            super::Route::Direct if destination.scheme() == "https" => {
                taomni_egress_forwarder::LocalProxyForwarder::for_loopback_https(route, destination)
                    .map(super::Egress::Relay)
                    .map_err(|_| failed())
            }
            super::Route::Direct => {
                taomni_egress_forwarder::LocalProxyForwarder::for_loopback_http_get(
                    route,
                    destination,
                )
                .map(super::Egress::Relay)
                .map_err(|_| failed())
            }
            super::Route::Proxy { .. } => {
                let forwarder = if destination.scheme() == "https" {
                    taomni_egress_forwarder::LocalProxyForwarder::for_https_tunnel(
                        route,
                        destination,
                    )
                } else {
                    taomni_egress_forwarder::LocalProxyForwarder::for_http_get(route, destination)
                };
                forwarder.map(super::Egress::Relay).map_err(|_| failed())
            }
        }
    }
    fn launch(&self, job: &mut Job, req: Launch<'_>) -> io::Result<Attached> {
        observation::observe(&self.install, false, || self.launch_inner(job, req))
    }
}

impl Installed {
    fn launch_inner(&self, job: &mut Job, req: Launch<'_>) -> io::Result<Attached> {
        let public = crate::profile::ordinary_page(req.initial);
        if self.quarantined
            || !self.current(req.owner.generation)
            || !(public || (self.fixtures && fixture(&self.index, req.initial)))
        {
            return Err(failed());
        }
        let runtime = Arc::new(Runtime::create(
            &self.index,
            &self.install,
            req.root_cache.parent().ok_or_else(failed)?,
            self.generation,
            job.owner_nonce.take().ok_or_else(failed)?,
        )?);
        job.hold(runtime.clone())?;
        #[cfg(test)]
        eprintln!("candidate runtime verified");
        observation::stage("profile");
        seed(req.root_cache)?;
        observation::stage("route");
        let (boundary, packet) = wire::prepare(self, &req, &runtime, public)?;
        runtime
            .boundary
            .set(Mutex::new(boundary))
            .map_err(|_| failed())?;
        observation::stage("spawn");
        let mut channels = job.launch_installed(&runtime)?;
        observation::stage("bootstrap");
        let until = Instant::now() + Duration::from_secs(9);
        wire::exchange(&mut channels.control, &packet, public, until)?;
        let mut watch = Watch {
            #[cfg(all(
                feature = "windows-cef-comparison",
                not(feature = "windows-cef-release")
            ))]
            watch_receipt: Some(self.install.clone()),
            census: Census::new(job.observation_handle()?, channels.pid),
            runtime: Some(runtime),
            profile: req.root_cache.to_owned(),
            devices: public,
            pipe: channels.control.try_clone()?,
            reports: [0; 6],
            last: Instant::now(),
            closed: 0,
            failed: false,
        };
        observation::stage("intent");
        watch.admit(until)?;
        #[cfg(test)]
        eprintln!("candidate admitted");
        let observer = Box::new(Active {
            watch: Mutex::new(watch),
            first: req.owner.clone(),
            last: 1,
            fixture_origin: (!public).then(|| req.initial.origin()),
            scope: WebScope::for_transport(!self.native_network()),
        });
        Ok(Attached { channels, observer })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_pinned_pending_renderers_can_use_the_token_startup_interval() {
        assert_eq!(renderer_limit(2, 1, 1).unwrap(), Duration::from_secs(4));
        assert_eq!(renderer_limit(2, 0, 2).unwrap(), Duration::from_secs(4));
        assert_eq!(renderer_limit(2, 0, 1).unwrap(), Duration::from_millis(900));
        assert_eq!(renderer_limit(2, 1, 0).unwrap(), Duration::from_millis(900));
        assert!(renderer_limit(0, 0, 1).is_err());
        assert!(renderer_limit(1, 1, 1).is_err());
        assert!(renderer_limit(0, 1, 0).is_err());
    }

    #[test]
    fn tls_access_requires_the_exact_pinned_loopback_origin() {
        let allowed = |raw: &str| pinned_tls(&Url::parse(raw).unwrap(), [39181, 39182]);
        assert!(allowed("https://127.0.0.1:39181/secure"));
        assert!(allowed("https://127.0.0.1:39182/rejected"));
        for other in [
            "http://127.0.0.1:39181/",
            "https://127.0.0.1:39183/",
            "https://127.0.0.1:39181@other.test/",
            "https://other@127.0.0.1:39181/",
            "https://localhost:39181/",
            "https://127.0.0.2:39182/",
        ] {
            assert!(!allowed(other));
        }
        let local = Url::parse("https://127.0.0.1:39181/").unwrap();
        assert!(!taomni_browser_routing::public_web::accepts(&local));
        assert!(taomni_browser_routing::browser_web::accepts(&local));
        assert_eq!(crate::profile::ordinary_page(&local), !tls_document(&local));
    }
}
