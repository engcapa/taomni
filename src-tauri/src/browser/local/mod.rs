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
pub(crate) mod grant;
pub(crate) mod network_scope;
pub(crate) mod project;
pub(crate) mod protocol;
mod runtime;
pub(crate) mod session;
pub(crate) mod transport;

#[allow(unused_imports)]
pub use grant::{LocalGrant, LocalGrantSummary};
pub use runtime::LocalOpened;
#[allow(unused_imports)]
pub use session::{LocalService, local_caps, resolve_local_proxy, shutdown};

pub(crate) use crate::viewer::local_html::context::PreviewContext;
pub(crate) use session::lookup_token;

#[cfg(test)]
mod tests;
