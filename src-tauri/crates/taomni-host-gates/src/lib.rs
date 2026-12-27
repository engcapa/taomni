//! A lightweight verification target for the production process adapter.
//! Nothing is copied: changes to the core supervisor or platform containment
//! are compiled directly in this crate on every hosted platform.

#[path = "../../../src/plugin/host.rs"]
pub mod host;

pub mod process_receipts;

// The profile-local release log also supports the host adapter. Compile and
// exercise the production writer on all hosted platforms without Tauri.
#[cfg(test)]
#[path = "../../../src/runtime/diagnostic_log.rs"]
mod diagnostic_log;
