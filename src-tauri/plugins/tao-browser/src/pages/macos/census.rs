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

// Negative codes describe an existing veto only. The destination port
// does not establish DNS use, payload delivery or an attempted proxy bypass.
const UDP_DNS_PORT: c_int = -29;
const UDP_UNSAFE_PORT: c_int = -30;
const UDP_MULTICAST: c_int = -31;
const UDP_RESERVED: c_int = -32;
const UDP_LOOPBACK: c_int = -33;

fn rejected_udp(address: std::net::SocketAddr) -> c_int {
    use taomni_browser_routing::browser_web;
    if address.ip().is_multicast() {
        UDP_MULTICAST
    } else if browser_web::reserved_ip(address.ip()) {
        UDP_RESERVED
    } else if address.port() == 53 {
        UDP_DNS_PORT
    } else if browser_web::UNSAFE_PORTS
        .binary_search(&address.port())
        .is_ok()
    {
        UDP_UNSAFE_PORT
    } else if address.ip().is_loopback() {
        UDP_LOOPBACK
    } else {
        0
    }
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
    match c_int::from(protocol) {
        libc::IPPROTO_TCP => c_int::from(route.tcp(address)),
        libc::IPPROTO_UDP if route.udp(address) => 1,
        libc::IPPROTO_UDP => rejected_udp(address),
        _ => 0,
    }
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
        if *count > 1 && b"gn".contains(&role) {
            // A second intent is a veto even before the first census. It
            // proves neither a helper crash nor a missing Metal device.
            return Err(io::Error::other(if role == b'g' {
                "browser-apple-gpu-relaunch"
            } else {
                "browser-apple-network-relaunch"
            }));
        }
        if *count > 512 {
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
                -21 => "browser-apple-browser-image",
                -22 => "browser-apple-renderer-used-normal-helper",
                -23 => "browser-apple-renderer-image",
                -24 => "browser-apple-metal-used-gpu-helper",
                -25 => "browser-apple-gpu-image",
                -26 => "browser-apple-network-image",
                -27 => "browser-apple-storage-image",
                -28 => "browser-apple-media-image",
                UDP_DNS_PORT => "browser-apple-udp-dns-port",
                UDP_UNSAFE_PORT => "browser-apple-udp-unsafe-port",
                UDP_MULTICAST => "browser-apple-udp-multicast",
                UDP_RESERVED => "browser-apple-udp-reserved-address",
                UDP_LOOPBACK => "browser-apple-udp-loopback-control",
                -34 => "browser-apple-relay-udp-no-peer",
                -35 => "browser-apple-relay-udp-peer",
                -36 => "browser-apple-relay-family",
                -37 => "browser-apple-relay-tcp-no-peer",
                -38 => "browser-apple-relay-tcp-address",
                -39 => "browser-apple-relay-tcp-port",
                -40 => "browser-apple-image-length",
                -41 => "browser-apple-image-case",
                -42 => "browser-apple-image-volume",
                -43 => "browser-apple-image-other-bundle",
                -44 => "browser-apple-image-other-entry",
                -45 => "browser-apple-image-unstable",
                -46 => "browser-apple-image-metadata",
                -47 => "browser-apple-image-clone-path",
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
mod tests;
