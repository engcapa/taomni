//! Core browser service tests (headless: no WebKit, no Tauri app).

mod close;
mod close_exit;
mod close_leave;
mod close_window;
mod data;
mod guard_support;
mod handoff;
pub(crate) mod harness;
mod network;
mod network_cookies;
mod network_downloads;
mod network_local;
mod network_routes;
mod network_switch;
mod placeholder;
mod restore;
mod security;
mod session;
mod session_open;
mod transfer;
mod transfer_mixed;
mod transfer_reload;
