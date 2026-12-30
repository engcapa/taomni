//! Route-specific IPC adapters. Authorization remains in the parent before dispatch.
use super::*;
pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    execute_for(owner, window, request, COMMAND).await
}

pub(crate) async fn execute_storage(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    execute_for(owner, window, request, STORAGE).await
}

pub(crate) async fn execute_remote(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    execute_for(owner, window, request, REMOTE).await
}

pub(crate) async fn execute_web(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    execute_for(owner, window, request, WEB).await
}

pub(crate) async fn execute_chat(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    execute_for(owner, window, request, LOCAL_CHAT).await
}

pub(crate) async fn execute_notes(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    execute_for(owner, window, request, NOTES).await
}

pub(crate) async fn execute_workspace(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    execute_for(owner, window, request, workspace::COMMAND).await
}
