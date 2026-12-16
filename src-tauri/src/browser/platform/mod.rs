//! Platform adapter layer for the native browser driver.
//!
//! Layout:
//! - `decide`: pure navigation / new-window / download-metadata / error-mapping
//!   rules shared by the adapter and unit tests.
//! - `keymap`: pure browser shortcut mapping for the native keyboard adapter.
//! - `proxy`: loopback-only HTTP/CONNECT/SOCKS5 forwarder used when the
//!   resolved egress route is an explicit proxy.
//! - `site`: profile-scoped site-data directory identity and cleanup.
//! - `linux`: the real WebKitGTK implementation (GTK overlay container,
//!   independent WebContext/WebsiteDataManager/UserContentManager, policy,
//!   download, permission, find, zoom, focus and live-move handlers).
//! - `unsupported`: capability-limited placeholder for platforms without an
//!   implemented native driver (Windows/macOS); it never fakes success.
//!
//! `PlatformDriver` is `Send + Sync`. GTK objects never leave the main thread:
//! the Linux driver keeps them in a main-thread-local registry keyed by driver
//! id and marshals every operation through `AppHandle::run_on_main_thread`.

pub mod decide;
pub mod keymap;
pub mod proxy;
pub mod site;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub use linux::PlatformDriver;

#[cfg(not(target_os = "linux"))]
pub mod unsupported;
#[cfg(not(target_os = "linux"))]
pub use unsupported::PlatformDriver;
