//! Short-lived download offers, save-path choices, overwrite decisions and
//! de-duplication against active/paused tasks.

use super::DownloadManager;
use super::engine;
use super::http::normalize_digest_hint;
pub(crate) use super::offer_gc::{emit_removals, prune_expired, removal_delta};
use super::publish::{self, ResolvedTarget};
use super::state::{
    DEFAULT_OWNER, DecisionEntry, Inner, ManagerState, OfferEntry, PreparedOffer, TaskEntry,
    TaskRecord, now_ms, owner_label, touch,
};
use super::transfer::WorkerMode;
use crate::browser::model::{
    BrowserError, DownloadDecision, DownloadDelta, DownloadOffer, DownloadState, DownloadTransport,
    ErrorCode,
};
use crate::browser::policy;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Request metadata handed to `create_offer`. Mirrors the native driver's
/// `DownloadRequested` event without coupling the download service to the
/// platform driver implementation.
#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub tab_id: String,
    pub url: String,
    pub method: String,
    pub suggested_name: String,
    pub size: Option<u64>,
    pub mime: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub digest_sha256: Option<String>,
    /// R08 transfer classification from the native driver.
    pub transport: DownloadTransport,
    /// Final response URI after native redirects (`Some` for replay-safe
    /// public GETs from the Linux driver; `None` for legacy callers).
    pub final_url: Option<String>,
    /// Native response status code when available.
    pub status: Option<u16>,
    /// Opaque engine transfer id; required iff `transport` is `EngineManaged`.
    pub engine_transfer_id: Option<String>,
    /// Route version in effect when the request was intercepted.
    pub route_version: Option<String>,
}

/// Result of `choose`/`answer`: which task/decision now owns the user's choice.
/// `reused_task_id` is set when an existing active/paused task already owns the
/// same URL and target path (de-duplication).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChooseOutcome {
    pub task_id: Option<String>,
    pub decision_id: Option<String>,
    pub reused_task_id: Option<String>,
    pub cancelled: bool,
}

fn stale(detail: &str) -> BrowserError {
    BrowserError::stale_owner(detail)
}

fn not_found(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::NotFound, false).detail(detail)
}

fn unsupported(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::Unsupported, false).detail(detail)
}

fn shutting_down() -> BrowserError {
    BrowserError::new(ErrorCode::Unavailable, false).detail("shutting-down")
}

fn take_offer(state: &mut ManagerState, offer_id: &str) -> Option<OfferEntry> {
    let index = state
        .offers
        .iter()
        .position(|entry| entry.offer.offer_id == offer_id)?;
    Some(state.offers.remove(index))
}

fn take_decisions_for_offer(state: &mut ManagerState, offer_id: &str) -> Vec<DecisionEntry> {
    let mut removed = Vec::new();
    let mut keep = Vec::with_capacity(state.decisions.len());
    for decision in state.decisions.drain(..) {
        if decision.offer_id == offer_id {
            removed.push(decision);
        } else {
            keep.push(decision);
        }
    }
    state.decisions = keep;
    removed
}

fn take_decision(state: &mut ManagerState, decision_id: &str) -> Option<DecisionEntry> {
    let index = state
        .decisions
        .iter()
        .position(|entry| entry.decision.decision_id == decision_id)?;
    Some(state.decisions.remove(index))
}

