//! Linux signed engine. Network namespace ownership is independent
//! of the display backend and survives the initiating tab closing.
use super::{bootstrap::Route, posix::inventory::Entry};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs, io,
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

mod census;
mod gateway;
mod recheck;
pub(super) const NAMESPACE_SDK: bool = cfg!(feature = "linux-namespace-comparison");
const RELEASE: bool = cfg!(feature = "posix-cef-release");
const RELAY_CONTROL: bool = cfg!(feature = "posix-cef-relay-control");
const STOCK_COMPARISON: bool = cfg!(feature = "linux-stock-comparison");
const STOCK: bool = RELEASE || RELAY_CONTROL || STOCK_COMPARISON;
const TITLE_RESERVE: &str = "TAOMNI_CEF_TITLE_RESERVE";

#[cfg(target_arch = "x86_64")]
pub(super) const PLATFORM: &str = "linux-x86_64";
#[cfg(target_arch = "aarch64")]
pub(super) const PLATFORM: &str = "linux-aarch64";
pub(super) const IMAGE: &str = "taomni_browser";
const NAMES: &str = "5ddc2f912f5b8635b8301eb3987f1aade0df75455a55508d6bd128f9ab4adafc";

fn refused() -> io::Error {
    io::Error::other("browser-linux-policy")
}

pub(super) fn layout(files: &BTreeMap<String, Entry>) -> bool {
    let mut names = Sha256::new();
    for (name, file) in files {
        if file.executable != (name == IMAGE) {
            return false;
        }
        names.update(name.as_bytes());
        names.update(b"\n");
    }
    files.len() == 232 && format!("{:x}", names.finalize()) == NAMES
}

pub(super) fn seal(base: &Path) -> io::Result<()> {
    let executable = base.join(IMAGE);
    if executable.metadata()?.permissions().mode() & 0o7777 != 0o500
        || !base.join("libcef.so").is_file()
    {
        return Err(refused());
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Display {
    name: &'static str,
    variables: Vec<(&'static str, OsString)>,
}

impl Display {
    pub fn probe() -> Result<Self, &'static str> {
        let uid = unsafe { libc::getuid() };
        if uid == 0 {
            return Err("non-root-required");
        }
        let backend = env::var("GDK_BACKEND").ok();
        let wayland = env::var_os("WAYLAND_DISPLAY").filter(|s| !s.is_empty());
        let x = env::var_os("DISPLAY").filter(|s| !s.is_empty());
        let name = if backend.as_deref() == Some("wayland")
            || backend.as_deref() != Some("x11") && wayland.is_some()
        {
            let display = wayland.ok_or("wayland-unavailable")?;
            let runtime = env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .ok_or("wayland-unavailable")?;
            let path = runtime.join(display);
            use std::os::unix::fs::FileTypeExt;
            if !runtime.is_absolute()
                || !runtime
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_dir() && m.uid() == uid)
                || !path
                    .symlink_metadata()
                    .is_ok_and(|m| m.file_type().is_socket() && m.uid() == uid)
            {
                return Err("wayland-unavailable");
            }
            "wayland"
        } else if let Some(display) = x {
            // No SSH displays or remote X servers in the per-engine network.
            let x = display
                .to_str()
                .and_then(|s| s.strip_prefix(':'))
                .ok_or("x11-unavailable")?;
            let id = x
                .split('.')
                .next()
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .ok_or("x11-unavailable")?;
            if !Path::new(&format!("/tmp/.X11-unix/X{id}")).exists() {
                return Err("x11-unavailable");
            }
            if wayland.is_some() || env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
                "xwayland"
            } else {
                "x11"
            }
        } else {
            return Err("display-unavailable");
        };
        let mut variables = Vec::new();
        for key in [
            "XDG_RUNTIME_DIR",
            "LANG",
            "LC_CTYPE",
            "XMODIFIERS",
            "GTK_IM_MODULE",
            "QT_IM_MODULE",
            "DBUS_SESSION_BUS_ADDRESS",
            "PULSE_SERVER",
            "PIPEWIRE_REMOTE",
        ] {
            if let Some(value) = env::var_os(key) {
                variables.push((key, value));
            }
        }
        // Keep an explicitly synchronous Fcitx session synchronous in
        // native CEF tools as well. The desktop may otherwise handle one
        // Return twice, once directly and once from the asynchronous IME.
        if env::var("GTK_IM_MODULE").as_deref() == Ok("fcitx")
            && env::var("FCITX_ENABLE_SYNC_MODE").as_deref() == Ok("1")
        {
            variables.push(("FCITX_ENABLE_SYNC_MODE", OsString::from("1")));
        }
        if name != "x11"
            && let Some(socket) = env::var_os("WAYLAND_DISPLAY").filter(|s| !s.is_empty())
        {
            // Chromium needs both variables for the ScreenCast portal, even
            // when Ozone is explicitly presenting its windows through XWayland.
            variables.push(("WAYLAND_DISPLAY", socket));
        }
        if name != "wayland" {
            variables.push(("DISPLAY", env::var_os("DISPLAY").ok_or("x11-unavailable")?));
            let auth = env::var_os("XAUTHORITY")
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".Xauthority")));
            if let Some(path) = auth
                && path.is_absolute()
                && path.is_file()
            {
                variables.push(("XAUTHORITY", path.into_os_string()));
            }
        }
        Ok(Self { name, variables })
    }
    pub fn name(&self) -> &'static str {
        self.name
    }
    pub fn configure(&self, command: &mut Command) -> io::Result<()> {
        for (key, value) in &self.variables {
            command.env(key, value);
        }
        // Chromium rewrites the zygote's argv + environment storage with
        // the longer renderer command. A short installation path can leave
        // its last visible switch truncated to "--". Keep one page of inert
        // space, without changing argv or trusting any inherited value.
        command.env(TITLE_RESERVE, "x".repeat(4096));
        command.env(
            "XDG_SESSION_TYPE",
            if self.name == "x11" { "x11" } else { "wayland" },
        );
        command.env(
            "GDK_BACKEND",
            if self.name == "wayland" {
                "wayland"
            } else {
                "x11"
            },
        );
        Ok(())
    }
}

