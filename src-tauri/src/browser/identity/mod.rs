//! Core-owned browser identity, permission and capability foundation
//! (TASK-P0 / DEC-01).
//!
//! Responsibilities kept in this module:
//! - wire types shared with `src/lib/ipc/browserIdentity.ts` (`types`)
//! - directory CRUD and per-identity storage skeleton (`directory`, `storage`)
//! - window/context/lease bindings and runtime state (`state`, `service`)
//! - capability projection over existing `Caps` (`capability`)
//! - bound access decisions and Core-issued pending decisions (`access`)

mod access;
mod capability;
pub(crate) mod copy;
pub(crate) mod directory;
pub(crate) mod routes;
mod service;
mod state;
pub(crate) mod storage;
pub mod types;

pub(crate) use capability::derive_capability_states;
pub(crate) use state::IdentityRuntimeState;
pub use types::*;

pub(crate) fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4().simple())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod decision_binding_tests;

#[cfg(test)]
mod partition_tests;

#[cfg(test)]
mod copy_tests;
