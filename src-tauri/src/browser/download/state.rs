//! In-memory task/offer/decision records and their wire/persistence shapes.
//!
//! All mutations happen while holding `Inner::state`; deltas are emitted under
//! that lock so every observer sees one ordered stream. `emit` callbacks must
//! therefore never call back into `DownloadManager`.

use super::journal::{Journal, PersistedTask};
use super::publish::{DirIdentity, TargetIdentity};
use super::{DownloadHooks, transfer::WorkerMode};
use crate::browser::model::{
    BrowserError, DownloadDecision, DownloadDelta, DownloadOffer, DownloadState, DownloadTask,
    DownloadVerifier, ErrorCode,
};
use crate::browser::network::ResolvedEgress;
use crate::runtime::paths::ProfilePaths;
use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

pub(crate) const DEFAULT_OWNER: &str = "main";
/// Wall-clock interval for persisted progress snapshots while downloading.
pub(crate) const PERSIST_INTERVAL_MS: u64 = 1_000;
/// Progress delta cadence: whichever of 150 ms or 64 KiB comes first.
pub(crate) const PROGRESS_INTERVAL_MS: u128 = 150;
pub(crate) const PROGRESS_CHUNK_BYTES: u64 = 64 * 1024;
const MAX_CONSUMED_OFFERS: usize = 256;

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub(crate) fn owner_label(owner: Option<&str>) -> String {
    match owner.map(str::trim) {
        Some(raw) if !raw.is_empty() => raw.to_owned(),
        _ => DEFAULT_OWNER.to_owned(),
    }
}

/// Cancellation handles for one running worker attempt.
#[derive(Debug)]
pub(crate) struct TaskControl {
    pub pause: CancellationToken,
    pub cancel: CancellationToken,
}

impl TaskControl {
    pub(crate) fn new() -> Self {
        Self {
            pause: CancellationToken::new(),
            cancel: CancellationToken::new(),
        }
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.pause.is_cancelled() || self.cancel.is_cancelled()
    }
}

/// Everything known about one task, including internal fields that are never
/// exposed to the renderer (URL, owner window, file identities, persistence
/// flags). Sensitive fields are only written inside the encrypted journal.
#[derive(Debug, Clone)]
pub(crate) struct TaskRecord {
    pub id: String,
    pub file_name: String,
    pub target_path: PathBuf,
    pub target_display: String,
    pub partial_path: PathBuf,
    pub tab_id: Option<String>,
    pub display_host: Option<String>,
    pub url: String,
    pub dedupe_key: String,
    pub etag: Option<String>,
    pub strong_etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    pub content_encoding: Option<String>,
    pub expected_sha256: Option<String>,
    pub digest_source: Option<String>,
    pub actual_sha256: Option<String>,
    pub checksum_kind: Option<String>,
    /// Total confirmed by a response (`Content-Range`/`Content-Length`).
    pub expected_total: Option<u64>,
    /// Total hint from the native driver's original response metadata.
    pub offer_total: Option<u64>,
    pub received_bytes: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_second: Option<u64>,
    pub eta_seconds: Option<u64>,
    pub state: DownloadState,
    pub error: Option<BrowserError>,
    pub restart_reason: Option<String>,
    pub restarted: bool,
    pub route_changed: bool,
    pub route: String,
    pub route_version: String,
    pub overwrite: bool,
    pub target_identity: Option<TargetIdentity>,
    pub dir_identity: Option<DirIdentity>,
    /// Partial bytes are already verified and only publication remains.
    pub publish_pending: bool,
    /// Retrying must discard the partial and start from byte zero.
    pub retry_restarts: bool,
    pub can_cleanup: bool,
    pub created_at: u64,
    pub updated_at: u64,
    pub completed_at: Option<u64>,
    pub version: u64,
}

pub(crate) struct TaskEntry {
    pub record: TaskRecord,
    pub owner_window: String,
    pub control: Option<Arc<TaskControl>>,
}

pub(crate) struct PreparedOffer {
    pub url: String,
    pub digest_sha256: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub display_host: Option<String>,
}

pub(crate) struct OfferEntry {
    pub offer: DownloadOffer,
    pub owner_window: String,
    pub prepared: PreparedOffer,
}

