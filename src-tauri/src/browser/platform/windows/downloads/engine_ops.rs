//! Windows engine-managed capture registry, status polling and abort/cleanup.

use crate::browser::download::engine;
use crate::browser::model::{EngineDownloadState, EngineDownloadStatus};
use std::cell::RefCell;
use std::collections::HashMap;
use webview2_com::Microsoft::Web::WebView2::Win32::*;

thread_local! {
    static ENGINES: RefCell<HashMap<String, WinEngine>> = RefCell::new(HashMap::new());
}

struct WinEngine {
    operation: ICoreWebView2DownloadOperation,
    temp_path: std::path::PathBuf,
}

fn unknown_status() -> EngineDownloadStatus {
    EngineDownloadStatus {
        state: EngineDownloadState::Unknown,
        received_bytes: 0,
        total_bytes: None,
        failure: None,
    }
}

pub(crate) fn register_engine(
    transfer_id: String,
    operation: ICoreWebView2DownloadOperation,
    temp_path: std::path::PathBuf,
) {
    ENGINES.with(|engines| {
        engines.borrow_mut().insert(
            transfer_id,
            WinEngine {
                operation,
                temp_path,
            },
        );
    });
}

fn interrupt_failure(reason: COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON) -> Option<&'static str> {
    if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN
    {
        None
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN
    {
        Some("auth-expired")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE
    {
        Some("storage")
    } else {
        Some("network")
    }
}

/// Snapshot one engine-managed capture on the UI thread.
pub(crate) fn engine_status(transfer_id: &str) -> EngineDownloadStatus {
    ENGINES.with(|engines| {
        let engines = engines.borrow();
        let Some(entry) = engines.get(transfer_id) else {
            return unknown_status();
        };
        let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let mut received = 0i64;
        let mut total = 0i64;
        unsafe {
            let _ = entry.operation.State(&mut state);
            let _ = entry.operation.BytesReceived(&mut received);
            let _ = entry.operation.TotalBytesToReceive(&mut total);
        }
        let mut failure = None;
        let mapped = if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
            EngineDownloadState::Finished
        } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
            let mut reason = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
            unsafe {
                let _ = entry.operation.InterruptReason(&mut reason);
            }
            if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
                || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN
            {
                EngineDownloadState::Cancelled
            } else {
                failure = interrupt_failure(reason).map(str::to_string);
                EngineDownloadState::Failed
            }
        } else if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            EngineDownloadState::Running
        } else {
            EngineDownloadState::Unknown
        };
        EngineDownloadStatus {
            state: mapped,
            received_bytes: received.max(0) as u64,
            total_bytes: (total > 0).then_some(total as u64),
            failure,
        }
    })
}

pub(crate) fn engine_ids() -> Vec<String> {
    ENGINES.with(|engines| engines.borrow().keys().cloned().collect())
}

/// Abort one engine-managed capture and remove its private temp on the UI
/// thread. Idempotent for unknown ids.
pub(crate) fn engine_cancel(transfer_id: &str) {
    let removed = ENGINES.with(|engines| engines.borrow_mut().remove(transfer_id));
    if let Some(entry) = removed {
        let _ = unsafe { entry.operation.Cancel() };
        let _ = std::fs::remove_file(&entry.temp_path);
    }
}
