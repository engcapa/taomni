//! Managed browser download service (design §7/§8, contract §10.2).
//!
//! Pipeline: native `DownloadRequested` metadata → short-lived offer → native
//! save-path choice (overwrite needs a `DownloadDecision`) → task with an
//! encrypted journal entry → route-bound managed GET with Range/If-Range
//! validation → SHA-256 verification → atomic publication next to the target.
//!
//! Files:
//! - `state`: in-memory tasks/offers/decisions and persisted shapes
//! - `offers`: offer TTL, choose/answer, overwrite decisions, de-duplication
//! - `plan`: pure response/range planning (no I/O)
//! - `stream`: streaming body, pause/cancel/failure finalization
//! - `verify`: hashing, digest verification and atomic publication
//! - `publish`: target/partial identity and atomic replace helpers
//! - `journal`: encrypted task log via `browser::crypto`
//! - `restore`: crash/restart reconciliation without network I/O

pub(crate) mod classify;
pub(crate) mod engine;
mod engine_transfer;
mod exit;
mod http;
mod journal;
pub(super) mod observation;
mod offer_gc;
mod ownership;
mod offers;
pub(crate) mod origin;
mod plan;
mod provenance;
pub(crate) mod quota;
mod publish;
mod restore;
mod session_events;
mod state;
mod stream;
mod transfer;
mod verify;

#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub use offers::{ChooseOutcome, DownloadRequest};

use crate::browser::model::{
    BrowserError, DOWNLOAD_OFFER_TTL_MS, DownloadDecision, DownloadDelta, DownloadOffer,
    DownloadState, DownloadTask, DownloadTransport, ErrorCode,
};
use crate::browser::network::ResolvedEgress;
use crate::runtime::paths::ProfilePaths;
use state::{DecisionEntry, Inner, OfferEntry, TaskEntry};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use transfer::WorkerMode;

/// Callbacks supplied by Core once the manager exists. `emit` receives the
/// delta plus the destination window label (`"main"` when unknown); Core uses
/// `emit_to` and must never broadcast. The callback must not call back into
/// `DownloadManager` (deltas are emitted while the state lock is held to keep
/// them ordered).
pub struct DownloadHooks {
    pub emit: Arc<dyn Fn(DownloadDelta, String) + Send + Sync>,
    pub proxy: Arc<dyn Fn() -> Result<ResolvedEgress, BrowserError> + Send + Sync>,
}

impl Clone for DownloadHooks {
    fn clone(&self) -> Self {
        Self {
            emit: Arc::clone(&self.emit),
            proxy: Arc::clone(&self.proxy),
        }
    }
}

/// Native download service. Owns tasks, offers and decisions; workers keep
/// running across tab/page/panel changes until paused, cancelled or finished.
pub struct DownloadManager {
    inner: Arc<Inner>,
}

fn not_found_task() -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail("task-not-found")
}

fn invalid_state(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::Unavailable, false).detail(detail)
}

fn shutting_down() -> BrowserError {
    BrowserError::new(ErrorCode::Unavailable, false).detail("shutting-down")
}

impl DownloadManager {
    pub fn new(paths: ProfilePaths) -> Self {
        Self {
            inner: Inner::new(paths, DOWNLOAD_OFFER_TTL_MS),
        }
    }

    /// Test hook: shorten the offer TTL without changing production defaults.
    #[cfg(test)]
    pub(crate) fn set_offer_ttl_ms(&self, ttl_ms: u64) {
        self.inner
            .offer_ttl_ms
            .store(ttl_ms.max(1), Ordering::Release);
    }

    /// Attach Core callbacks and start the offer-expiry sweeper.
    pub fn attach(&self, hooks: DownloadHooks) {
        if let Ok(mut guard) = self.inner.hooks.write() {
            *guard = Some(hooks);
        }
        self.start_expiry_sweeper();
    }

    /// Install the native engine hooks used for `engine-managed` captures
    /// (status polling + cancel with private temp removal). Called by Core
    /// once a driver exists; idempotent and safe to call per request event.
    pub(crate) fn attach_engine(&self, hooks: engine::EngineHooks) {
        self.inner.attach_engine(hooks);
    }

