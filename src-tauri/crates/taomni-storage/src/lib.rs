//! Shared storage contracts. No application state, credential store or business data.
pub mod managed;
mod objects;
mod provider;

pub use objects::{Access, AppendGuard, ObjectStore};
pub use provider::*;
pub mod feishu;

mod catalog;
mod crypto;
mod versions;
pub use catalog::{Catalog, Change, Protection, Version, normalize_path};
pub use crypto::SpaceKey;
pub use versions::{LinkChange, LocalLink, Mutation, VersionedStore};