#[derive(Clone)]
pub(crate) struct DecisionEntry {
    pub decision: DownloadDecision,
    pub owner_window: String,
    pub offer_id: String,
    pub target_path: PathBuf,
    pub overwrite: bool,
}

#[derive(Default)]
pub(crate) struct ManagerState {
    pub tasks: Vec<TaskEntry>,
    pub offers: Vec<OfferEntry>,
    pub decisions: Vec<DecisionEntry>,
    pub consumed_offers: VecDeque<String>,
}

impl ManagerState {
    pub(crate) fn task(&self, id: &str) -> Option<&TaskEntry> {
        self.tasks.iter().find(|entry| entry.record.id == id)
    }

    pub(crate) fn task_mut(&mut self, id: &str) -> Option<&mut TaskEntry> {
        self.tasks.iter_mut().find(|entry| entry.record.id == id)
    }

    pub(crate) fn offer(&self, id: &str) -> Option<&OfferEntry> {
        self.offers.iter().find(|entry| entry.offer.offer_id == id)
    }

    pub(crate) fn offer_mut(&mut self, id: &str) -> Option<&mut OfferEntry> {
        self.offers
            .iter_mut()
            .find(|entry| entry.offer.offer_id == id)
    }

    pub(crate) fn decision(&self, id: &str) -> Option<&DecisionEntry> {
        self.decisions
            .iter()
            .find(|entry| entry.decision.decision_id == id)
    }

    pub(crate) fn decision_mut(&mut self, id: &str) -> Option<&mut DecisionEntry> {
        self.decisions
            .iter_mut()
            .find(|entry| entry.decision.decision_id == id)
    }

    pub(crate) fn remember_consumed(&mut self, offer_id: &str) {
        if self.consumed_offers.iter().any(|id| id == offer_id) {
            return;
        }
        self.consumed_offers.push_back(offer_id.to_owned());
        while self.consumed_offers.len() > MAX_CONSUMED_OFFERS {
            self.consumed_offers.pop_front();
        }
    }

    pub(crate) fn was_consumed(&self, offer_id: &str) -> bool {
        self.consumed_offers.iter().any(|id| id == offer_id)
    }

    pub(crate) fn active_task_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|entry| entry.record.state.is_active())
            .count()
    }
}

/// Shared service state behind `DownloadManager` and its background workers.
pub(crate) struct Inner {
    pub paths: ProfilePaths,
    pub state: Mutex<ManagerState>,
    pub cv: Condvar,
    pub hooks: RwLock<Option<DownloadHooks>>,
    pub journal: Journal,
    pub offer_ttl_ms: AtomicU64,
    pub shutdown: AtomicBool,
    pub timer_started: AtomicBool,
    pub journal_block: Mutex<Option<BrowserError>>,
}

impl Inner {
    pub(crate) fn new(paths: ProfilePaths, offer_ttl_ms: u64) -> Arc<Self> {
        let journal = Journal::new(&paths);
        Arc::new(Self {
            paths,
            state: Mutex::new(ManagerState::default()),
            cv: Condvar::new(),
            hooks: RwLock::new(None),
            journal,
            offer_ttl_ms: AtomicU64::new(offer_ttl_ms),
            shutdown: AtomicBool::new(false),
            timer_started: AtomicBool::new(false),
            journal_block: Mutex::new(None),
        })
    }

