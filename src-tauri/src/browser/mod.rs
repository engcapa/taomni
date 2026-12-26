//! Built-in desktop browser Core service (design docs-feature/desktop-browser-design.md).
//!
//! Owns the profile-scoped logical session, site/private storage, native view
//! driver, local HTML migration, downloads and app-link admission. Remote pages
//! never run inside the trusted shell webview.

pub mod checkpoint;
pub mod close_coordinator;
mod close_docs;
pub mod close_exit;
mod close_exit_types;
pub mod close_guard;
pub mod commands;
pub mod crypto;
mod document_presentation;
pub mod download;
pub mod driver;
pub mod history;
pub mod identity;
mod layout_delivery;
pub mod local;
pub mod model;
pub mod network;
pub mod paths;
pub mod platform;
pub mod policy;
#[cfg(windows)]
mod popup;
pub(crate) mod portable_backup;
mod portable_restore;
pub mod preferences;
pub(crate) mod security_report;
pub mod service;
pub mod service_prefs;
pub mod session;
pub mod session_apply;
pub(crate) mod session_claim;
pub mod session_data;
pub mod session_driver;
pub(crate) mod session_layout;
pub(crate) mod session_load;
pub mod session_local;
pub mod session_open;
pub mod session_ops;
pub(crate) mod session_reject;
pub mod session_reload;
pub mod session_restore;
pub mod session_tab_support;
pub mod session_tabs;
pub mod session_transfer;
pub mod session_window;
pub(crate) mod site;
pub(crate) mod site_pending;
pub(crate) mod site_requests;
pub(crate) mod site_rules;
pub mod store;
pub mod transfer_merge;
pub mod transfer_ops;
pub(crate) mod view_transport;
pub mod windowing;

pub(crate) use service::BrowserRuntime;

#[cfg(test)]
mod tests;
