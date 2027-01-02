use super::*;
use crate::pages::bootstrap::desktop::DesktopRoute;
use std::{
    collections::BTreeSet,
    ffi::{CString, c_char, c_int, c_void},
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sample {
    birth: u64,
    pid: i32,
    role: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Binding {
    port: u16,
    diagnostic: u16,
}

#[repr(C)]
struct Native {
    route: *const c_void,
    peer: unsafe extern "C" fn(*const c_void, u16, *const u8, u16, u16) -> c_int,
}

/// C calls synchronously with the exact remote address from libproc.
unsafe extern "C" fn check_peer(
    route: *const c_void,
    family: u16,
    data: *const u8,
    port: u16,
    protocol: u16,
) -> c_int {
    use std::net::{IpAddr, SocketAddr};
    if route.is_null() || data.is_null() || port == 0 {
        return 0;
    }
    // SAFETY: the observer retains both the route and socket descriptor
    // snapshot until this callback returns. No pointer escapes the call.
    let (route, address) = unsafe {
        let address = match family {
            4 => IpAddr::from(data.cast::<[u8; 4]>().read()),
            6 => IpAddr::from(data.cast::<[u8; 16]>().read()),
            _ => return 0,
        };
        (
            &*route.cast::<DesktopRoute>(),
            SocketAddr::new(address.to_canonical(), port),
        )
    };
    c_int::from(match c_int::from(protocol) {
        libc::IPPROTO_TCP => route.tcp(address),
        libc::IPPROTO_UDP => route.udp(address),
        _ => false,
    })
}

impl Binding {
    fn new(route: Route, diagnostic: bool, restricted: bool) -> io::Result<Self> {
        use taomni_browser_routing::portable::ProxyKind;
        let port = match (route, diagnostic, restricted) {
            (Route::AuthenticatedRelay(port), false, true) if port >= 1024 => port,
            (Route::NativeProxy(ProxyKind::Http, peer), true, false)
                if peer.ip() == std::net::Ipv4Addr::LOCALHOST && peer.port() >= 1024 =>
            {
                peer.port()
            }
            _ => return Err(denied()),
        };
        Ok(Self {
            port,
            diagnostic: u16::from(diagnostic),
        })
    }
}

unsafe extern "C" {
    fn tao_mac_diagnostic_supported() -> c_int;
    fn tao_mac_admit(group: c_int, app: *const c_char) -> c_int;
    fn tao_mac_sample(
        group: c_int,
        app: *const c_char,
        binding: *const Binding,
        native: *const Native,
        result: *mut Sample,
        capacity: c_int,
    ) -> c_int;
    fn tao_mac_retired(app: *const c_char) -> c_int;
}

pub(super) fn supported() -> bool {
    // SAFETY: reads the caller's own OS sandbox status, without pointers.
    unsafe { tao_mac_diagnostic_supported() == 1 }
}

fn bundle(base: &Path) -> io::Result<CString> {
    CString::new(base.join(APP).as_os_str().as_encoded_bytes()).map_err(|_| denied())
}

pub(in crate::pages) fn verify_retired(base: &Path) -> io::Result<()> {
    let apps = [bundle(base)?, bundle(&base.join(MAC_DIAGNOSTIC))?];
    let until = Instant::now() + Duration::from_secs(4);
    while Instant::now() < until {
        // SAFETY: both literal canonical app paths remain NUL terminated
        // through the check. Never retire one while a sibling survives.
        if apps
            .iter()
            .all(|app| unsafe { tao_mac_retired(app.as_ptr()) == 1 })
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(denied())
}

pub(in crate::pages) struct Guard {
    group: i32,
    app: CString,
    binding: Binding,
    native: Option<DesktopRoute>,
    intents: BTreeMap<u8, u32>,
    observed: BTreeMap<(i32, u64), u8>,
    required: BTreeSet<(i32, u64)>,
    ready: bool,
}

impl Guard {
    pub fn attach(
        _: &UnixStream,
        route: Route,
        pid: u32,
        base: &Path,
        diagnostic: bool,
        restricted: bool,
    ) -> io::Result<Self> {
        let (binding, native) = if diagnostic || restricted {
            (Binding::new(route, diagnostic, restricted)?, None)
        } else {
            (Binding::default(), Some(DesktopRoute::new(route)?))
        };
        let group = i32::try_from(pid).map_err(|_| denied())?;
        let app = if diagnostic {
            bundle(&base.join(MAC_DIAGNOSTIC))?
        } else {
            bundle(base)?
        };
        // SAFETY: this is the exact single-use app path verified on install.
        if group <= 1 || unsafe { tao_mac_admit(group, app.as_ptr()) } != 1 {
            return Err(denied());
        }
        Ok(Self {
            group,
            app,
            binding,
            native,
            intents: BTreeMap::new(),
            observed: BTreeMap::new(),
            required: BTreeSet::new(),
            ready: false,
        })
    }
    pub fn current(&self) -> bool {
        unsafe { libc::getpgid(self.group) == self.group }
    }
    pub fn context(&self) -> io::Result<()> {
        self.current().then_some(()).ok_or_else(denied)
    }
    pub fn intent(&mut self, role: u8) -> io::Result<()> {
        if !b"gnsrav".contains(&role) || self.binding.diagnostic != 0 && b"av".contains(&role) {
            return Err(denied());
        }
        let count = self.intents.entry(role).or_default();
        *count = count.checked_add(1).ok_or_else(denied)?;
        if *count > 512 || *count > 1 && b"gn".contains(&role) {
            return Err(denied());
        }
        Ok(())
    }
    pub fn activate(&mut self) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(4);
        let mut last = denied();
        while Instant::now() < until && self.current() {
            match self.audit() {
                Ok(()) => {
                    self.ready = true;
                    return Ok(());
                }
                Err(error) => last = error,
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err(last)
    }
    pub fn audit(&mut self) -> io::Result<()> {
        if let Some(route) = &self.native {
            route.verify()?;
        }
        let mut values = [Sample::default(); 256];
        let native = self.native.as_ref().map(|route| Native {
            route: std::ptr::from_ref(route).cast(),
            peer: check_peer,
        });
        // SAFETY: layout and capacity match native/macos/census.c. The
        // native sampler borrows this buffer only for the duration of the call.
        let n = unsafe {
            tao_mac_sample(
                self.group,
                self.app.as_ptr(),
                &self.binding,
                native.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                values.as_mut_ptr(),
                256,
            )
        };
        if !(1..=256).contains(&n) {
            // Fixed categories only. This receipt must never contain an
            // argument, executable path, network peer or process identifier.
            return Err(io::Error::other(match n {
                -1 => "browser-apple-process-list",
                -2 => "browser-apple-sandbox-api",
                -3 => "browser-apple-lineage",
                -4 => "browser-apple-helper-role",
                -5 => "browser-apple-helper-image",
                -6 => "browser-apple-sockets",
                -7 => "browser-apple-process-replaced",
                -8 => "browser-apple-helper-sandbox",
                -9 => "browser-apple-helper-write",
                -10 => "browser-apple-fd-changed",
                -11 => "browser-apple-fd-denied",
                -12 => "browser-apple-fd-list",
                -13 => "browser-apple-socket-role",
                -14 => "browser-apple-tcp-listener",
                -15 => "browser-apple-socket-kind",
                -16 => "browser-apple-tcp-peer",
                -17 => "browser-apple-udp-peer",
                -18 => "browser-apple-relay-peer",
                -19 => "browser-apple-socket-address",
                -20 => "browser-apple-tcp-no-peer",
                _ => "browser-apple-process-count",
            }));
        }
        let mut required = BTreeSet::new();
        let mut roles = BTreeSet::new();
        for v in &values[..n as usize] {
            let key = (v.pid, v.birth);
            let tag = u8::try_from(v.role).map_err(|_| denied())?;
            if !b"bgnsrav".contains(&tag)
                || !roles.insert(tag) && b"bgn".contains(&tag)
                || v.birth == 0
                || self.observed.insert(key, tag).is_some_and(|r| r != tag)
            {
                return Err(io::Error::other("browser-apple-duplicate-role"));
            }
            if b"bgn".contains(&tag) {
                required.insert(key);
            }
        }
        if required.len() != 3
            || !self.required.is_subset(&required)
            || !self.ready && !roles.contains(&b'r')
        {
            return Err(io::Error::other("browser-apple-required-process"));
        }
        self.required = required;
        Ok(())
    }
    pub(super) fn network(&self, port: u16) -> io::Result<(i32, CString, i32, u64)> {
        if !self.ready
            || !self.current()
            || self.binding.diagnostic != 1
            || self.binding.port != port
            || self.intents.get(&b'n') != Some(&1)
        {
            return Err(denied());
        }
        let mut networks = self
            .required
            .iter()
            .filter(|&key| self.observed.get(key) == Some(&b'n'));
        let &(pid, birth) = networks.next().ok_or_else(denied)?;
        if networks.next().is_some() {
            return Err(denied());
        }
        Ok((self.group, self.app.clone(), pid, birth))
    }

    pub fn complete(&self, closed: u32) -> io::Result<()> {
        if !self.ready || (closed == 0) != (self.binding.diagnostic == 1) {
            return Err(denied());
        }
        for tag in b"gnsrav" {
            if self.intents.get(tag).copied().unwrap_or_default() as usize
                != self.observed.values().filter(|v| **v == *tag).count()
            {
                return Err(denied());
            }
        }
        Ok(())
    }
    pub fn finish(&mut self) -> io::Result<serde_json::Value> {
        let counts: Vec<_> = b"zgnsrav"
            .iter()
            .map(|&tag| {
                [
                    self.intents.get(&tag).copied().unwrap_or_default(),
                    self.observed.values().filter(|v| **v == tag).count() as u32,
                ]
            })
            .collect();
        Ok(serde_json::json!({"intent":counts}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taomni_browser_routing::portable::ProxyKind;

    #[test]
    fn darwin_descriptor_snapshot_separates_unbound_listening_connected_and_stale_sockets() {
        use std::{
            net::{TcpListener, TcpStream},
            os::fd::{AsRawFd, FromRawFd, OwnedFd},
        };
        unsafe extern "C" {
            fn tao_mac_socket(
                pid: libc::pid_t,
                fd: c_int,
                role: c_int,
                binding: *const Binding,
                native: *const Native,
                source: u16,
                matches: *mut c_int,
            ) -> c_int;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = listener.local_addr().unwrap();
        let proxy = DesktopRoute::new(Route::NativeProxy(ProxyKind::Http, peer)).unwrap();
        let binding = Binding {
            port: peer.port(),
            diagnostic: 1,
        };
        let native = Native {
            route: std::ptr::from_ref(&proxy).cast(),
            peer: check_peer,
        };
        let sample = |fd, role: u8, source, ordinary| {
            let mut matches = 0;
            let route = if ordinary {
                std::ptr::from_ref(&native)
            } else {
                std::ptr::null()
            };
            // SAFETY: the descriptor snapshot and the callback borrow the
            // same live Rust route and initialized count for this call.
            let status = unsafe {
                tao_mac_socket(
                    libc::getpid(),
                    fd,
                    role.into(),
                    &binding,
                    route,
                    source,
                    &mut matches,
                )
            };
            (status, matches)
        };
        // SAFETY: socket creates an owned descriptor on success.
        let raw = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
        assert!(raw >= 0);
        // SAFETY: the previous call returned the sole descriptor owner.
        let inert = unsafe { OwnedFd::from_raw_fd(raw) };
        assert_eq!(sample(inert.as_raw_fd(), b'n', 0, true), (1, 0));
        assert_eq!(sample(inert.as_raw_fd(), b'n', 0, false), (-18, 0));
        assert_eq!(sample(inert.as_raw_fd(), b'r', 0, true), (-13, 0));
        assert_eq!(sample(listener.as_raw_fd(), b'n', 0, true), (-14, 0));
        let client = TcpStream::connect(peer).unwrap();
        let (server, source) = listener.accept().unwrap();
        let client_fd = client.as_raw_fd();
        assert_eq!(sample(client_fd, b'n', 0, true), (1, 0));
        assert_eq!(sample(client_fd, b'b', 0, true), (-13, 0));
        assert_eq!(sample(server.as_raw_fd(), b'n', 0, true), (-16, 0));
        assert_eq!(sample(client_fd, b'n', source.port(), false), (1, 1));
        assert_eq!(sample(client_fd, b'n', source.port(), true), (-18, 0));
        // A reused slot now containing a non-socket forces a fresh census.
        let file = std::fs::File::open("/dev/null").unwrap();
        assert_eq!(sample(file.as_raw_fd(), b'n', 0, true), (-10, 0));
    }

    #[test]
    fn metal_and_renderer_require_their_exact_images_in_the_selected_bundle() {
        unsafe extern "C" {
            fn tao_mac_expected_image(
                app: *const c_char,
                role: c_int,
                path: *const c_char,
            ) -> c_int;
        }
        for root in ["/lease", "/lease/diagnostic"] {
            let app = format!("{root}/taomni_browser.app");
            let base = CString::new(app.clone()).unwrap();
            let matches = |role: u8, path: &str| {
                let path = CString::new(path).unwrap();
                // SAFETY: both strings live through the synchronous comparison.
                unsafe { tao_mac_expected_image(base.as_ptr(), role.into(), path.as_ptr()) == 1 }
            };
            let helper = |suffix: &str| {
                let name = format!("taomni_browser Helper{suffix}");
                format!("{app}/Contents/Frameworks/{name}.app/Contents/MacOS/{name}")
            };
            let browser = format!("{app}/Contents/MacOS/taomni_browser");
            let ordinary = helper("");
            let renderer = helper(" (Renderer)");
            assert!(matches(b'b', &browser));
            assert!(matches(b'r', &renderer));
            assert!(!matches(b'r', &ordinary));
            assert!(!matches(b'b', &ordinary));
            assert!(!matches(b'?', &ordinary));
            for role in b"gnsav" {
                assert!(matches(*role, &ordinary));
                for wrong in [
                    &browser,
                    &renderer,
                    &helper(" (GPU)"),
                    &helper(" (Plugin)"),
                    &helper(" (Alerts)"),
                    &ordinary.replace("/lease/", "/another/"),
                    &format!("{ordinary}.other"),
                ] {
                    assert!(!matches(*role, wrong));
                }
            }
        }
    }

    #[test]
    fn sampled_apple_peer_cannot_expand_the_context_route() {
        let pinned = Route::NativeProxy(ProxyKind::Http, "127.0.0.1:8080".parse().unwrap());
        let proxy = DesktopRoute::new(pinned).unwrap();
        let direct = DesktopRoute::new(Route::NativeDirect).unwrap();
        let check = |route: &DesktopRoute, ip: [u8; 4], port: u16, protocol: c_int| {
            // SAFETY: pointers point to live inputs through the synchronous call.
            unsafe {
                check_peer(
                    std::ptr::from_ref(route).cast(),
                    4,
                    ip.as_ptr(),
                    port,
                    protocol as u16,
                )
            }
        };
        assert_eq!(check(&proxy, [127, 0, 0, 1], 8080, libc::IPPROTO_TCP), 1);
        assert_eq!(check(&proxy, [127, 0, 0, 1], 8081, libc::IPPROTO_TCP), 0);
        assert_eq!(check(&proxy, [8, 8, 8, 8], 443, libc::IPPROTO_TCP), 0);
        assert_eq!(check(&direct, [8, 8, 8, 8], 443, libc::IPPROTO_TCP), 1);
        assert_eq!(check(&direct, [127, 0, 0, 1], 1980, libc::IPPROTO_UDP), 0);
        assert_eq!(
            check(&direct, [169, 254, 169, 254], 443, libc::IPPROTO_TCP),
            0
        );
        assert_eq!(check(&direct, [8, 8, 8, 8], 443, libc::IPPROTO_ICMP), 0);
    }

    #[test]
    fn independent_modes_never_borrow_each_others_route() {
        assert_eq!(std::mem::size_of::<Binding>(), 4);
        let relay = Route::AuthenticatedRelay(40500);
        let direct = Route::NativeDirect;
        let proxy = Route::NativeProxy(ProxyKind::Http, "[::1]:8888".parse().unwrap());
        for route in [relay, direct, proxy] {
            assert!(Binding::new(route, true, true).is_err());
            assert!(Binding::new(route, false, false).is_err());
        }
        assert!(Binding::new(relay, true, false).is_err());
        assert!(Binding::new(direct, false, true).is_err());
        assert!(Binding::new(proxy, false, true).is_err());
        let ordinary = Binding::new(relay, false, true).unwrap();
        assert_eq!((ordinary.port, ordinary.diagnostic), (40500, 0));
        assert!(Binding::new(direct, true, false).is_err());
        assert!(Binding::new(proxy, true, false).is_err());
        let listener = "127.0.0.1:38209".parse().unwrap();
        let local = Route::NativeProxy(ProxyKind::Http, listener);
        let diagnostic = Binding::new(local, true, false).unwrap();
        assert_eq!((diagnostic.port, diagnostic.diagnostic), (38209, 1));
        assert!(Binding::new(local, false, true).is_err());
        assert!(
            Binding::new(Route::NativeProxy(ProxyKind::Socks5, listener), true, false).is_err()
        );
    }
}