    pub(crate) fn lock_state(&self) -> std::sync::MutexGuard<'_, ManagerState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn hooks(&self) -> Option<DownloadHooks> {
        self.hooks.read().ok().and_then(|guard| guard.clone())
    }

    /// Emit one delta to the window that owns the affected task/offer/decision.
    /// Callers hold the state lock so deltas stay ordered.
    pub(crate) fn emit(&self, delta: DownloadDelta, owner: Option<&str>) {
        if let Some(hooks) = self.hooks() {
            (hooks.emit)(delta, owner_label(owner));
        }
    }

    pub(crate) fn proxy_route(&self) -> Result<ResolvedEgress, BrowserError> {
        match self.hooks() {
            Some(hooks) => (hooks.proxy)(),
            None => Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-unavailable")),
        }
    }

    pub(crate) fn journal_block_error(&self) -> Option<BrowserError> {
        self.journal_block
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    fn block_journal(&self, error: &BrowserError) {
        let blocking = matches!(
            error.detail_id.as_deref(),
            Some("key-unavailable" | "journal-schema" | "journal-invalid")
        );
        if !blocking {
            return;
        }
        if let Ok(mut guard) = self.journal_block.lock() {
            if guard.is_none() {
                *guard = Some(error.clone());
            }
        }
    }

    /// Persist all tasks atomically under the caller's state lock.
    pub(crate) fn persist(&self, state: &ManagerState) -> Result<(), BrowserError> {
        if let Some(blocked) = self.journal_block_error() {
            return Err(blocked);
        }
        let tasks: Vec<PersistedTask> = state
            .tasks
            .iter()
            .map(|entry| entry.record.to_persisted(&entry.owner_window))
            .collect();
        match self.journal.save(&self.paths, &tasks) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.block_journal(&error);
                Err(error)
            }
        }
    }

    /// Persist from a context that cannot surface the failure (worker
    /// transitions): log only the stable error detail, never URLs or paths.
    pub(crate) fn persist_best_effort(&self, state: &ManagerState) {
        if let Err(error) = self.persist(state) {
            tracing::warn!(
                detail = error.detail_id.as_deref().unwrap_or("journal"),
                "browser download journal update failed"
            );
        }
    }

    pub(crate) fn notify(&self) {
        self.cv.notify_all();
    }

    /// Stop an active worker and wait until it leaves `Pausing`/`Cancelling`.
    pub(crate) fn wait_until_settled(&self, task_id: &str, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut state = self.lock_state();
        loop {
            // Wait until the worker has fully finished (its control handle is
            // cleared under the same lock right before notifying). Waiting only
            // for the state to leave Pausing/Cancelling is racy: a worker that
            // reached EOF can move on to Verifying/Completed before pausing.
            let settled = state
                .task(task_id)
                .map(|entry| entry.control.is_none())
                .unwrap_or(true);
            if settled {
                return true;
            }
            let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
                return false;
            };
            let (guard, result) = match self.cv.wait_timeout(state, remaining) {
                Ok(result) => result,
                Err(poisoned) => poisoned.into_inner(),
            };
            state = guard;
            if result.timed_out() {
                return false;
            }
        }
    }

    /// Wait until no task is in `Verifying` (the non-interruptible commit
    /// phase) or the timeout elapses.
    pub(crate) fn wait_for_verifying(&self, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut state = self.lock_state();
        loop {
            let verifying = state
                .tasks
                .iter()
                .any(|entry| entry.record.state == DownloadState::Verifying);
            if !verifying {
                return true;
            }
            let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
                return false;
            };
            let (guard, result) = match self.cv.wait_timeout(state, remaining) {
                Ok(result) => result,
                Err(poisoned) => poisoned.into_inner(),
            };
            state = guard;
            if result.timed_out() {
                return false;
            }
        }
    }

    /// Spawn a worker for `task_id`. The initial state and persistence are the
    /// caller's responsibility; a runtime failure marks the task failed.
    pub(crate) fn spawn_worker(self: &Arc<Self>, task_id: &str, mode: WorkerMode) -> Result<(), BrowserError> {
        let control = Arc::new(TaskControl::new());
        {
            let mut state = self.lock_state();
            let Some(entry) = state.task_mut(task_id) else {
                return Err(BrowserError::new(ErrorCode::NotFound, false).detail("task-not-found"));
            };
            entry.control = Some(control.clone());
        }
        let inner = Arc::clone(self);
        let id = task_id.to_owned();
        let spawned = spawn_async(async move {
            super::transfer::run_worker(inner, id, control, mode).await;
        });
        if spawned.is_err() {
            let error = BrowserError::new(ErrorCode::Unavailable, true).detail("worker-runtime");
            self.fail_task_now(task_id, error);
            return Err(BrowserError::new(ErrorCode::Unavailable, true).detail("worker-runtime"));
        }
        Ok(())
    }

    /// Transition a task to `Failed` synchronously (used when no worker could
    /// be started). Keeps any existing partial bytes on disk.
    pub(crate) fn fail_task_now(&self, task_id: &str, error: BrowserError) {
        let mut state = self.lock_state();
        let Some(entry) = state.task_mut(task_id) else {
            return;
        };
        entry.control = None;
        let record = &mut entry.record;
        record.state = DownloadState::Failed;
        record.error = Some(error);
        record.bytes_per_second = None;
        record.eta_seconds = None;
        record.publish_pending = false;
        record.can_cleanup = record.partial_path.is_file();
        touch(record);
        let owner = entry.owner_window.clone();
        let task = record.to_task();
        self.persist_best_effort(&state);
        self.emit(
            DownloadDelta {
                task: Some(task),
                ..Default::default()
            },
            Some(&owner),
        );
        self.notify();
    }
}