impl DownloadManager {
    /// Create a short-lived offer. Only `ManagedGet` requires an HTTP(S) GET
    /// proven replay-safe by the driver: the observed method must be `GET`,
    /// and the final response URI, status and MIME type must have been read
    /// from the native response (a missing fact is never guessed). The final
    /// URI must equal the requested URL (any redirect is engine-owned).
    /// `EngineManaged` offers accept any method (including `UNKNOWN`) and bind
    /// the opaque engine transfer id. Invalid/non-replayable requests are
    /// rejected before any offer exists.
    pub fn create_offer(
        &self,
        request: DownloadRequest,
        owner_window: &str,
    ) -> Result<Option<DownloadOffer>, BrowserError> {
        prune_expired(&self.inner);
        if self.inner.shutdown.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        let transport = request.transport;
        let raw_method = request.method.trim();
        let method = if raw_method.is_empty() {
            "UNKNOWN".to_string()
        } else if raw_method.eq_ignore_ascii_case("GET") {
            "GET".to_string()
        } else {
            raw_method.to_ascii_uppercase().chars().take(16).collect()
        };
        if transport == DownloadTransport::ManagedGet && method != "GET" {
            return Err(unsupported("non-replayable-download"));
        }
        let mut parsed = policy::validate_web_url(&request.url)?;
        parsed.set_fragment(None);
        let url = parsed.to_string();
        if policy::is_reserved_address(&parsed) {
            return Err(BrowserError::policy_denied("reserved-address"));
        }
        // Validate the native final response URI; it is bound to the offer and
        // checked again for every managed replay.
        let final_url = match request
            .final_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(raw) => {
                let mut resolved = policy::validate_web_url(raw)?;
                if policy::is_reserved_address(&resolved) {
                    return Err(BrowserError::policy_denied("reserved-address"));
                }
                resolved.set_fragment(None);
                Some(resolved.to_string())
            }
            None => None,
        };
        let expected_final_url = match transport {
            DownloadTransport::ManagedGet => {
                let Some(final_url) = final_url else {
                    // Without the native final URL we cannot prove the replay
                    // ends on the same representation; never guess a public
                    // GET from request metadata alone.
                    return Err(unsupported("final-url-missing"));
                };
                if final_url != url {
                    // A redirected request depends on redirect/site identity;
                    // it may never replay as a plain GET.
                    return Err(unsupported("redirected-download"));
                }
                Some(final_url)
            }
            DownloadTransport::EngineManaged => final_url,
        };
        let engine_transfer_id = match transport {
            DownloadTransport::ManagedGet => {
                if request.engine_transfer_id.is_some() {
                    return Err(unsupported("transport-mismatch"));
                }
                None
            }
            DownloadTransport::EngineManaged => {
                // Engine capture requires a live engine and an opaque,
                // path-safe transfer id (never a URL/filename).
                if self.inner.engine_hooks().is_none() {
                    return Err(unsupported("engine-unavailable"));
                }
                let id = request
                    .engine_transfer_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| engine::valid_transfer_id(id))
                    .ok_or_else(|| unsupported("engine-transfer-id"))?;
                if let Some(status) = request.status {
                    if !(200..=299).contains(&status) {
                        let detail = if matches!(status, 401 | 403) {
                            "auth-required"
                        } else {
                            "unsupported-response"
                        };
                        return Err(
                            BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
                        );
                    }
                }
                Some(id.to_owned())
            }
        };
        if transport == DownloadTransport::ManagedGet {
            let Some(status) = request.status else {
                return Err(unsupported("status-missing"));
            };
            if status != 200 {
                return Err(unsupported("non-200-response"));
            }
            if request
                .mime
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .is_none()
            {
                return Err(unsupported("mime-missing"));
            }
        }
        let display_host = policy::display_host(&url);
        let suggested_name = policy::sanitize_download_filename(&request.suggested_name);
        let digest_sha256 = request
            .digest_sha256
            .as_deref()
            .and_then(normalize_digest_hint);
        if request
            .digest_sha256
            .as_deref()
            .is_some_and(|raw| !raw.trim().is_empty())
            && digest_sha256.is_none()
        {
            tracing::warn!("ignoring unparseable driver digest hint for browser download");
        }
        let now = now_ms();
        let ttl = self.inner.offer_ttl_ms.load(Ordering::Acquire).max(1);
        let tab_id = Some(request.tab_id.trim().to_owned()).filter(|id| !id.is_empty());
        let mime = request
            .mime
            .map(|value| value.trim().chars().take(255).collect::<String>())
            .filter(|value| !value.is_empty());
        let route_version = request
            .route_version
            .map(|value| value.trim().chars().take(128).collect::<String>())
            .filter(|value| !value.is_empty());
        let offer = DownloadOffer {
            offer_id: uuid::Uuid::new_v4().to_string(),
            tab_id,
            suggested_name,
            size: request.size,
            mime: mime.clone(),
            kind: transport.offer_kind().into(),
            created_at: now,
            expires_at: now.saturating_add(ttl),
        };
        let owner = owner_label(Some(owner_window));
        let entry = OfferEntry {
            offer: offer.clone(),
            owner_window: owner.clone(),
            prepared: PreparedOffer {
                transport,
                url,
                expected_final_url,
                expected_mime: mime,
                origin_method: Some(method),
                digest_sha256,
                etag: clean_header(request.etag, 1024),
                last_modified: clean_header(request.last_modified, 512),
                display_host,
                engine_transfer_id,
                route_version,
            },
        };
        let mut state = self.inner.lock_state();
        state.offers.push(entry);
        self.inner.emit(
            DownloadDelta {
                offer: Some(offer.clone()),
                ..Default::default()
            },
            Some(&owner),
        );
        Ok(Some(offer))
    }

    /// Handle the native save dialog result. `path = None`/empty cancels the
    /// choice: the offer is removed and no task, partial or file is created.
    pub fn choose(
        &self,
        offer_id: &str,
        path: Option<&str>,
        overwrite: bool,
    ) -> Result<(), BrowserError> {
        self.choose_with_outcome(offer_id, path, overwrite)
            .map(|_| ())
    }

    /// Same as [`choose`] but reports the created/reused task id or the
    /// overwrite confirmation decision id for the caller's notice/focus logic.
    pub fn choose_with_outcome(
        &self,
        offer_id: &str,
        path: Option<&str>,
        overwrite: bool,
    ) -> Result<ChooseOutcome, BrowserError> {
        let expired = prune_expired(&self.inner);
        if self.inner.shutdown.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        let mut state = self.inner.lock_state();
        let Some(offer) = state.offer(offer_id) else {
            if state.was_consumed(offer_id) {
                return Err(stale("offer-used"));
            }
            if expired.iter().any(|id| id == offer_id) {
                return Err(stale("offer-expired"));
            }
            return Err(not_found("offer-not-found"));
        };
        let owner = offer.owner_window.clone();
        let cleaned_path = path.map(str::trim).filter(|value| !value.is_empty());
        let Some(path) = cleaned_path else {
            // Cancel without writing anything.
            let offer = take_offer(&mut state, offer_id);
            let engine_transfer = offer
                .as_ref()
                .and_then(|entry| entry.prepared.engine_transfer_id.clone());
            let decisions = take_decisions_for_offer(&mut state, offer_id);
            state.remember_consumed(offer_id);
            let decision_ids: Vec<String> = decisions
                .iter()
                .map(|entry| entry.decision.decision_id.clone())
                .collect();
            emit_removals(&self.inner, &owner, Some(offer_id.to_owned()), decision_ids);
            drop(state);
            // Cancel at path choice creates no task/artifact; an engine-managed
            // capture is aborted and its private temp removed.
            self.inner.cancel_engine(engine_transfer.as_deref());
            return Ok(ChooseOutcome {
                cancelled: true,
                ..Default::default()
            });
        };
        let resolved = publish::resolve_target(path)?;
        let outcome = self.finish_choice_locked(&mut state, offer_id, resolved, overwrite, None)?;
        drop(state);
        spawn_for_outcome(&self.inner, &outcome);
        Ok(outcome)
    }

    /// Answer a pending decision (`overwrite` decisions are the only kind the
    /// manager currently creates). `"overwrite"` proceeds with the chosen
    /// path; `"cancel"` removes the offer and decision; `"restart"`/`"cleanup"`
    /// route to `retry`/`cleanup` for future decision kinds.
    pub fn answer(&self, decision_id: &str, choice: &str) -> Result<(), BrowserError> {
        self.answer_with_outcome(decision_id, choice).map(|_| ())
    }

    pub fn answer_with_outcome(
        &self,
        decision_id: &str,
        choice: &str,
    ) -> Result<ChooseOutcome, BrowserError> {
        let _expired = prune_expired(&self.inner);
        if self.inner.shutdown.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        let choice = choice.trim().to_ascii_lowercase();
        let mut state = self.inner.lock_state();
        let Some(entry) = state.decision(decision_id).cloned() else {
            return Err(not_found("decision-not-found"));
        };
        match entry.decision.kind.as_str() {
            "overwrite" => {
                let owner = entry.owner_window.clone();
                let Some(offer_id) = entry.decision.offer_id.clone() else {
                    return Err(not_found("decision-offer-missing"));
                };
                match choice.as_str() {
                    "overwrite" => {
                        if state.offer(&offer_id).is_none() {
                            let _ = take_decision(&mut state, decision_id);
                            emit_removals(&self.inner, &owner, None, vec![decision_id.to_owned()]);
                            return Err(stale("offer-expired"));
                        }
                        let target_text = entry.target_path.to_string_lossy().into_owned();
                        let resolved = publish::resolve_target(&target_text)?;
                        let outcome = self.finish_choice_locked(
                            &mut state,
                            &offer_id,
                            resolved,
                            true,
                            Some(decision_id.to_owned()),
                        )?;
                        drop(state);
                        spawn_for_outcome(&self.inner, &outcome);
                        return Ok(outcome);
                    }
                    "cancel" => {
                        let offer = take_offer(&mut state, &offer_id);
                        let engine_transfer = offer
                            .as_ref()
                            .and_then(|entry| entry.prepared.engine_transfer_id.clone());
                        let decisions = take_decisions_for_offer(&mut state, &offer_id);
                        state.remember_consumed(&offer_id);
                        let decision_ids: Vec<String> = decisions
                            .iter()
                            .map(|entry| entry.decision.decision_id.clone())
                            .collect();
                        emit_removals(&self.inner, &owner, Some(offer_id.clone()), decision_ids);
                        drop(state);
                        self.inner.cancel_engine(engine_transfer.as_deref());
                        return Ok(ChooseOutcome {
                            cancelled: true,
                            ..Default::default()
                        });
                    }
                    _ => Err(unsupported("invalid-choice")),
                }
            }
            "cleanup" | "restart" => {
                let task_id = entry.decision.task_id.clone();
                let owner = entry.owner_window.clone();
                drop(state);
                match (entry.decision.kind.as_str(), choice.as_str()) {
                    ("cleanup", "cleanup") => {
                        if let Some(id) = task_id.as_deref() {
                            self.cleanup(id)?;
                        }
                    }
                    ("restart", "restart") => {
                        if let Some(id) = task_id.as_deref() {
                            self.retry(id)?;
                        }
                    }
                    (_, "cancel" | "keep") => {}
                    _ => return Err(unsupported("invalid-choice")),
                }
                let mut state = self.inner.lock_state();
                let _ = take_decision(&mut state, decision_id);
                emit_removals(&self.inner, &owner, None, vec![decision_id.to_owned()]);
                let _ = task_id;
                Ok(ChooseOutcome {
                    cancelled: choice == "cancel" || choice == "keep",
                    ..Default::default()
                })
            }
            _ => Err(unsupported("decision-kind")),
        }
    }

    /// Shared tail of `choose`, `answer("overwrite")` and dedupe: assumes the
    /// state lock is held and the offer still exists.
    fn finish_choice_locked(
        &self,
        state: &mut ManagerState,
        offer_id: &str,
        resolved: ResolvedTarget,
        overwrite: bool,
        answered_decision: Option<String>,
    ) -> Result<ChooseOutcome, BrowserError> {
        let Some(offer) = state.offer(offer_id) else {
            return Err(stale("offer-expired"));
        };
        let owner = offer.owner_window.clone();
        let url = offer.prepared.url.clone();
        let dedupe_key = publish::dedupe_key_for(&url, &resolved.target);
        // De-duplicate against active/paused tasks that own the same URL and
        // target path: focus the existing task instead of starting a second one.
        let existing = state
            .tasks
            .iter()
            .find(|entry| {
                entry.record.dedupe_key == dedupe_key
                    && matches!(
                        entry.record.state,
                        DownloadState::Connecting
                            | DownloadState::Downloading
                            | DownloadState::Verifying
                            | DownloadState::Pausing
                            | DownloadState::Paused
                    )
            })
            .map(|entry| {
                (
                    entry.record.to_task(),
                    entry.record.id.clone(),
                    entry.owner_window.clone(),
                )
            });
        if let Some((task, task_id, task_owner)) = existing {
            let offer = take_offer(state, offer_id);
            let engine_transfer = offer
                .as_ref()
                .and_then(|entry| entry.prepared.engine_transfer_id.clone());
            let decisions = take_decisions_for_offer(state, offer_id);
            if let Some(decision_id) = &answered_decision {
                if !decisions
                    .iter()
                    .any(|d| &d.decision.decision_id == decision_id)
                {
                    let _ = take_decision(state, decision_id);
                }
            }
            state.remember_consumed(offer_id);
            // De-duplicating onto an existing task must abort this offer's
            // engine capture and remove its unused private temp.
            self.inner.cancel_engine(engine_transfer.as_deref());
            let decision_ids: Vec<String> = decisions
                .iter()
                .filter(|d| Some(&d.decision.decision_id) != answered_decision.as_ref())
                .map(|entry| entry.decision.decision_id.clone())
                .collect();
            if task_owner == owner {
                let mut delta = DownloadDelta {
                    task: Some(task),
                    ..Default::default()
                };
                delta.removed_offer_id = Some(offer_id.to_owned());
                delta.removed_decision_id = decision_ids.first().cloned();
                self.inner.emit(delta, Some(&owner));
                for extra in decision_ids.iter().skip(1) {
                    emit_removals(&self.inner, &owner, None, vec![extra.clone()]);
                }
            } else {
                self.inner.emit(
                    DownloadDelta {
                        task: Some(task),
                        ..Default::default()
                    },
                    Some(&task_owner),
                );
                emit_removals(&self.inner, &owner, Some(offer_id.to_owned()), decision_ids);
            }
            return Ok(ChooseOutcome {
                reused_task_id: Some(task_id),
                ..Default::default()
            });
        }
        if resolved.target_identity.existed && !overwrite {
            // Requires an explicit overwrite confirmation before any task
            // exists. Keep the offer alive while the decision is pending.
            let existing_decision = state
                .decisions
                .iter()
                .find(|entry| entry.offer_id == offer_id)
                .map(|entry| {
                    (
                        entry.decision.decision_id.clone(),
                        entry.target_path.clone(),
                    )
                });
            if let Some((decision_id, path)) = existing_decision {
                if path == resolved.target {
                    return Ok(ChooseOutcome {
                        decision_id: Some(decision_id),
                        ..Default::default()
                    });
                }
                let _ = take_decision(state, &decision_id);
                let mut delta = removal_delta(None, Some(decision_id));
                delta.decision = None;
                self.inner.emit(delta, Some(&owner));
            }
            let decision = DownloadDecision {
                decision_id: uuid::Uuid::new_v4().to_string(),
                kind: "overwrite".into(),
                offer_id: Some(offer_id.to_owned()),
                task_id: None,
                file_name: Some(resolved.file_name.clone()),
                target_path: Some(resolved.target.to_string_lossy().into_owned()),
                message_code: Some("target-exists".into()),
            };
            let decision_id = decision.decision_id.clone();
            state.decisions.push(DecisionEntry {
                decision: decision.clone(),
                owner_window: owner.clone(),
                offer_id: offer_id.to_owned(),
                target_path: resolved.target.clone(),
                overwrite: true,
            });
            self.inner.emit(
                DownloadDelta {
                    decision: Some(decision),
                    ..Default::default()
                },
                Some(&owner),
            );
            return Ok(ChooseOutcome {
                decision_id: Some(decision_id),
                ..Default::default()
            });
        }
        self.create_task_locked(state, offer_id, resolved, overwrite, answered_decision)
    }

    /// Create the task record, persist it before any network starts, remove
    /// the offer/decisions and emit the initial delta. The caller holds the
    /// state lock; the worker is spawned after the lock is released.
    fn create_task_locked(
        &self,
        state: &mut ManagerState,
        offer_id: &str,
        resolved: ResolvedTarget,
        overwrite: bool,
        answered_decision: Option<String>,
    ) -> Result<ChooseOutcome, BrowserError> {
        let Some(offer) = state.offer(offer_id) else {
            return Err(stale("offer-expired"));
        };
        let owner = offer.owner_window.clone();
        let now = now_ms();
        let task_id = uuid::Uuid::new_v4().to_string();
        let partial_path = publish::partial_path_for(&resolved.canonical_parent, &task_id);
        let dedupe_key = publish::dedupe_key_for(&offer.prepared.url, &resolved.target);
        let expected_digest = offer.prepared.digest_sha256.clone();
        let record = TaskRecord {
            id: task_id.clone(),
            transport: offer.prepared.transport,
            file_name: resolved.file_name.clone(),
            target_path: resolved.target.clone(),
            target_display: resolved.target.to_string_lossy().into_owned(),
            partial_path,
            tab_id: offer.offer.tab_id.clone(),
            display_host: offer.prepared.display_host.clone(),
            url: offer.prepared.url.clone(),
            expected_final_url: offer.prepared.expected_final_url.clone(),
            origin_method: offer.prepared.origin_method.clone(),
            engine_transfer_id: offer.prepared.engine_transfer_id.clone(),
            dedupe_key,
            etag: offer.prepared.etag.clone(),
            strong_etag: offer
                .prepared
                .etag
                .clone()
                .filter(|value| super::http::is_strong_etag(value)),
            last_modified: offer.prepared.last_modified.clone(),
            content_type: offer.prepared.expected_mime.clone(),
            content_encoding: None,
            expected_sha256: expected_digest.clone(),
            digest_source: expected_digest.as_ref().map(|_| "request".to_owned()),
            actual_sha256: None,
            checksum_kind: expected_digest.as_ref().map(|_| "sha-256".to_owned()),
            expected_total: None,
            offer_total: offer.offer.size,
            received_bytes: 0,
            total_bytes: offer.offer.size,
            bytes_per_second: None,
            eta_seconds: None,
            state: DownloadState::Connecting,
            error: None,
            restart_reason: None,
            restarted: false,
            route_changed: false,
            route: "pending".into(),
            route_version: offer.prepared.route_version.clone().unwrap_or_default(),
            overwrite,
            target_identity: Some(resolved.target_identity.clone()),
            dir_identity: Some(resolved.dir_identity.clone()),
            publish_pending: false,
            retry_restarts: false,
            can_cleanup: false,
            created_at: now,
            updated_at: now,
            completed_at: None,
            version: 1,
        };
        state.tasks.push(TaskEntry {
            record,
            owner_window: owner.clone(),
            control: None,
        });
        if let Err(error) = self.inner.persist(state) {
            state.tasks.pop();
            return Err(error);
        }
        let _ = take_offer(state, offer_id);
        let decisions = take_decisions_for_offer(state, offer_id);
        state.remember_consumed(offer_id);
        let mut decision_ids: Vec<String> = decisions
            .iter()
            .map(|entry| entry.decision.decision_id.clone())
            .collect();
        if let Some(answered) = answered_decision {
            if !decision_ids.contains(&answered) {
                decision_ids.push(answered);
            }
        }
        let task = state
            .task(&task_id)
            .map(|entry| entry.record.to_task())
            .ok_or_else(|| not_found("task-not-found"))?;
        let mut delta = DownloadDelta {
            task: Some(task),
            removed_offer_id: Some(offer_id.to_owned()),
            ..Default::default()
        };
        delta.removed_decision_id = decision_ids.first().cloned();
        self.inner.emit(delta, Some(&owner));
        for extra in decision_ids.iter().skip(1) {
            emit_removals(&self.inner, &owner, None, vec![extra.clone()]);
        }
        Ok(ChooseOutcome {
            task_id: Some(task_id),
            ..Default::default()
        })
    }
}

/// Start the worker after the state lock has been released so the initial
/// `Connecting` delta is always emitted before any worker transition. A spawn
/// failure is already turned into a `Failed` task by `spawn_worker`.
fn spawn_for_outcome(inner: &Arc<Inner>, outcome: &ChooseOutcome) {
    if let Some(task_id) = &outcome.task_id {
        let _ = inner.spawn_worker(task_id, WorkerMode::Normal);
    }
}

fn clean_header(value: Option<String>, max: usize) -> Option<String> {
    value
        .map(|raw| raw.trim().chars().take(max).collect::<String>())
        .filter(|value| !value.is_empty())
}

/// Used by `create_offer` tests and callers that only need the default owner.
pub(crate) fn default_owner() -> String {
    DEFAULT_OWNER.to_owned()
}

/// Touch helper re-exported for modules that advance a task version.
pub(crate) fn bump(record: &mut TaskRecord) {
    touch(record);
}

#[cfg(test)]
#[path = "tests/offers.rs"]
mod tests;