    fn start_expiry_sweeper(&self) {
        if self.inner.timer_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let _ = state::spawn_async(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if inner.shutdown.load(Ordering::Acquire) || Arc::strong_count(&inner) <= 1 {
                    break;
                }
                let _ = offers::prune_expired(&inner);
            }
        });
    }

    /// Load persisted tasks and reconcile them with disk. Never performs
    /// network I/O: active tasks become paused/restartRequired. Offers and
    /// decisions are not restored. A missing local key or a newer schema
    /// returns `StorageFailed` (`key-unavailable` / `journal-schema`) and
    /// blocks task persistence; a corrupt log is quarantined and reported via
    /// tracing while the service starts empty.
    pub fn restore(&self) -> Result<(), BrowserError> {
        restore::restore(&self.inner)
    }

    /// Current snapshot. Expired offers (and their decisions) are removed and
    /// reported as `removedOfferId` deltas before the snapshot is returned.
    /// Whether an engine-managed transfer id already belongs to an offer or
    /// task. Used to avoid cancelling an accepted transfer when a duplicate or
    /// stale Core event is discarded.
    pub(crate) fn engine_transfer_known(&self, transfer_id: &str) -> bool {
        let state = self.inner.lock_state();
        state
            .offers
            .iter()
            .any(|entry| entry.prepared.engine_transfer_id.as_deref() == Some(transfer_id))
            || state
                .tasks
                .iter()
                .any(|entry| entry.record.engine_transfer_id.as_deref() == Some(transfer_id))
    }

    pub fn snapshot(&self) -> (Vec<DownloadTask>, Vec<DownloadOffer>, Vec<DownloadDecision>) {
        let _ = offers::prune_expired(&self.inner);
        let state = self.inner.lock_state();
        let tasks = state
            .tasks
            .iter()
            .map(|entry| entry.record.to_task())
            .collect();
        let offers = state
            .offers
            .iter()
            .map(|entry| entry.offer.clone())
            .collect();
        let decisions = state
            .decisions
            .iter()
            .map(|entry| entry.decision.clone())
            .collect();
        (tasks, offers, decisions)
    }

    /// Pause a running task. `Pausing` is emitted immediately, then the worker
    /// stops network I/O, flushes/syncs the partial and emits `Paused` with the
    /// durable byte count before this call returns. Pausing is refused while
    /// the non-interruptible verify/publish phase is running.
    pub fn pause(&self, task_id: &str) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        let token = {
            let mut state = self.inner.lock_state();
            let payload = {
                let Some(entry) = state.task_mut(task_id) else {
                    return Err(not_found_task());
                };
                match entry.record.state {
                    DownloadState::Paused => return Ok(()),
                    DownloadState::Pausing => None,
                    DownloadState::Connecting | DownloadState::Downloading => {
                        if entry.record.transport == DownloadTransport::EngineManaged {
                            // WebKitGTK has no download pause: an engine
                            // capture can only be cancelled, never paused.
                            return Err(BrowserError::new(ErrorCode::Unsupported, false)
                                .detail("not-pausable"));
                        }
                        let token = entry.control.as_ref().map(|control| control.pause.clone());
                        entry.record.state = DownloadState::Pausing;
                        entry.record.can_cleanup = false;
                        state::touch(&mut entry.record);
                        // Cancel the token while still holding the state lock so
                        // the worker cannot slip past the pause into Verifying.
                        if let Some(token) = &token {
                            token.cancel();
                        }
                        Some((entry.record.to_task(), entry.owner_window.clone(), token))
                    }
                    DownloadState::Verifying => {
                        return Err(BrowserError::new(ErrorCode::Unavailable, true)
                            .detail("publish-in-progress"));
                    }
                    _ => return Err(invalid_state("not-pausable")),
                }
            };
            if let Some((task, owner, token)) = payload {
                self.inner.persist_best_effort(&state);
                self.inner.emit(
                    DownloadDelta {
                        task: Some(task),
                        ..Default::default()
                    },
                    Some(&owner),
                );
                token
            } else {
                None
            }
        };
        if let Some(token) = token {
            token.cancel();
        }
        if !self
            .inner
            .wait_until_settled(task_id, Duration::from_secs(15))
        {
            return Err(BrowserError::new(ErrorCode::Timeout, true).detail("pause-timeout"));
        }
        Ok(())
    }

    /// Resume a paused task using the current route. A publish-pending task is
    /// verified and published locally without any network request. If the
    /// route cannot be resolved the worker marks the task `PROXY_FAILED`
    /// (retryable) and never falls back to direct.
    pub fn resume(&self, task_id: &str) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        if self.inner.shutdown.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        let mode = {
            let mut state = self.inner.lock_state();
            if let Some(blocked) = self.inner.journal_block_error() {
                return Err(blocked);
            }
            let (previous, payload, mode) = {
                let Some(entry) = state.task_mut(task_id) else {
                    return Err(not_found_task());
                };
                match entry.record.state {
                    DownloadState::Paused => {}
                    DownloadState::Connecting
                    | DownloadState::Downloading
                    | DownloadState::Pausing
                    | DownloadState::Verifying
                    | DownloadState::Cancelling => {
                        return Err(invalid_state("already-active"));
                    }
                    _ => return Err(invalid_state("not-paused")),
                }
                let mode = if entry.record.publish_pending && entry.record.actual_sha256.is_some() {
                    WorkerMode::LocalPublish
                } else {
                    WorkerMode::Normal
                };
                let previous = entry.record.clone();
                entry.record.state = DownloadState::Connecting;
                entry.record.error = None;
                entry.record.restart_reason = None;
                entry.record.bytes_per_second = None;
                entry.record.eta_seconds = None;
                state::touch(&mut entry.record);
                (
                    previous,
                    (entry.record.to_task(), entry.owner_window.clone()),
                    mode,
                )
            };
            if let Err(error) = self.inner.persist(&state) {
                if let Some(entry) = state.task_mut(task_id) {
                    entry.record = previous;
                }
                return Err(error);
            }
            self.inner.emit(
                DownloadDelta {
                    task: Some(payload.0),
                    ..Default::default()
                },
                Some(&payload.1),
            );
            mode
        };
        if let Err(error) = self.inner.spawn_worker(task_id, mode) {
            return Err(error);
        }
        Ok(())
    }

    /// Cancel a task. Running tasks stop network I/O, flush/sync and then
    /// remove their partial (validated to be this task's file). If removal
    /// fails the partial is kept and `canCleanup` is set so `cleanup` can be
    /// retried. A completed task is never cancelled or removed here.
    pub fn cancel(&self, task_id: &str) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        let (action, token) = {
            let mut state = self.inner.lock_state();
            let (action, token, payload) = {
                let Some(entry) = state.task_mut(task_id) else {
                    return Err(not_found_task());
                };
                match entry.record.state {
                    DownloadState::Completed => return Err(invalid_state("already-completed")),
                    DownloadState::Verifying => {
                        return Err(BrowserError::new(ErrorCode::Unavailable, true)
                            .detail("publish-in-progress"));
                    }
                    DownloadState::Cancelled => return Ok(()),
                    DownloadState::Cancelling => (1u8, None, None),
                    DownloadState::Paused
                    | DownloadState::Failed
                    | DownloadState::NeedsSource
                    | DownloadState::RestartRequired => (2u8, None, None),
                    DownloadState::Choosing => return Err(invalid_state("not-cancellable")),
                    DownloadState::Connecting
                    | DownloadState::Downloading
                    | DownloadState::Pausing => {
                        if let Some(control) = entry.control.as_ref() {
                            let cancel = control.cancel.clone();
                            entry.record.state = DownloadState::Cancelling;
                            state::touch(&mut entry.record);
                            cancel.cancel();
                            (
                                1u8,
                                Some(cancel),
                                Some((entry.record.to_task(), entry.owner_window.clone())),
                            )
                        } else {
                            (2u8, None, None)
                        }
                    }
                }
            };
            if let Some((task, owner)) = payload {
                self.inner.persist_best_effort(&state);
                self.inner.emit(
                    DownloadDelta {
                        task: Some(task),
                        ..Default::default()
                    },
                    Some(&owner),
                );
            }
            (action, token)
        };
        if action == 2 {
            let transfer = self
                .inner
                .lock_state()
                .task(task_id)
                .and_then(|entry| entry.record.engine_transfer_id.clone());
            self.inner.cancel_engine(transfer.as_deref());
            stream::finalize_cancelled(&self.inner, task_id);
            return Ok(());
        }
        if let Some(token) = token {
            token.cancel();
        }
        if action == 1
            && !self
                .inner
                .wait_until_settled(task_id, Duration::from_secs(15))
        {
            return Err(BrowserError::new(ErrorCode::Timeout, true).detail("cancel-timeout"));
        }
        Ok(())
    }

    /// Retry a `failed` / `cancelled` / `needsSource` / `restartRequired` task.
    ///
    /// - `restartRequired`: discard the partial and re-record expectations from
    ///   the new response (explicit user restart; never appends to bytes whose
    ///   identity cannot be proven).
    /// - `cancelled` or integrity failure: start from byte zero while keeping
    ///   the expected digest/length.
    /// - publish failure (target conflict etc.): re-verify and publish locally,
    ///   no network request.
    /// - other failures / `needsSource`: reconnect from the surviving partial.
    pub fn retry(&self, task_id: &str) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        if self.inner.shutdown.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        enum Plan {
            LocalPublish,
            ResetAll,
            ResetKeepExpectations,
            Resume,
        }
        let mut state = self.inner.lock_state();
        if let Some(blocked) = self.inner.journal_block_error() {
            return Err(blocked);
        }
        let (plan, partial, parent) = {
            let Some(entry) = state.task(&task_id) else {
                return Err(not_found_task());
            };
            let record = &entry.record;
            let plan = match record.state {
                DownloadState::Failed => {
                    if record.publish_pending && record.actual_sha256.is_some() {
                        Plan::LocalPublish
                    } else if record.transport == DownloadTransport::EngineManaged {
                        // Engine-managed local import failures (e.g. a write
                        // error while copying the verified capture) retry the
                        // local import only; a non-retryable failure stays.
                        if record.error.as_ref().is_some_and(|error| error.retryable) {
                            Plan::Resume
                        } else {
                            return Err(invalid_state("not-retryable"));
                        }
                    } else if record.retry_restarts {
                        Plan::ResetKeepExpectations
                    } else {
                        Plan::Resume
                    }
                }
                DownloadState::Cancelled => {
                    if record.transport == DownloadTransport::EngineManaged {
                        // A cancelled engine capture has no engine left to
                        // continue; retry must not re-issue the request.
                        return Err(invalid_state("not-retryable"));
                    }
                    Plan::ResetKeepExpectations
                }
                DownloadState::RestartRequired => {
                    if record.transport == DownloadTransport::EngineManaged {
                        return Err(invalid_state("needs-source"));
                    }
                    Plan::ResetAll
                }
                DownloadState::NeedsSource => {
                    if record.transport == DownloadTransport::EngineManaged {
                        // Identity cannot be proven from the captured bytes;
                        // the user must return to the site (no auto re-GET).
                        return Err(invalid_state("needs-source"));
                    }
                    Plan::Resume
                }
                DownloadState::Completed => return Err(invalid_state("already-completed")),
                DownloadState::Connecting
                | DownloadState::Downloading
                | DownloadState::Verifying
                | DownloadState::Pausing
                | DownloadState::Paused
                | DownloadState::Cancelling => return Err(invalid_state("task-active")),
                DownloadState::Choosing => return Err(invalid_state("not-retryable")),
            };
            let parent = record
                .target_path
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| invalid_state("target-invalid"))?;
            (plan, record.partial_path.clone(), parent)
        };
        // File-system reset happens before state changes; on failure nothing
        // was mutated and the task keeps its previous terminal state.
        if matches!(plan, Plan::ResetAll | Plan::ResetKeepExpectations) {
            publish::reset_partial(&partial, &parent, task_id)?;
        }
        let mode = if matches!(plan, Plan::LocalPublish) {
            WorkerMode::LocalPublish
        } else {
            WorkerMode::Normal
        };
        let (previous, payload) = {
            let Some(entry) = state.task_mut(task_id) else {
                return Err(not_found_task());
            };
            let previous = entry.record.clone();
            let record = &mut entry.record;
            record.state = DownloadState::Connecting;
            record.error = None;
            record.restart_reason = None;
            record.bytes_per_second = None;
            record.eta_seconds = None;
            record.retry_restarts = false;
            record.can_cleanup = false;
            match plan {
                Plan::LocalPublish => {
                    record.publish_pending = true;
                }
                Plan::ResetAll => {
                    record.expected_total = None;
                    record.offer_total = None;
                    if record.digest_source.as_deref() == Some("response") {
                        record.expected_sha256 = None;
                        record.digest_source = None;
                    }
                    record.actual_sha256 = None;
                    record.checksum_kind = None;
                    // An explicit restart re-records the representation's
                    // validators from the new response; the original MIME
                    // type and final URL stay as identity guardrails so a
                    // login page can never be accepted on retry. The restart
                    // fact belongs to this task until it completes, so the
                    // panel keeps showing the per-task restart hint after
                    // closing/reopening and across any later resume.
                    record.etag = None;
                    record.strong_etag = None;
                    record.last_modified = None;
                    record.restarted = true;
                    record.received_bytes = 0;
                    record.total_bytes = None;
                    record.publish_pending = false;
                }
                Plan::ResetKeepExpectations => {
                    record.offer_total = None;
                    record.actual_sha256 = None;
                    // Preserve an existing restart fact: a restarted download
                    // that is cancelled or fails integrity verification is
                    // still the same restarted task until it completes. A
                    // normal cancelled/integrity-failed task never had the
                    // flag set in the first place.
                    record.received_bytes = 0;
                    record.publish_pending = false;
                }
                Plan::Resume => {
                    record.publish_pending = false;
                }
            }
            state::touch(record);
            (previous, (record.to_task(), entry.owner_window.clone()))
        };
        if let Err(error) = self.inner.persist(&state) {
            if let Some(entry) = state.task_mut(task_id) {
                entry.record = previous;
            }
            return Err(error);
        }
        self.inner.emit(
            DownloadDelta {
                task: Some(payload.0),
                ..Default::default()
            },
            Some(&payload.1),
        );
        drop(state);
        if let Err(error) = self.inner.spawn_worker(task_id, mode) {
            return Err(error);
        }
        Ok(())
    }

    /// Delete a task's leftover partial after validating its identity. Never
    /// touches the published target. Idempotent when no partial exists.
    pub fn cleanup(&self, task_id: &str) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        let (partial, parent, owner, engine_transfer) = {
            let state = self.inner.lock_state();
            let Some(entry) = state.task(task_id) else {
                return Err(not_found_task());
            };
            if entry.record.state.is_active() || entry.record.state == DownloadState::Verifying {
                return Err(invalid_state("task-active"));
            }
            if entry.record.state == DownloadState::Completed {
                return Ok(());
            }
            let parent = entry
                .record
                .target_path
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| invalid_state("target-invalid"))?;
            (
                entry.record.partial_path.clone(),
                parent,
                entry.owner_window.clone(),
                entry.record.engine_transfer_id.clone(),
            )
        };
        // Cleanup also discards an unusable private engine capture; leftover
        // partials and published targets follow the existing rules.
        self.inner.cancel_engine(engine_transfer.as_deref());
        match publish::remove_partial(&partial, &parent, task_id) {
            Ok(_) => {}
            Err(error) => return Err(error),
        }
        let still_present = publish::inspect_partial(&partial, &parent, task_id)
            .map(|inspection| inspection.exists)
            .unwrap_or(true);
        {
            let mut state = self.inner.lock_state();
            let payload = {
                let Some(entry) = state.task_mut(task_id) else {
                    return Ok(());
                };
                entry.record.can_cleanup = still_present;
                state::touch(&mut entry.record);
                entry.record.to_task()
            };
            self.inner.persist_best_effort(&state);
            self.inner.emit(
                DownloadDelta {
                    task: Some(payload),
                    ..Default::default()
                },
                Some(&owner),
            );
        }
        Ok(())
    }

    /// Remove a terminal task record. Only the record is deleted: completed
    /// targets are never touched, and a cancelled task's leftover partial (if
    /// any) should be cleaned first. Active tasks must be paused/cancelled
    /// before their record can be removed.
    pub fn remove_record(&self, task_id: &str) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        let mut state = self.inner.lock_state();
        let Some(index) = state
            .tasks
            .iter()
            .position(|entry| entry.record.id == task_id)
        else {
            return Err(not_found_task());
        };
        if state.tasks[index].record.state.is_active() {
            return Err(invalid_state("task-active"));
        }
        let entry = state.tasks.remove(index);
        if let Err(error) = self.inner.persist(&state) {
            state.tasks.insert(index, entry);
            return Err(error);
        }
        let owner = entry.owner_window.clone();
        let engine_transfer = entry.record.engine_transfer_id.clone();
        self.inner.emit(
            DownloadDelta {
                removed_task_id: Some(task_id.to_owned()),
                ..Default::default()
            },
            Some(&owner),
        );
        drop(state);
        self.inner.cancel_engine(engine_transfer.as_deref());
        Ok(())
    }

    /// Remove all terminal task records and every offer/decision. Active,
    /// paused and retryable in-flight tasks are preserved (never silently
    /// dropped); leftover partial files are not deleted here. Emits one
    /// `removedTaskId` delta per removed task and removal deltas for
    /// offers/decisions. Returns the number of removed task records.
    pub fn clear_records(&self) -> Result<usize, BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        let mut state = self.inner.lock_state();
        let mut kept_tasks = Vec::with_capacity(state.tasks.len());
        let mut removed_tasks: Vec<TaskEntry> = Vec::new();
        for entry in state.tasks.drain(..) {
            if entry.record.state.is_active() {
                kept_tasks.push(entry);
            } else {
                removed_tasks.push(entry);
            }
        }
        state.tasks = kept_tasks;
        let offers: Vec<OfferEntry> = state.offers.drain(..).collect();
        let decisions: Vec<DecisionEntry> = state.decisions.drain(..).collect();
        if let Err(error) = self.inner.persist(&state) {
            // Roll back so memory matches the durable log again.
            state.tasks.extend(removed_tasks);
            state.offers = offers;
            state.decisions = decisions;
            return Err(error);
        }
        for entry in &removed_tasks {
            self.inner.emit(
                DownloadDelta {
                    removed_task_id: Some(entry.record.id.clone()),
                    ..Default::default()
                },
                Some(&entry.owner_window),
            );
        }
        for offer in &offers {
            let decision_ids: Vec<String> = decisions
                .iter()
                .filter(|decision| decision.offer_id == offer.offer.offer_id)
                .map(|decision| decision.decision.decision_id.clone())
                .collect();
            offers::emit_removals(
                &self.inner,
                &offer.owner_window,
                Some(offer.offer.offer_id.clone()),
                decision_ids,
            );
        }
        for decision in &decisions {
            if !offers
                .iter()
                .any(|offer| offer.offer.offer_id == decision.offer_id)
            {
                offers::emit_removals(
                    &self.inner,
                    &decision.owner_window,
                    None,
                    vec![decision.decision.decision_id.clone()],
                );
            }
        }
        let engine_transfers: Vec<String> = removed_tasks
            .iter()
            .filter_map(|entry| entry.record.engine_transfer_id.clone())
            .chain(
                offers
                    .iter()
                    .filter_map(|offer| offer.prepared.engine_transfer_id.clone()),
            )
            .collect();
        drop(state);
        for transfer_id in engine_transfers {
            self.inner.cancel_engine(Some(&transfer_id));
        }
        Ok(removed_tasks.len())
    }

    /// Resolve the accessible parent folder for a task's target. Used by
    /// `reveal` and testable without launching a desktop file manager.
    pub(crate) fn reveal_parent(&self, task_id: &str) -> Result<std::path::PathBuf, BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        let target = {
            let state = self.inner.lock_state();
            let Some(entry) = state.task(task_id) else {
                return Err(not_found_task());
            };
            entry.record.target_path.clone()
        };
        let parent = target
            .parent()
            .ok_or_else(|| invalid_state("target-invalid"))?
            .to_path_buf();
        let meta = std::fs::symlink_metadata(&parent).map_err(|_| {
            BrowserError::new(ErrorCode::StorageFailed, false).detail("target-missing")
        })?;
        if !meta.is_dir() {
            return Err(BrowserError::new(ErrorCode::StorageFailed, false).detail("target-missing"));
        }
        Ok(parent)
    }

    /// Open the folder that contains the task's target using the existing file
    /// browser opener. The file itself is never launched.
    pub fn reveal(&self, app: &tauri::AppHandle, task_id: &str) -> Result<(), BrowserError> {
        let _ = app;
        let parent = self.reveal_parent(task_id)?;
        crate::filebrowser::local::open_path(&parent)
            .map_err(|_| BrowserError::new(ErrorCode::StorageFailed, true).detail("reveal-failed"))
    }

    /// Route fingerprint recorded for a task, used by Core for resume
    /// comparison/display. Returns an empty string for unknown ids.
    pub fn route_version_for_task(&self, task: &DownloadTask) -> String {
        let state = self.inner.lock_state();
        state
            .task(&task.id)
            .map(|entry| entry.record.route_version.clone())
            .unwrap_or_default()
    }
}
