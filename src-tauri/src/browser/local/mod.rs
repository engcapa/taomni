//! Local HTML preview backend migrated from the retired viewer HTML viewer.
//!
//! A real read-only HTML/HTM file is authorised by a one-time 60 s grant bound
//! to the caller window, profile generation, source and file identity. Tab
//! resource sessions live in memory only: each open/reload/network toggle
//! rotates the opaque token and increments the document generation. Remote
//! resources are reachable only through this token's strict proxy-aware GET
//! transport; scripts are sandboxed with CSP and a nonce bridge. The bridge
//! message protocol (`taomni-html-preview`) and the `html-*` semantics are
//! unchanged from the previous viewer implementation.
mod associated;
pub(crate) mod document;
pub(crate) mod grant;
pub(crate) mod network_scope;
pub(crate) mod project;
pub(crate) mod protocol;
pub(crate) mod rewrite;
mod runtime;
pub(crate) mod session;
pub(crate) mod transport;

#[allow(unused_imports)]
pub use grant::{LocalGrant, LocalGrantSummary};
pub use protocol::register_protocol;
pub use runtime::LocalOpened;
#[allow(unused_imports)]
pub use session::{LocalService, local_caps, resolve_local_proxy, shutdown};

use std::sync::OnceLock;

/// Immutable rendering context for one token generation: URL root, bridge
/// nonce and the script/network policy selected for the local tab.
#[derive(Debug, Clone)]
pub(crate) struct PreviewContext {
    pub token: String,
    pub nonce: String,
    pub allow_network: bool,
    pub allow_scripts: bool,
    pub(super) associated: Option<(std::sync::Arc<associated::Associated>, String)>,
    url_root: String,
}

impl PreviewContext {
    pub(crate) fn new(token: &str, nonce: &str, allow_network: bool, allow_scripts: bool) -> Self {
        let url_root = format!("{}/{}/", protocol::origin(), token);
        Self {
            token: token.to_string(),
            nonce: nonce.to_string(),
            allow_network,
            allow_scripts,
            associated: None,
            url_root,
        }
    }

    pub(crate) fn url_root(&self) -> &str {
        &self.url_root
    }
}

static REGISTERED: OnceLock<()> = OnceLock::new();

/// Install process-wide pieces exactly once: the loopback preview fallback
/// (macOS) and the temporary-cleanup shutdown hook so local sessions always
/// stop before their backing temp copies are removed.
pub(crate) fn ensure_registered() {
    REGISTERED.get_or_init(|| {
        crate::viewer::register_shutdown_hook(session::shutdown);
        protocol::register_loopback_preview();
    });
}

#[cfg(test)]
mod tests;
