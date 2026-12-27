//! Deterministic fake native engine for engine-managed capture tests (child
//! module of `support` so it can extend the test harness without growing the
//! harness file past the source-size cap).

use super::Harness;
use crate::browser::download::DownloadRequest;
use crate::browser::download::engine::{self, EngineHooks};
use crate::browser::model::{
    BrowserError, DownloadOffer, DownloadTransport, EngineDownloadState, EngineDownloadStatus,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

impl Harness {
    /// Install a deterministic fake native engine and return its controls.
    pub(crate) fn attach_fake_engine(&self) -> FakeEngine {
        let state = Arc::new(Mutex::new(FakeEngineState {
            statuses: HashMap::new(),
            cancelled: Vec::new(),
            accepted: Vec::new(),
        }));
        let accept_state = Arc::clone(&state);
        let status_state = Arc::clone(&state);
        let cancel_state = Arc::clone(&state);
        self.manager.attach_engine(EngineHooks {
            accept: Arc::new(move |id| {
                accept_state.lock().unwrap().accepted.push(id.to_owned());
                Ok(())
            }),
            status: Arc::new(move |id| {
                Ok(status_state
                    .lock()
                    .unwrap()
                    .statuses
                    .get(id)
                    .cloned()
                    .unwrap_or_else(unknown_engine_status))
            }),
            cancel: Arc::new(move |id| {
                cancel_state.lock().unwrap().cancelled.push(id.to_string());
                Ok(())
            }),
        });
        FakeEngine { inner: state }
    }

    /// Create an engine-managed offer bound to `transfer_id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn make_engine_offer(
        &self,
        transfer_id: &str,
        url: &str,
        name: &str,
        method: &str,
        final_url: Option<&str>,
        mime: Option<&str>,
        size: Option<u64>,
    ) -> Result<Option<DownloadOffer>, BrowserError> {
        self.manager.create_offer(
            DownloadRequest {
                tab_id: "tab-1".into(),
                url: url.into(),
                method: method.into(),
                suggested_name: name.into(),
                size,
                mime: mime.map(str::to_owned),
                etag: None,
                last_modified: None,
                digest_sha256: None,
                transport: DownloadTransport::EngineManaged,
                final_url: final_url.map(str::to_owned),
                status: Some(200),
                engine_transfer_id: Some(transfer_id.to_owned()),
                route_version: None,
            },
            "main",
        )
    }

    /// Write bytes into the private engine temp file for a transfer id.
    pub(crate) fn write_engine_temp(&self, transfer_id: &str, bytes: &[u8]) -> PathBuf {
        let path = engine::prepare_engine_temp(&self.paths, transfer_id).expect("engine temp dir");
        std::fs::write(&path, bytes).expect("write engine temp");
        path
    }

    pub(crate) fn engine_temp_exists(&self, transfer_id: &str) -> bool {
        engine::engine_temp_len(&self.paths, transfer_id).is_some()
    }
}

// ---------------------------------------------------------------------------
// Deterministic fake native engine (engine-managed captures)
// ---------------------------------------------------------------------------

struct FakeEngineState {
    statuses: HashMap<String, EngineDownloadStatus>,
    cancelled: Vec<String>,
    accepted: Vec<String>,
}

/// Test double for the native engine behind the `EngineHooks` closures. Tests
/// decide when a capture is Running/Finished/Failed and can observe cancels.
#[derive(Clone)]
pub(crate) struct FakeEngine {
    inner: Arc<Mutex<FakeEngineState>>,
}

fn unknown_engine_status() -> EngineDownloadStatus {
    EngineDownloadStatus {
        state: EngineDownloadState::Unknown,
        received_bytes: 0,
        total_bytes: None,
        failure: None,
    }
}

impl FakeEngine {
    pub(crate) fn accepted(&self, id: &str) -> usize {
        self.inner
            .lock()
            .unwrap()
            .accepted
            .iter()
            .filter(|v| v.as_str() == id)
            .count()
    }
    pub(crate) fn set(
        &self,
        transfer_id: &str,
        state: EngineDownloadState,
        received: u64,
        total: Option<u64>,
        failure: Option<&str>,
    ) {
        self.inner.lock().unwrap().statuses.insert(
            transfer_id.to_owned(),
            EngineDownloadStatus {
                state,
                received_bytes: received,
                total_bytes: total,
                failure: failure.map(str::to_owned),
            },
        );
    }

    pub(crate) fn running(&self, id: &str, received: u64, total: Option<u64>) {
        self.set(id, EngineDownloadState::Running, received, total, None);
    }

    pub(crate) fn finished(&self, id: &str, received: u64, total: Option<u64>) {
        self.set(id, EngineDownloadState::Finished, received, total, None);
    }

    pub(crate) fn failed(&self, id: &str, received: u64, failure: &str) {
        self.set(
            id,
            EngineDownloadState::Failed,
            received,
            None,
            Some(failure),
        );
    }

    pub(crate) fn cancelled(&self) -> Vec<String> {
        self.inner.lock().unwrap().cancelled.clone()
    }

    pub(crate) fn cancel_count(&self, id: &str) -> usize {
        self.inner
            .lock()
            .unwrap()
            .cancelled
            .iter()
            .filter(|entry| entry.as_str() == id)
            .count()
    }
}
