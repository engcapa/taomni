use super::*;
use taomni_browser_routing::portable::ProxyKind;

#[test]
fn duplicate_bootstrap_intents_are_never_admitted_or_counted_as_observed_children() {
    for (role, name, index) in [
        (b'g', "browser-apple-gpu-relaunch", 1),
        (b'n', "browser-apple-network-relaunch", 2),
    ] {
        let mut guard = Guard {
            group: 0,
            app: CString::default(),
            binding: Binding::default(),
            native: None,
            intents: BTreeMap::new(),
            observed: BTreeMap::new(),
            required: BTreeSet::new(),
            ready: false,
        };
        guard.intent(role).unwrap();
        assert_eq!(guard.intent(role).unwrap_err().to_string(), name);
        assert_eq!(
            guard.finish().unwrap()["intent"][index],
            serde_json::json!([2, 0])
        );
        assert!(guard.complete(1).is_err());
        assert!(guard.intent(b'?').is_err());
        guard.binding.diagnostic = 1;
        assert!(guard.intent(b'a').is_err());
        assert!(guard.intent(b'v').is_err());
    }
}

#[test]
fn darwin_descriptor_snapshot_separates_unbound_listening_connected_and_stale_sockets() {
    use std::{
        net::{TcpListener, TcpStream, UdpSocket},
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
    assert_eq!(sample(inert.as_raw_fd(), b'n', 0, false), (-37, 0));
    assert_eq!(sample(inert.as_raw_fd(), b'r', 0, true), (-13, 0));
    assert_eq!(sample(listener.as_raw_fd(), b'n', 0, true), (-14, 0));
    assert_eq!(sample(listener.as_raw_fd(), b'n', 0, false), (-14, 0));
    let client = TcpStream::connect(peer).unwrap();
    let (server, source) = listener.accept().unwrap();
    let client_fd = client.as_raw_fd();
    assert_eq!(sample(client_fd, b'n', 0, true), (1, 0));
    assert_eq!(sample(client_fd, b'b', 0, true), (-13, 0));
    assert_eq!(sample(server.as_raw_fd(), b'n', 0, true), (-16, 0));
    assert_eq!(sample(server.as_raw_fd(), b'n', 0, false), (-39, 0));
    assert_eq!(sample(client_fd, b'n', source.port(), false), (1, 1));
    assert_eq!(sample(client_fd, b'n', source.port(), true), (-18, 0));
    for host in ["127.0.0.1", "::1"] {
        let udp = UdpSocket::bind((host, 0)).unwrap();
        assert_eq!(sample(udp.as_raw_fd(), b'n', 0, true), (1, 0));
        assert_eq!(sample(udp.as_raw_fd(), b'n', 0, false), (-34, 0));
        // No payload. Check the actual Darwin PCB, including byte order.
        udp.connect((host, 1980)).unwrap();
        assert_eq!(sample(udp.as_raw_fd(), b'n', 0, true), (UDP_LOOPBACK, 0));
        assert_eq!(sample(udp.as_raw_fd(), b'n', 0, false), (-35, 0));
        let dns_port = UdpSocket::bind((host, 0)).unwrap();
        dns_port.connect((host, 53)).unwrap();
        assert_eq!(
            sample(dns_port.as_raw_fd(), b'n', 0, true),
            (UDP_DNS_PORT, 0)
        );
    }
    // A reused slot now containing a non-socket forces a fresh census.
    let file = std::fs::File::open("/dev/null").unwrap();
    assert_eq!(sample(file.as_raw_fd(), b'n', 0, true), (-10, 0));
}

#[test]
fn metal_and_renderer_require_their_exact_images_in_the_selected_bundle() {
    unsafe extern "C" {
        fn tao_mac_image_status(app: *const c_char, role: c_int, path: *const c_char) -> c_int;
    }
    for root in ["/lease", "/lease/diagnostic"] {
        let app = format!("{root}/taomni_browser.app");
        let base = CString::new(app.clone()).unwrap();
        let status = |role: u8, path: &str| {
            let path = CString::new(path).unwrap();
            // SAFETY: both strings live through the synchronous comparison.
            unsafe { tao_mac_image_status(base.as_ptr(), role.into(), path.as_ptr()) }
        };
        let matches = |role: u8, path: &str| status(role, path) == 1;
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
        assert_eq!(status(b'b', &ordinary), -44);
        assert_eq!(status(b'b', "/other"), -21);
        assert_eq!(status(b'b', &browser.to_ascii_uppercase()), -41);
        assert_eq!(status(b'b', &format!("/System/Volumes/Data{browser}")), -42);
        assert_eq!(status(b'b', &format!("/other{browser}")), -43);
        assert_eq!(status(b'r', &ordinary), -22);
        assert_eq!(status(b'r', &renderer.replace("/lease/", "/another/")), -23);
        assert_eq!(status(b'g', &helper(" (GPU)")), -24);
        for (role, expected) in [
            (b'g', -25),
            (b'n', -26),
            (b's', -27),
            (b'a', -28),
            (b'v', -28),
        ] {
            assert_eq!(status(role, &renderer), expected);
        }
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
    for (ip, port, expected) in [
        ([127, 0, 0, 1], 1980, UDP_LOOPBACK),
        ([8, 8, 8, 8], 53, UDP_DNS_PORT),
        ([127, 0, 0, 1], 53, UDP_DNS_PORT),
        ([8, 8, 8, 8], 22, UDP_UNSAFE_PORT),
        ([224, 0, 0, 251], 5353, UDP_MULTICAST),
        ([169, 254, 169, 254], 53, UDP_RESERVED),
        ([0, 0, 0, 0], 443, UDP_RESERVED),
    ] {
        for route in [&direct, &proxy] {
            assert!(!route.udp((ip, port).into()));
            assert_eq!(check(route, ip, port, libc::IPPROTO_UDP), expected);
            let mapped = std::net::Ipv4Addr::from(ip).to_ipv6_mapped().octets();
            // SAFETY: the callback borrows this 16-byte address and live route.
            let result = unsafe {
                check_peer(
                    std::ptr::from_ref(route).cast(),
                    6,
                    mapped.as_ptr(),
                    port,
                    libc::IPPROTO_UDP as u16,
                )
            };
            assert_eq!(result, expected);
        }
    }
    assert_eq!(check(&direct, [8, 8, 8, 8], 443, libc::IPPROTO_UDP), 1);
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
    assert!(Binding::new(Route::NativeProxy(ProxyKind::Socks5, listener), true, false).is_err());
}
