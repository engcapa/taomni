use super::super::Pages;
use super::*;

struct NeverLaunch(Uuid);

impl Supervisor for NeverLaunch {
    fn current(&self, generation: Uuid) -> bool {
        generation == self.0
    }
    fn application(&self) -> AppPolicy<'_> {
        AppPolicy::Unavailable
    }
    fn launch(&self, _: &mut Job, _: Launch<'_>) -> io::Result<Attached> {
        panic!("stale, unpaired or unavailable routes must never launch")
    }
}

#[test]
fn native_binding_requires_the_sdk_generation_and_cannot_be_replaced() {
    let generation = Uuid::new_v4();
    let mut pages = Pages::blocked(generation);
    let bind = |id| Arc::new(Windows(Arc::new(NeverLaunch(id))));
    assert!(pages.bind(bind(Uuid::new_v4())).is_err());
    assert!(!pages.ready());
    pages.bind(bind(generation)).unwrap();
    assert!(pages.ready());
    assert_eq!(pages.route(&Network::Direct).unwrap(), "direct");
    assert!(pages.route(&Network::Application).is_err());
    assert!(pages.route(&Network::Reconfigure).is_err());
    assert!(pages.bind(bind(generation)).is_err());
}

#[test]
fn approve_only_sends_the_local_ephemeral_ticket_and_never_the_upstream() {
    let mut packet = vec![];
    approve(&mut packet, &Egress::Direct).unwrap();
    assert_eq!(packet, b"G");
    for kind in ["http", "socks5"] {
        let route = Route::Proxy {
            kind,
            host: "127.0.0.1",
            port: 34567,
            username: "fixture-user",
            password: "fixture-password",
        };
        let egress = Egress::start(&route).unwrap();
        packet.clear();
        approve(&mut packet, &egress).unwrap();
        assert_eq!(packet.len(), 97);
        assert!(packet[0] == b'G' && packet[1..].iter().all(u8::is_ascii_hexdigit));
        let Egress::Relay(proxy) = &egress else {
            panic!("missing relay")
        };
        let realm = format!(
            "{RELAY_REALM_PREFIX}{}",
            std::str::from_utf8(&packet[1..33]).unwrap()
        );
        let (user, pass) = egress
            .challenge(true, "127.0.0.1", proxy.addr().port(), "basic", &realm)
            .unwrap();
        assert!(packet[33..65] == *user.as_bytes() && packet[65..] == *pass.as_bytes());
        assert!(
            egress
                .challenge(false, "127.0.0.1", proxy.addr().port(), "basic", &realm)
                .is_none()
        );
        let mut short = [0; 15];
        assert!(approve(&mut &mut short[..], &egress).is_err());
        use zeroize::Zeroize;
        short.zeroize();
        packet.zeroize();
    }
}

#[test]
fn ordinary_supervisors_cannot_admit_diagnostics_or_convert_a_failed_launch() {
    let host = Windows(Arc::new(NeverLaunch(Uuid::new_v4())));
    assert_eq!(
        host.diagnostic_blocked(&Network::Direct),
        Some("appcontainer-bootstrap-required")
    );
    assert_eq!(
        host.capabilities()["sandboxDiagnostic"]["state"],
        "unsupported"
    );
}

#[test]
fn desktop_datagrams_do_not_require_an_isolated_comparison_peer() {
    struct Transport {
        native: bool,
        datagrams: bool,
    }
    impl Supervisor for Transport {
        fn current(&self, _: Uuid) -> bool {
            true
        }
        fn native_network(&self) -> bool {
            self.native
        }
        fn datagrams(&self) -> bool {
            self.datagrams
        }
        fn application(&self) -> AppPolicy<'_> {
            AppPolicy::Unavailable
        }
        fn launch(&self, _: &mut Job, _: Launch<'_>) -> io::Result<Attached> {
            panic!("status must not start an engine")
        }
    }
    let unknown = serde_json::json!({"state":"unknown","reason":"awaiting-engine-receipts"});
    let restricted = serde_json::json!({"state":"unsupported","reason":"requires-packet-filter"});
    let tcp_only =
        serde_json::json!({"state":"unsupported","reason":"requires-registered-peer-and-wfp"});
    for native in [false, true] {
        for datagrams in [false, true] {
            let host = Windows(Arc::new(Transport { native, datagrams }));
            let caps = host.capabilities();
            assert_eq!(
                &caps["nativeDirect"],
                if native { &unknown } else { &restricted }
            );
            let expected = match (native, datagrams) {
                (false, _) => &restricted,
                (true, false) => &tcp_only,
                (true, true) => &unknown,
            };
            for key in ["webRtc", "webTransport"] {
                assert_eq!(&caps[key], expected);
            }
            assert_eq!(caps["sandboxDiagnostic"]["state"], "unsupported");
        }
    }
}

#[test]
fn a_quarantined_owner_still_binds_the_settings_host_but_cannot_start_an_engine() {
    struct Quarantined(Uuid);
    impl Supervisor for Quarantined {
        fn current(&self, generation: Uuid) -> bool {
            generation == self.0
        }
        fn profile_blocked(&self) -> bool {
            true
        }
        fn application(&self) -> AppPolicy<'_> {
            AppPolicy::Unavailable
        }
        fn launch(&self, _: &mut Job, _: Launch<'_>) -> io::Result<Attached> {
            panic!("unverified owners must never launch a process")
        }
    }
    let generation = Uuid::new_v4();
    let mut pages = Pages::blocked(generation);
    pages
        .bind(Arc::new(Windows(Arc::new(Quarantined(generation)))))
        .unwrap();
    assert!(!pages.ready());
    assert_eq!(pages.blocked_reason(), Some("browser-profile-quarantined"));
    assert_eq!(pages.route(&Network::Direct).unwrap(), "blocked");
}
