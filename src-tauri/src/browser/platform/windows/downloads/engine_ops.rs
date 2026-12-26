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
    pending: Option<(
        ICoreWebView2DownloadStartingEventArgs,
        ICoreWebView2Deferral,
    )>,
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
    args: ICoreWebView2DownloadStartingEventArgs,
    deferral: ICoreWebView2Deferral,
) {
    ENGINES.with(|engines| {
        engines.borrow_mut().insert(
            transfer_id,
            WinEngine {
                pending: Some((args, deferral)),
                operation,
                temp_path,
            },
        );
    });
}

pub(crate) fn engine_accept(id: &str) -> Result<(), crate::browser::model::BrowserError> {
    if ENGINES.with(|r| r.borrow().get(id).is_some_and(|e| e.pending.is_none())) {
        // The same admitted original response can be imported again locally.
        // Never release a second deferral or request the bytes again.
        return Ok(());
    }
    let result = ENGINES.with(|registry| {
        registry.borrow_mut().get_mut(id).and_then(|e| {
            e.pending
                .take()
                .map(|p| (p, e.temp_path.clone(), e.operation.clone()))
        })
    });
    let Some(((args, deferral), path, operation)) = result else {
        return Err(crate::browser::model::BrowserError::unavailable(
            "engine-transfer-missing",
        ));
    };
    let path = windows::core::HSTRING::from(path.to_string_lossy().to_string());
    let enabled = unsafe {
        args.SetResultFilePath(&path)
            .and_then(|_| args.SetCancel(false))
    };
    if enabled.is_err() {
        let _ = unsafe { args.SetCancel(true) };
        let _ = unsafe { operation.Cancel() };
    }
    let completed = unsafe { deferral.Complete() };
    if enabled.is_err() || completed.is_err() {
        let _ = unsafe { operation.Cancel() };
        return Err(crate::browser::model::BrowserError::unavailable(
            "engine-unavailable",
        ));
    }
    Ok(())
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
        if let Some((args, deferral)) = entry.pending {
            let _ = unsafe { args.SetCancel(true) };
            let _ = unsafe { deferral.Complete() };
        }
        let _ = unsafe { entry.operation.Cancel() };
        let _ = std::fs::remove_file(&entry.temp_path);
    }
}
