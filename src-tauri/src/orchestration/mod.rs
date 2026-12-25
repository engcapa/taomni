//! Taomni Agent Orchestration Platform core runtime.

pub mod adapters;
mod admission;
pub mod approval;
pub mod automation;
#[cfg(all(test, target_os = "linux"))]
mod cli_test;
pub mod contract;
pub mod dispatch;
mod dispatch_cmd;
pub mod domain_gates;
pub mod effects;
pub mod executor;
pub mod gates;
pub mod handoff;
pub mod ipc;
#[cfg(unix)]
mod listener;
#[cfg(target_os = "linux")]
mod local;
pub mod mailbox;
mod plans;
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
