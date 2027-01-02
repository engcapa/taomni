//! A private, dynamic WFP sublayer for a single locked copy of the CEF
//! executable. A policy is committed *before* CreateProcess, never inferred
//! from a later IP Helper sample. No persistent objects, provider installation,
//! elevation, or change to the rules for any other application.
use super::{Runtime, failed, job};
use crate::pages::bootstrap::Route;
use crate::pages::bootstrap::desktop::DesktopRoute;
use std::{
    collections::BTreeMap,
    io,
    net::{IpAddr, SocketAddr},
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
};
use taomni_browser_routing::public_web;
use windows_sys::{
    Win32::{Foundation::HANDLE, NetworkManagement::WindowsFilteringPlatform::*},
    core::GUID,
};
mod rules;
use rules::{Plan, Rule};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Authority {
    Http3,
    Ice,
    Turn,
}

/// The comparison pack owns both endpoints and correlates the packet trace
/// with their server receipts. A port or an endpoint alone cannot prove that
/// the allowed protocol ran. Runtime input can never register a new peer.
#[derive(Clone)]
pub(super) struct Peers(BTreeMap<SocketAddr, Authority>);

impl Peers {
    fn parse(value: &str) -> Option<Self> {
        let mut peers = BTreeMap::new();
        for item in value.split(',') {
            let (kind, address) = item.split_once('@')?;
            let protocol = match kind {
                "h3" => Authority::Http3,
                "ice" => Authority::Ice,
                "turn" => Authority::Turn,
                _ => return None,
            };
            let addr = address.parse::<SocketAddr>().ok()?;
            if peers.len() >= 32
                || addr.to_string() != address
                || addr.ip().to_canonical() != addr.ip()
                || !public_web::public_ip(addr.ip())
                || matches!(addr, SocketAddr::V6(a) if a.scope_id() != 0 || a.flowinfo() != 0)
                || !matches!(addr.port(), 443 | 1024..)
                || peers.insert(addr, protocol).is_some()
            {
                return None;
            }
        }
        for kind in [Authority::Http3, Authority::Ice, Authority::Turn] {
            if !peers.values().any(|&a| a == kind) {
                return None;
            }
        }
        Some(Self(peers))
    }

    pub(super) fn installed(qa: bool) -> Option<Self> {
        if !qa || cfg!(feature = "windows-cef-release") {
            return None;
        }
        let enrolled = option_env!("TAOMNI_CEF_DATAGRAM_AUTHORITIES");
        if cfg!(feature = "windows-cef-comparison")
            && option_env!("TAOMNI_CEF_WEB_COMPARISON") == Some("tcp-only")
            && enrolled.is_none()
        {
            // No lab peers belong in the public web run. Keep native CEF
            // routing and DNS, with an explicit block on all UDP traffic.
            return Some(Self(BTreeMap::new()));
        }
        Self::parse(enrolled?)
    }

    pub(super) fn datagrams(&self) -> bool {
        !self.0.is_empty()
    }
}

pub(super) enum Boundary {
    Restricted(u16),
    // The installed standard AppContainer uses the private request
    // context, without a WFP provider or a QA datagram registration.
    Desktop(DesktopRoute),
    Native(Guard),
    Diagnostic { guard: Guard, stage: Stage },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Sealed,
    Visible,
    Retired,
}

impl Stage {
    fn next(self, next: Self) -> io::Result<()> {
        match (self, next) {
            (Self::Sealed, Self::Visible) | (Self::Visible, Self::Retired) => Ok(()),
            _ => Err(failed()),
        }
    }
}

impl Boundary {
    pub(super) fn child(&self, role: u8, arguments: &[String]) -> io::Result<()> {
        let native = matches!(self, Self::Desktop(_) | Self::Native(_));
        let mut marker = false;
        for arg in arguments {
            if arg.starts_with("--tao-native-transport") {
                if marker || arg != "--tao-native-transport" || !native || role != b'r' {
                    return Err(failed());
                }
                marker = true;
            }
            if ["--proxy-", "--no-proxy-server", "--enable-quic"]
                .iter()
                .any(|prefix| arg.starts_with(prefix))
                || native
                    && [
                        "--disable-quic",
                        "--host-resolver-rules",
                        "--force-webrtc-ip-handling-policy",
                    ]
                    .iter()
                    .any(|prefix| arg.starts_with(prefix))
            {
                return Err(failed());
            }
        }
        if marker != (native && role == b'r') {
            return Err(failed());
        }
        Ok(())
    }