pub(super) fn unavailable() -> Option<&'static str> {
    if STOCK && NAMESPACE_SDK
        || RELEASE && (STOCK_COMPARISON || RELAY_CONTROL)
        || RELAY_CONTROL && STOCK_COMPARISON
        || (RELEASE || RELAY_CONTROL) && option_env!("TAOMNI_CEF_COMPARISON_CONTROLS").is_some()
    {
        return Some("browser-incompatible-release");
    }
    if unsafe { libc::getuid() } == 0 {
        return Some("non-root-required");
    }
    if !Path::new("/proc/self/ns/net").exists()
        || fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
            .is_ok_and(|s| s.trim() == "0")
    {
        return Some("user-namespace-unavailable");
    }
    if fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/net/tun")
        .is_err()
    {
        return Some("private-network-unavailable");
    }
    None
}

pub(super) fn diagnostic_blocked() -> Option<&'static str> {
    unavailable()
}

fn vendor_relay(
    relay_control: bool,
    namespace_sdk: bool,
    route: Route,
    diagnostic: bool,
    restricted: bool,
) -> io::Result<bool> {
    if !relay_control {
        return Ok(false);
    }
    if namespace_sdk {
        return Err(refused());
    }
    match (diagnostic, restricted, route) {
        (false, true, Route::AuthenticatedRelay(1024..)) => Ok(true),
        (true, false, Route::NativeDirect | Route::NativeProxy(..)) => Ok(false),
        _ => Err(refused()),
    }
}

