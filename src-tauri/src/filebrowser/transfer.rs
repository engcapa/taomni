use crate::state::AppState;
use serde::Serialize;
use std::sync::Arc;
use tauri::State;
use tokio::sync::watch;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransferState {
    Running,
    Paused,
    Cancelled,
}

pub struct TransferHandle {
    state: watch::Sender<TransferState>,
}

impl TransferHandle {
    pub fn new() -> Self {
        Self {
            state: watch::Sender::new(TransferState::Running),
        }
    }

    fn transition(&self, next: TransferState) {
        self.state.send_if_modified(|state| {
            if *state == TransferState::Cancelled || *state == next {
                return false;
            }
            *state = next;
            true
        });
    }

    pub fn cancel(&self) {
        self.transition(TransferState::Cancelled);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.state.borrow() == TransferState::Cancelled
    }

    pub fn pause(&self) {
        self.transition(TransferState::Paused);
    }

    pub fn resume(&self) {
        self.transition(TransferState::Running);
    }

    pub fn is_paused(&self) -> bool {
        *self.state.borrow() == TransferState::Paused
    }

    pub async fn wait_while_paused(&self) {
        let mut state = self.state.subscribe();
        let _ = state.wait_for(|s| *s != TransferState::Paused).await;
    }

    /// Keep the same future across pauses. Restarting a partially completed
    /// write_all would resend the beginning of the chunk at the wrong offset.
    pub(super) async fn run_controlled<T>(
        &self,
        operation: impl Future<Output = Result<T, String>>,
        mut on_pause: impl FnMut(),
    ) -> Result<T, String> {
        let mut state = self.state.subscribe();
        tokio::pin!(operation);
        loop {
            let current = *state.borrow_and_update();
            match current {
                TransferState::Cancelled => return Err("transfer cancelled".into()),
                TransferState::Paused => {
                    on_pause();
                    let _ = state.changed().await;
                }
                TransferState::Running => tokio::select! {
                    biased;
                    _ = state.changed() => continue,
                    result = &mut operation => return result,
                },
            }
        }
    }
}

#[derive(Serialize, Clone)]
pub struct ProgressPayload {
    pub bytes: u64,
    pub total: u64,
    pub rate: f64,
    pub eta: f64,
}

#[derive(Serialize, Clone)]
pub struct CompletePayload {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "finalPath", skip_serializing_if = "Option::is_none")]
    pub final_path: Option<String>,
}

impl CompletePayload {
    pub fn ok(final_path: Option<String>) -> Self {
        Self {
            success: true,
            error: None,
            final_path,
        }
    }
    pub fn err(message: &str) -> Self {
        Self {
            success: false,
            error: Some(message.to_string()),
            final_path: None,
        }
    }
}

pub async fn register(state: &State<'_, AppState>, transfer_id: &str) -> Arc<TransferHandle> {
    let handle = Arc::new(TransferHandle::new());
    let mut transfers = state.core.files.transfers.write().await;
    transfers.insert(transfer_id.to_string(), handle.clone());
    handle
}

pub async fn unregister(state: &State<'_, AppState>, transfer_id: &str) {
    let mut transfers = state.core.files.transfers.write().await;
    transfers.remove(transfer_id);
}

pub async fn cancel(state: &State<'_, AppState>, transfer_id: &str) {
    let transfers = state.core.files.transfers.read().await;
    if let Some(handle) = transfers.get(transfer_id) {
        handle.cancel();
    }
}

pub async fn pause(state: &State<'_, AppState>, transfer_id: &str) {
    let transfers = state.core.files.transfers.read().await;
    if let Some(handle) = transfers.get(transfer_id) {
        handle.pause();
    }
}

pub async fn resume(state: &State<'_, AppState>, transfer_id: &str) {
    let transfers = state.core.files.transfers.read().await;
    if let Some(handle) = transfers.get(transfer_id) {
        handle.resume();
    }
}

/// Yield to the runtime so a long-running synchronous I/O loop has a chance
/// to interleave with progress emissions. Cheap no-op placeholder.
pub fn touch() {}
