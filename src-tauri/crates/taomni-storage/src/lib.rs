//! Shared storage contracts. No application state, credential store or business data.
mod objects;
mod provider;

pub use objects::{Access, ObjectStore};
pub use provider::*;
pub mod feishu;