    pub(super) fn sealed(runtime: &Runtime, route: Route) -> io::Result<Self> {
        let guard = Guard::diagnostic(runtime, route, Stage::Sealed)?;
        Ok(Self::Diagnostic {
            guard,
            stage: Stage::Sealed,
        })
    }

    pub(super) fn transition(&mut self, runtime: &Runtime, next: Stage) -> io::Result<()> {
        let Self::Diagnostic { guard, stage } = self else {
            return Err(failed());
        };
        stage.next(next)?;
        guard.verify()?;
        // Open the new dynamic session and read back each filter before
        // closing the prior session. A block wins over a soft permit in any
        // other sublayer. Neither direction ever has an unfiltered interval.
        let replacement = Guard::diagnostic(runtime, guard.route, next)?;
        *guard = replacement;
        *stage = next;
        guard.verify()
    }

    pub(super) fn endpoint(&self) -> Option<SocketAddr> {
        match self {
            Self::Restricted(port) => Some(([127, 0, 0, 1], *port).into()),
            Self::Desktop(route) => route.endpoint(),
            Self::Native(guard) | Self::Diagnostic { guard, .. } => guard.route.endpoint(),
        }
    }
    pub(super) fn verify(&self) -> io::Result<()> {
        match self {
            Self::Restricted(port) if *port >= 1024 => Ok(()),
            Self::Desktop(route) => route.verify(),
            Self::Native(guard) | Self::Diagnostic { guard, .. } => guard.verify(),
            _ => Err(failed()),
        }
    }
}

struct Engine(HANDLE);
// SAFETY: WFP engine handles are process-local. The single Watch owner uses
// its mutex to serialize all calls, including closing the dynamic session.
unsafe impl Send for Engine {}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: one successful engine open, no detached calls. Closing
        // aborts an uncommitted transaction and retires the dynamic filters.
        unsafe { FwpmEngineClose0(self.0) };
    }
}

struct Block<T>(*mut T);
impl<T> Drop for Block<T> {
    fn drop(&mut self) {
        // SAFETY: FwpmGetAppIdFromFileName0 and FwpmFilterGetById0 allocate
        // the returned data. The API frees all its nested allocations.
        if !self.0.is_null() {
            unsafe { FwpmFreeMemory0((&raw mut self.0).cast()) };
        }
    }
}

pub(super) struct Guard {
    engine: Engine,
    key: GUID,
    route: Route,
    installed: Vec<(u64, GUID, u32)>,
}

fn required(status: u32) -> io::Result<()> {
    if status != 0 {
        super::observation::wfp(status);
        Err(io::Error::other("browser-wfp-unavailable"))
    } else {
        Ok(())
    }
}

