//! Resume and retry: local publication never requires network consent.
use super::*;

impl DownloadManager {
    /// Resume a paused task using the current route. A publish-pending task is
    /// verified and published locally without any network request. If the
    /// route cannot be resolved the worker marks the task `PROXY_FAILED`
    /// (retryable) and never falls back to direct.
    pub fn resume(&self, task_id: &str) -> Result<(), BrowserError> {
        self.resume_at(task_id, self.inner.proxy_route())
    }
    pub(crate) fn resume_at(
        &self,
        task_id: &str,
        route: Result<ResolvedEgress, BrowserError>,
    ) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        if self.require_publish_consent(task_id)? {
            return Ok(());
        }
        if self
            .require_route_consent(task_id, "resume", route.as_ref().ok())?
            .is_some()
        {
            return Ok(());
        }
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
                } else if entry.record.transport == DownloadTransport::EngineManaged {
                    WorkerMode::ResumeEngine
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
        self.retry_at(task_id, self.inner.proxy_route())
    }
    pub(crate) fn retry_at(
        &self,
        task_id: &str,
        route: Result<ResolvedEgress, BrowserError>,
    ) -> Result<(), BrowserError> {
        let _ = offers::prune_expired(&self.inner);
        if self.require_publish_consent(task_id)? {
            return Ok(());
        }
        if self
            .require_route_consent(task_id, "retry", route.as_ref().ok())?
            .is_some()
        {
            return Ok(());
        }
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
            if self.inner.paths.private_browser() {
                let e = state.task(task_id).ok_or_else(not_found_task)?;
                // A restart creates/recognizes its own private partial. A
                // pre-existing unrelated same-name file is never truncated.
                drop(super::private_parts::open(
                    &self.inner.paths,
                    &e.record,
                    &parent,
                    None,
                )?);
            } else {
                publish::reset_partial(&partial, &parent, task_id)?;
            }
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
}

mod publish_consent;
mod relocate;
mod route_consent;