pub(crate) fn touch(record: &mut TaskRecord) {
    record.version = record.version.saturating_add(1);
    record.updated_at = now_ms();
}

/// Spawn on the current Tokio runtime when one is available; otherwise lazily
/// keep a process-wide multi-thread fallback runtime so synchronous command
/// handlers can still start downloads.
pub(crate) fn spawn_async(future: impl Future<Output = ()> + Send + 'static) -> Result<(), ()> {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(future);
        return Ok(());
    }
    static FALLBACK: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    let runtime = FALLBACK.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("taomni-download")
            .build()
            .map_err(|error| error.to_string())
    });
    match runtime {
        Ok(runtime) => {
            runtime.spawn(future);
            Ok(())
        }
        Err(_) => Err(()),
    }
}

impl TaskRecord {
    pub(crate) fn verifier(&self) -> DownloadVerifier {
        if let Some(value) = &self.strong_etag {
            DownloadVerifier {
                kind: "etag".into(),
                value: Some(value.clone()),
            }
        } else if let Some(value) = &self.last_modified {
            DownloadVerifier {
                kind: "lastModified".into(),
                value: Some(value.clone()),
            }
        } else {
            DownloadVerifier::default()
        }
    }

    pub(crate) fn percent(&self) -> Option<f64> {
        let total = self.total_bytes?;
        if total == 0 {
            return Some(if matches!(
                self.state,
                DownloadState::Completed | DownloadState::Verifying
            ) {
                100.0
            } else {
                0.0
            });
        }
        let value = (self.received_bytes.min(total) as f64) / (total as f64) * 100.0;
        Some((value * 10.0).round() / 10.0)
    }

    pub(crate) fn flags(&self) -> (bool, bool, bool, bool, bool) {
        match self.state {
            DownloadState::Connecting | DownloadState::Downloading => (true, false, true, false, false),
            DownloadState::Verifying => (false, false, false, false, false),
            DownloadState::Pausing => (false, false, true, false, false),
            DownloadState::Paused => (false, true, true, false, false),
            DownloadState::Cancelling => (false, false, false, false, false),
            DownloadState::Cancelled => (false, false, false, true, self.can_cleanup),
            DownloadState::Failed => (
                false,
                false,
                false,
                self.error.as_ref().is_some_and(|error| error.retryable) || self.publish_pending,
                self.can_cleanup,
            ),
            DownloadState::NeedsSource => (false, false, false, true, self.can_cleanup),
            DownloadState::RestartRequired => (false, false, false, true, self.can_cleanup),
            DownloadState::Completed | DownloadState::Choosing => (false, false, false, false, false),
        }
    }

    pub(crate) fn to_task(&self) -> DownloadTask {
        let (can_pause, can_resume, can_cancel, can_retry, can_cleanup) = self.flags();
        DownloadTask {
            id: self.id.clone(),
            file_name: self.file_name.clone(),
            target_path: Some(self.target_display.clone()),
            tab_id: self.tab_id.clone(),
            display_host: self.display_host.clone(),
            state: self.state,
            received_bytes: self.received_bytes,
            total_bytes: self.total_bytes,
            percent: self.percent(),
            bytes_per_second: self.bytes_per_second,
            eta_seconds: self.eta_seconds,
            expected_sha256: self.expected_sha256.clone(),
            actual_sha256: self.actual_sha256.clone(),
            checksum_kind: self.checksum_kind.clone(),
            verifier: self.verifier(),
            can_pause,
            can_resume,
            can_cancel,
            can_retry,
            can_cleanup,
            route: self.route.clone(),
            route_changed: self.route_changed,
            restarted: self.restarted,
            error: self.error.clone(),
            restart_reason: self.restart_reason.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            completed_at: self.completed_at,
            version: self.version,
        }
    }
}

#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;
