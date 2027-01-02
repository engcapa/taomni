//! macOS diagnostic forwarding. Chromium gets one non-secret numeric
//! endpoint. Only the native owner of the exact network helper can answer
//! the listener's token proof. No user password, token or ordinary profile
//! crosses into the unsandboxed app.
use super::{Guard, Route, denied};
use std::{
    ffi::{CString, c_char, c_int},
    io,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use taomni_browser_routing::portable::{Network, ProxyKind};
use taomni_egress_forwarder::{LocalProxyForwarder, ProxyToken};

unsafe extern "C" {
    fn tao_mac_authorize(
        group: c_int,
        app: *const c_char,
        pid: c_int,
        birth: u64,
        listener: u16,
        client: u16,
    ) -> c_int;
}

struct Owner {
    group: i32,
    app: CString,
    pid: i32,
    birth: u64,
    token: ProxyToken,
}

#[derive(Default)]
struct Access {
    owner: OnceLock<Owner>,
    revoked: AtomicBool,
}

pub(in crate::pages) struct DiagnosticRelay {
    listener: LocalProxyForwarder,
    access: Arc<Access>,
}

impl DiagnosticRelay {
    pub fn bind(network: &Network) -> io::Result<Self> {
        let exit = crate::egress::resolve(network, || crate::egress::AppPolicy::Unavailable)
            .map_err(|_| denied())?;
        let access = Arc::new(Access::default());
        let state = access.clone();
        let listener = LocalProxyForwarder::for_diagnostic_web(&exit, move |ours, client| {
            let peer = state.owner.get()?;
            if state.revoked.load(Ordering::Acquire) {
                return None;
            }
            // SAFETY: caller supplies two live IPv4 loopback ports. The
            // NUL-terminated path stays owned by this immutable launch.
            let owned = unsafe {
                tao_mac_authorize(
                    peer.group,
                    peer.app.as_ptr(),
                    peer.pid,
                    peer.birth,
                    ours.port(),
                    client.port(),
                ) == 1
            };
            (owned && !state.revoked.load(Ordering::Acquire)).then(|| peer.token.clone())
        })
        .map_err(|_| denied())?;
        Ok(Self { listener, access })
    }

    pub fn route(&self) -> Route {
        Route::NativeProxy(ProxyKind::Http, self.listener.addr())
    }

    pub fn activate(&self, guard: &Guard) -> io::Result<()> {
        let (group, app, pid, birth) = guard.network(self.listener.addr().port())?;
        self.access
            .owner
            .set(Owner {
                group,
                app,
                pid,
                birth,
                token: self.listener.token().clone(),
            })
            .map_err(|_| denied())
    }
}

impl Drop for DiagnosticRelay {
    fn drop(&mut self) {
        self.access.revoked.store(true, Ordering::Release);
        // LocalProxyForwarder drops the listener and all established tunnels.
    }
}