fn same(a: GUID, b: GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

impl Guard {
    pub(super) fn install(runtime: &Runtime, route: Route, peers: &Peers) -> io::Result<Self> {
        let plan = Plan::build(route, peers, crate::pages::bootstrap::WebScope::Browser)?;
        Self::apply(&runtime.directory, route, plan, false, false)
    }

    fn diagnostic(runtime: &Runtime, route: Route, stage: Stage) -> io::Result<Self> {
        Self::apply(
            &runtime.directory,
            route,
            Plan::diagnostic(route, stage)?,
            true,
            false,
        )
    }

    // Exercise the same BFE access checks without ever committing a filter
    // on the shared installation. The real launch always gets a unique copy.
    pub(super) fn eligible(install: &std::path::Path) -> bool {
        static PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *PROBE.get_or_init(|| {
            let route = Route::NativeDirect;
            Plan::diagnostic(route, Stage::Sealed)
                .and_then(|plan| Self::apply(&install.join("runtime"), route, plan, true, true))
                .is_ok()
        })
    }

    fn apply(
        directory: &std::path::Path,
        route: Route,
        plan: Plan,
        diagnostic: bool,
        probe: bool,
    ) -> io::Result<Self> {
        let exe = job::local_name(&directory.join("taomni_browser.exe"))?;
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        super::observation::stage("wfp-engine");
        let mut app = Block::<FWP_BYTE_BLOB>(null_mut());
        let key = GUID::from_u128(uuid::Uuid::new_v4().as_u128());
        let mut name: Vec<u16> = "Tao Browser • isolated engine\0".encode_utf16().collect();
        let display = FWPM_DISPLAY_DATA0 {
            name: name.as_mut_ptr(),
            description: null_mut(),
        };
        let session = FWPM_SESSION0 {
            flags: FWPM_SESSION_FLAG_DYNAMIC,
            displayData: display,
            txnWaitTimeoutInMSec: 1500,
            ..Default::default()
        };
        let layer = FWPM_SUBLAYER0 {
            subLayerKey: key,
            displayData: display,
            weight: 1,
            ..Default::default()
        };
        let mut raw: HANDLE = null_mut();
        // SAFETY: the terminated path names the locked, unique runtime copy.
        // Pass current process credentials and RPC_C_AUTHN_WINNT to local BFE.
        unsafe {
            required(FwpmGetAppIdFromFileName0(path.as_ptr(), &mut app.0))?;
            if app.0.is_null() || (*app.0).size == 0 || (*app.0).data.is_null() {
                return Err(failed());
            }
            required(FwpmEngineOpen0(null(), 10, null(), &session, &mut raw))?;
        }
        let mut guard = Self {
            engine: Engine(raw),
            key,
            route,
            installed: vec![],
        };
        // SAFETY: session and display buffers remain live through commit.
        unsafe {
            required(FwpmTransactionBegin0(raw, 0))?;
            required(FwpmSubLayerAdd0(raw, &layer, null_mut()))?;
        }
        super::observation::stage("wfp-rules");
        for rule in plan.0 {
            let layer = if rule.v6 {
                FWPM_LAYER_ALE_AUTH_CONNECT_V6
            } else {
                FWPM_LAYER_ALE_AUTH_CONNECT_V4
            };
            guard.install_rule(display, app.0, rule, layer)?;
        }
        if diagnostic {
            for layer in [
                FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
                FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
                FWPM_LAYER_ALE_AUTH_LISTEN_V4,
                FWPM_LAYER_ALE_AUTH_LISTEN_V6,
            ] {
                guard.install_rule(display, app.0, Rule::block(false), layer)?;
            }
        }
        if probe {
            // SAFETY: exactly this uncommitted private transaction.
            unsafe { required(FwpmTransactionAbort0(raw))? };
            return Ok(guard);
        }
        // SAFETY: the session remains owned by this guard.
        super::observation::stage("wfp-commit");
        unsafe { required(FwpmTransactionCommit0(raw))? };
        guard.verify()?;
        Ok(guard)
    }

    fn install_rule(
        &mut self,
        display: FWPM_DISPLAY_DATA0,
        app: *mut FWP_BYTE_BLOB,
        rule: Rule,
        layer: GUID,
    ) -> io::Result<()> {
        let mut conditions = vec![FWPM_FILTER_CONDITION0 {
            fieldKey: FWPM_CONDITION_ALE_APP_ID,
            matchType: FWP_MATCH_EQUAL,
            conditionValue: FWP_CONDITION_VALUE0 {
                r#type: FWP_BYTE_BLOB_TYPE,
                Anonymous: FWP_CONDITION_VALUE0_0 { byteBlob: app },
            },
        }];
        if let Some(protocol) = rule.protocol {
            conditions.push(FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_IP_PROTOCOL,
                matchType: FWP_MATCH_EQUAL,
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_UINT8,
                    Anonymous: FWP_CONDITION_VALUE0_0 { uint8: protocol },
                },
            });
        }
        let mut ipv4 = FWP_V4_ADDR_AND_MASK::default();
        let mut ipv6 = FWP_V6_ADDR_AND_MASK::default();
        if let Some((host, bits)) = rule.prefix {
            let value = match host {
                IpAddr::V4(v) => {
                    ipv4.addr = u32::from(v);
                    ipv4.mask = u32::MAX << (32 - bits);
                    FWP_CONDITION_VALUE0 {
                        r#type: FWP_V4_ADDR_MASK,
                        Anonymous: FWP_CONDITION_VALUE0_0 {
                            v4AddrMask: &mut ipv4,
                        },
                    }
                }
                IpAddr::V6(v) => {
                    ipv6.addr = v.octets();
                    ipv6.prefixLength = bits;
                    FWP_CONDITION_VALUE0 {
                        r#type: FWP_V6_ADDR_MASK,
                        Anonymous: FWP_CONDITION_VALUE0_0 {
                            v6AddrMask: &mut ipv6,
                        },
                    }
                }
            };
            conditions.push(FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_IP_REMOTE_ADDRESS,
                matchType: FWP_MATCH_EQUAL,
                conditionValue: value,
            });
        }
        if let Some(port) = rule.port {
            conditions.push(FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_IP_REMOTE_PORT,
                matchType: if rule.high_ports {
                    FWP_MATCH_GREATER_OR_EQUAL
                } else {
                    FWP_MATCH_EQUAL
                },
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_UINT16,
                    Anonymous: FWP_CONDITION_VALUE0_0 { uint16: port },
                },
            });
        }
        let key = GUID::from_u128(uuid::Uuid::new_v4().as_u128());
        let action = if rule.permit {
            FWP_ACTION_PERMIT
        } else {
            FWP_ACTION_BLOCK
        };
        let entry = FWPM_FILTER0 {
            filterKey: key,
            subLayerKey: self.key,
            displayData: display,
            layerKey: layer,
            weight: FWP_VALUE0 {
                r#type: FWP_UINT8,
                Anonymous: FWP_VALUE0_0 { uint8: rule.weight },
            },
            numFilterConditions: conditions.len() as u32,
            filterCondition: conditions.as_mut_ptr(),
            // Soft permits are local to the private sublayer. Never clear
            // FWPS_RIGHT_ACTION_WRITE or override an operating-system block.
            action: FWPM_ACTION0 {
                r#type: action,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut id = 0;
        // SAFETY: all condition buffers live until this synchronous call returns.
        unsafe { required(FwpmFilterAdd0(self.engine.0, &entry, null_mut(), &mut id))? };
        if id == 0 {
            return Err(failed());
        }
        self.installed.push((id, key, action));
        Ok(())
    }

    fn verify(&self) -> io::Result<()> {
        if self.installed.is_empty() {
            return Err(failed());
        }
        for &(id, key, action) in &self.installed {
            let mut value = Block::<FWPM_FILTER0>(null_mut());
            // SAFETY: GetById0 allocates one filter on success. Only read
            // through the returned pointer before its unique Block drops.
            unsafe {
                required(FwpmFilterGetById0(self.engine.0, id, &mut value.0))?;
                if value.0.is_null()
                    || (*value.0).filterId != id
                    || !same((*value.0).filterKey, key)
                    || !same((*value.0).subLayerKey, self.key)
                    || (*value.0).action.r#type != action
                {
                    return Err(failed());
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_requires_an_unambiguous_native_renderer_and_no_route_overrides() {
        let desktop = Boundary::Desktop(DesktopRoute::new(Route::NativeDirect).unwrap());
        let restricted = Boundary::Restricted(38681);
        let marker = String::from("--tao-native-transport");
        assert!(desktop.child(b'r', std::slice::from_ref(&marker)).is_ok());
        assert!(desktop.child(b'n', &[]).is_ok());
        assert!(desktop.child(b'r', &[]).is_err());
        assert!(desktop.child(b'g', std::slice::from_ref(&marker)).is_err());
        assert!(
            restricted
                .child(b'r', std::slice::from_ref(&marker))
                .is_err()
        );
        for flag in [
            "--tao-native-transport",
            "--tao-native-transport=false",
            "--proxy-bypass-list=*",
            "--disable-quic",
            "--enable-quic",
            "--host-resolver-rules=MAP * ~NOTFOUND",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        ] {
            assert!(
                desktop
                    .child(b'r', &[marker.clone(), flag.to_owned()])
                    .is_err()
            );
        }
        assert!(
            restricted
                .child(b'r', &["--disable-quic".to_owned()])
                .is_ok()
        );
    }

    #[test]
    fn only_one_window_activation_can_precede_retirement() {
        use Stage::*;
        for from in [Sealed, Visible, Retired] {
            for to in [Sealed, Visible, Retired] {
                assert_eq!(
                    from.next(to).is_ok(),
                    matches!((from, to), (Sealed, Visible) | (Visible, Retired))
                );
            }
        }
    }

    #[test]
    fn only_independent_public_authorities_can_be_enrolled() {
        let valid = "h3@1.1.1.1:443,turn@1.1.1.1:3478,ice@[2606:4700::1]:5349";
        assert!(Peers::parse(valid).is_some());
        for invalid in [
            "127.0.0.1:443",
            "1.1.1.1:3478",
            "1.1.1.1:53",
            "[::ffff:101:101]:443",
        ] {
            assert!(Peers::parse(&valid.replace("1.1.1.1:443", invalid)).is_none());
        }
        assert!(Peers::parse("h3@1.1.1.1:443").is_none());
    }
}
