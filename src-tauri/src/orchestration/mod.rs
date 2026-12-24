//! Taomni Agent Orchestration Platform core runtime.

pub mod adapters;
pub mod approval;
pub mod automation;
pub mod contract;
pub mod dispatch;
pub mod domain_gates;
pub mod effects;
pub mod executor;
pub mod gates;
pub mod handoff;
pub mod ipc;
pub mod mailbox;
pub mod policy;
pub mod reviews;
pub mod scheduler;
pub mod schema_export;
pub mod service;
pub mod spike;
pub mod store;
pub mod usage;
pub mod worktrees;

pub use service::{OrchestrationClient, OrchestrationService};
