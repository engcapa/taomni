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
//! - `windows`: the native WebView2 implementation (independent Environment
//!   and UserDataFolder per profile, child HWND per tab, no Wry/Tauri IPC or
//!   initialization scripts; navigation/title/history/process-failure/
//!   permission/new-window/download interception and explicit proxy args).
//! - `macos`: the native WKWebView implementation (independent configuration
//!   and data store, navigation/title/history/process-termination/permission/
//!   new-window/download delegates, per-store proxy configurations on
//!   macOS 14+ with explicit version-gated limitations on older systems).
//! - `unsupported`: capability-limited placeholder for remaining targets
//!   (Android/iOS); it never fakes success.
//!
//! `PlatformDriver` is `Send + Sync`. GTK objects never leave the main thread:
//! the Linux driver keeps them in a main-thread-local registry keyed by driver
//! id and marshals every operation through `AppHandle::run_on_main_thread`.

pub mod decide;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod history_selection;
pub mod keymap;
#[cfg(any(windows, target_os = "macos", test))]
mod native_proxy;
pub(crate) mod navigation;
pub mod proxy;
pub mod site;
#[cfg(any(windows, test))]
mod windows_observation;
#[cfg(any(windows, test))]
mod windows_options;
#[cfg(any(windows, test))]
pub(crate) mod windows_release;
#[cfg(any(windows, test))]
mod windows_resource;
#[cfg(any(windows, test))]
mod windows_retirement;
#[cfg(any(windows, test))]
mod windows_store;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub use linux::PlatformDriver;

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub use windows::PlatformDriver;

// Exercise the same store/readback/refusal rules on non-Apple hosts without
// claiming to execute an Apple framework operation there.
#[cfg(all(test, not(target_os = "macos")))]
#[path = "macos/route_proof.rs"]
mod macos_route_proof_tests;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos::PlatformDriver;

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub mod unsupported;
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub use unsupported::PlatformDriver;
