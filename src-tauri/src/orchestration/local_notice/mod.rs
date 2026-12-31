//! A desktop owner's fixed, non-replayable task-status notice. Neither
//! notification.send nor a worker grant can submit this operation.
use super::{
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

pub(super) const ACTION: &str = "notification.system_status";
type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.taskNoticeUnavailable",
    )
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::Request;

#[cfg(not(target_os = "linux"))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {}

#[derive(Default)]
pub(super) struct Manager {
    #[cfg(target_os = "linux")]
    pending: std::sync::Mutex<Option<linux::Pending>>,
    #[cfg(target_os = "linux")]
    busy: tokio::sync::Mutex<()>,
}

impl Manager {
    pub(super) fn revoke(&self) {
        #[cfg(target_os = "linux")]
        if let Ok(mut current) = self.pending.lock() {
            *current = None;
        }
    }

    pub(super) fn unsubscribe(&self, subscription: &str) {
        #[cfg(target_os = "linux")]
        if let Ok(mut guard) = self.pending.lock()
            && guard
                .as_ref()
                .is_some_and(|p| p.subscription() == subscription)
        {
            *guard = None;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = subscription;
    }
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: tauri::WebviewWindow,
    vault: Arc<crate::vault::Vault>,
    request: Request,
) -> Result<Value> {
    #[cfg(target_os = "linux")]
    return linux::execute(owner, window, vault, request).await;
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (owner, window, vault, request);
        Err(denied())
    }
}