// Select the stock broker/zygote proof from the signed build, never as
// recovery from a failed challenge. Both proofs gate the same TAP. A
// credential relay is a fixed Chrome route, not a restricted control.
fn stock_proof(route: Route, diagnostic: bool, restricted: bool) -> io::Result<bool> {
    if STOCK && NAMESPACE_SDK
        || diagnostic && (restricted || matches!(route, Route::AuthenticatedRelay(_)))
    {
        return Err(refused());
    }
    if RELAY_CONTROL {
        if diagnostic {
            return Err(refused());
        }
        return vendor_relay(true, NAMESPACE_SDK, route, diagnostic, restricted);
    }
    if restricted && (RELEASE || !matches!(route, Route::AuthenticatedRelay(1024..))) {
        return Err(refused());
    }
    if !diagnostic {
        match route {
            Route::AuthenticatedRelay(0..=1023) => return Err(refused()),
            Route::NativeProxy(_, endpoint) if endpoint.port() == 0 => return Err(refused()),
            _ => {}
        }
    }
    Ok(STOCK && !diagnostic)
}

pub(super) struct Guard {
    link: gateway::Boundary,
    census: census::Census,
    pending: Option<Instant>,
    retirement: Option<fs::File>,
}
impl Guard {
    pub fn attach(
        socket: &UnixStream,
        route: Route,
        pid: u32,
        base: &Path,
        diagnostic: bool,
        restricted: bool,
    ) -> io::Result<Self> {
        let vendor = stock_proof(route, diagnostic, restricted)?;
        let link = gateway::Boundary::receive(socket, route, diagnostic, restricted)?;
        Ok(Self {
            link,
            retirement: vendor.then(|| gateway::receive(socket, b'P')).transpose()?,
            pending: None,
            census: census::Census::new(
                pid,
                base,
                diagnostic,
                !restricted && route == Route::NativeDirect,
                vendor,
                restricted,
            )?,
        })
    }
    pub fn intent(&mut self, tag: u8) -> io::Result<()> {
        self.census.intent(tag)?;
        if self.census.ready() {
            self.pause()?;
        }
        Ok(())
    }
    fn pause(&mut self) -> io::Result<()> {
        if self.pending.is_none() {
            let started = Instant::now();
            self.link.pause(true)?;
            self.pending = Some(started);
        }
        Ok(())
    }
    pub fn current(&self) -> bool {
        self.link.current()
    }
    pub fn context(&self) -> io::Result<()> {
        self.census.owner()
    }
    pub fn activate(&mut self) -> io::Result<()> {
        let service = self.link.connect()?;
        self.census.establish(service)?;
        self.link.activate()
    }
    pub fn pending_audit(&self, poll: Duration) -> bool {
        recheck::pending_audit(self.pending, Instant::now(), poll)
    }
    pub fn audit(&mut self, control: &UnixStream) -> io::Result<()> {
        match recheck::bounded(
            self.pending,
            "browser-incomplete-live-census",
            || self.census.audit(control),
            Instant::now,
        ) {
            Ok(()) => {
                if self.pending.is_some() {
                    self.link.pause(false)?;
                    self.pending = None;
                }
                Ok(())
            }
            // A child launch is announced before fork and before installing
            // its final filter. Keep reading launch notices with egress
            // suspended until the entire tree passes one complete census.
            Err(e) if recheck::transient(&e) => {
                self.pause()?;
                if self
                    .pending
                    .is_some_and(|at| at.elapsed() < recheck::WINDOW)
                {
                    Ok(())
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        }
    }
    pub fn complete(&mut self, closed: u32) -> io::Result<()> {
        if let Some(at) = self.pending {
            // A renderer may disappear during the final /proc walk. The
            // engine is waiting for F. Recheck without reopening the TAP.
            recheck::finish_paused(at, || self.census.audit_retiring())?;
            self.pending = None;
        }
        self.census.complete(closed)?;
        if let Some(endpoint) = self.retirement.take() {
            self.census.authorize_brokers(&endpoint)?;
        }
        Ok(())
    }
    pub fn finish(&mut self) -> io::Result<serde_json::Value> {
        let counts = self.link.finish()?;
        Ok(serde_json::json!({
            "namespaceSdk":NAMESPACE_SDK,
            "intent":self.census.counts(),
            "trafficOrder":["denied","link","dns","proxy","webTcp","quic","ice","turn","rtc"],
            "outbound":counts.frames[0], "inbound":counts.frames[1],
        }))
    }
}

pub(super) fn reap(child: &mut Child, orderly: bool, limit: Duration) -> io::Result<Option<i32>> {
    let pid = i32::try_from(child.id()).map_err(|_| refused())?;
    let until = Instant::now() + limit;
    if orderly {
        while Instant::now() < until {
            if let Some(status) = child.try_wait()? {
                return Ok(status.code());
            }
            thread::sleep(Duration::from_millis(15));
        }
    }
    if let Some(status) = child.try_wait()? {
        return Ok(status.code());
    }
    // The unreaped child owns its non-reusable PGID. PR_SET_PDEATHSIG
    // links the private init and its child even if either changed PGID.
    if pid <= 1 || unsafe { libc::getpgid(pid) } != pid {
        return Err(refused());
    }
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let _ = child.kill();
    Ok(child.wait()?.code())
}

pub(super) fn verify_retired(base: &Path) -> io::Result<()> {
    let image = base.join(IMAGE);
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        let mut active = false;
        for item in fs::read_dir("/proc")? {
            let entry = item?;
            if entry
                .file_name()
                .as_encoded_bytes()
                .iter()
                .all(u8::is_ascii_digit)
                && fs::read_link(entry.path().join("exe")).is_ok_and(|exe| exe == image)
            {
                active = true;
                break;
            }
        }
        if !active {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(refused());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_title_reserve_is_fixed_and_never_modifies_the_command() {
        for name in ["x11", "xwayland", "wayland"] {
            let display = Display {
                name,
                variables: Vec::new(),
            };
            let mut command = Command::new("taomni_browser");
            let args = [
                "--type=renderer",
                "--enable-features=NetworkServiceSandbox",
                "--lang=en-US",
            ];
            command
                .env_clear()
                .env(TITLE_RESERVE, "untrusted")
                .args(args);
            display.configure(&mut command).unwrap();
            assert_eq!(command.get_program(), "taomni_browser");
            assert!(command.get_args().eq(args));
            let reserved = command
                .get_envs()
                .find(|(key, _)| *key == TITLE_RESERVE)
                .unwrap()
                .1
                .unwrap();
            assert_eq!(reserved.as_encoded_bytes(), &[b'x'; 4096]);
        }
    }

    #[test]
    fn public_sdk_relay_control_can_only_admit_pages_through_its_own_authenticated_relay() {
        let relay = Route::AuthenticatedRelay(38571);
        let check = |route, diagnostic, restricted| {
            vendor_relay(true, false, route, diagnostic, restricted)
        };
        assert!(check(relay, false, true).unwrap());
        for (route, diagnostic, restricted) in [
            (Route::NativeDirect, false, false),
            (Route::NativeDirect, false, true),
            (relay, false, false),
            (Route::AuthenticatedRelay(443), false, true),
            (relay, true, true),
            (relay, true, false),
            (Route::NativeDirect, true, true),
        ] {
            assert!(check(route, diagnostic, restricted).is_err());
        }
        assert!(!check(Route::NativeDirect, true, false).unwrap());
        assert!(vendor_relay(true, true, relay, false, true).is_err());
        for namespace in [true, false] {
            assert!(!vendor_relay(false, namespace, relay, false, true).unwrap());
        }
    }

    #[test]
    fn stock_browser_never_confuses_the_route_with_its_process_proof() {
        use taomni_browser_routing::portable::ProxyKind;
        let proxy = Route::NativeProxy(ProxyKind::Socks5, ([127, 0, 0, 1], 1080).into());
        let relay = Route::AuthenticatedRelay(38571);
        for route in [Route::NativeDirect, proxy, relay] {
            let selected = stock_proof(route, false, false);
            if RELAY_CONTROL || STOCK && NAMESPACE_SDK {
                assert!(selected.is_err());
            } else {
                assert_eq!(selected.unwrap(), STOCK);
            }
        }
        assert!(stock_proof(Route::NativeDirect, false, true).is_err());
        assert!(stock_proof(proxy, false, true).is_err());
        assert!(stock_proof(Route::AuthenticatedRelay(443), false, false).is_err());
        assert!(stock_proof(relay, true, false).is_err());
        assert!(stock_proof(relay, true, true).is_err());
        if RELEASE {
            assert!(stock_proof(relay, false, true).is_err());
        }
    }
}
