//! Host-owned, explicitly reviewed offline builds and tests. These launch only
//! after a specific approval. No source directory or output is exported.
use super::{Access, Failure, Projection, Result, Review, Scope, denied};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

mod project_upgrade;
mod recipe;
mod upgrade;
pub(in crate::orchestration) use project_upgrade::migrate_projects;
pub(in crate::orchestration) use upgrade::migrate;
mod language;
#[cfg(target_os = "linux")]
pub(in crate::orchestration::worker_sessions) use language::Answer;
pub(in crate::orchestration::worker_sessions) use language::Query;
#[cfg(target_os = "linux")]
mod protocol;
pub(super) use recipe::{Recipe, recipes};
#[cfg(target_os = "linux")]
mod source;
#[cfg(target_os = "linux")]
pub(super) use source::Input;
#[cfg(target_os = "linux")]
pub(super) use source::include_graph;
#[cfg(target_os = "linux")]
pub(in crate::orchestration::worker_sessions) mod debug;
#[cfg(target_os = "linux")]
pub(in crate::orchestration) mod generator;
#[cfg(target_os = "linux")]
mod runner;
pub(in crate::orchestration) const DEBUG: &str = "dap.start";

pub(in crate::orchestration) fn debug_available() -> bool {
    #[cfg(target_os = "linux")]
    return debug::Plan::available();
    #[cfg(not(target_os = "linux"))]
    false
}
#[cfg(target_os = "linux")]
pub(super) use runner::status as child_status;

pub(in crate::orchestration) const BUILD: &str = "workspace.build";
pub(in crate::orchestration) const PROJECT_BUILD: &str = "workspace.build_project";
pub(in crate::orchestration) const PROJECT_TEST: &str = "workspace.test_project";
pub(in crate::orchestration) const TEST: &str = "workspace.test";
pub(in crate::orchestration) const DEFINITION: &str = "lsp.definition";
pub(in crate::orchestration) const REFERENCES: &str = "lsp.references";
pub(in crate::orchestration) const RENAME: &str = "lsp.rename";
pub(in crate::orchestration) fn header_available() -> bool {
    cfg!(target_os = "linux")
        && Recipe::CppDefinition.available()
        && Recipe::CppReferences.available()
}
pub(crate) const COMMAND: &str = "orchestration_workspace_job";
pub(super) const TIMEOUT_MS: u64 = 30_000;

pub(super) async fn run(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    #[cfg(target_os = "linux")]
    return runner::execute(review, stop).await;
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (review, stop);
        Err(Failure::Revoked)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;
