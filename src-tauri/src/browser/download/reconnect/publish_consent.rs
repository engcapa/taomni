//! Re-confirm an observed output after a verified transfer. No answer to
//! this decision can instantiate an HTTP client or another engine transfer.
use super::super::{
    destinations::View,
    offers::decisions::{reserved_elsewhere, unused_sibling},
    publish::ResolvedTarget,
    state::{ManagerState, TaskRecord},
};
use super::*;
use crate::browser::policy;
use std::path::Path;

fn ready(rec: &TaskRecord) -> bool {
    matches!(rec.state, DownloadState::Paused | DownloadState::Failed)
        && rec.publish_pending
        && rec.actual_sha256.is_some()
}
fn resolve(path: &Path) -> Result<ResolvedTarget, BrowserError> {
    publish::resolve_target(
        path.to_str()
            .ok_or_else(|| BrowserError::storage("target-invalid"))?,
    )
}
// A directory, link or otherwise ineligible incumbent cannot be replaced,
// but it must not strand the verified bytes in a correctly-owned directory.
fn observed(
    path: &Path,
    dir: &publish::DirIdentity,
) -> Result<(ResolvedTarget, bool), BrowserError> {
    let parent = publish::verify_dir_identity(dir)?;
    if path.parent() != Some(parent.as_path()) {
        return Err(BrowserError::storage("target-dir-changed"));
    }
    match resolve(path) {
        Ok(r) if &r.dir_identity == dir => Ok((r, false)),
        Ok(_) => Err(BrowserError::storage("target-dir-changed")),
        Err(e)
            if matches!(
                e.detail_id.as_deref(),
                Some("target-symlink" | "target-invalid")
            ) =>
        {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| policy::safe_selected_filename(n))
                .ok_or(e)?;
            Ok((
                ResolvedTarget {
                    canonical_parent: parent,
                    file_name: name.into(),
                    target: path.into(),
                    dir_identity: dir.clone(),
                    target_identity: Default::default(),
                },
                true,
            ))
        }
        Err(e) => Err(e),
    }
}
impl DownloadManager {
    pub(super) fn require_publish_consent(&self, task: &str) -> Result<bool, BrowserError> {
        if !self
            .inner
            .lock_state()
            .task(task)
            .is_some_and(|e| ready(&e.record))
        {
            return Ok(false);
        }
        let _gate = self
            .inner
            .budget
            .destinations
            .gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let ext = self.inner.budget.destinations.snapshot(&self.inner)?;
        let mut state = self.inner.lock_state();
        let entry = state.task(task).ok_or_else(not_found_task)?;
        let rec = &entry.record;
        if !ready(rec) {
            return Ok(false);
        }
        // If one is pending (including a second OS-picked path), retry isn't
        // a second vote. The owner can answer or explicitly cancel it.
        if state
            .decisions
            .iter()
            .any(|d| d.publish.is_some() && d.decision.task_id.as_deref() == Some(task))
        {
            return Ok(true);
        }
        let original = rec
            .dir_identity
            .as_ref()
            .ok_or_else(|| BrowserError::storage("target-dir-changed"))?;
        let parent = publish::verify_dir_identity(original)?;
        if !publish::inspect_partial(&rec.partial_path, &parent, task)?.exists {
            // A crash may already have renamed the partial. The local worker
            // verifies the final file and its origin mark, never the network.
            return Ok(false);
        }
        let (existing, unavailable) = observed(&rec.target_path, original)?;
        if !unavailable
            && rec.target_identity.as_ref() == Some(&existing.target_identity)
            && !ext.conflict(&existing)
            && !reserved_elsewhere(
                &state,
                &existing.target,
                &existing.dir_identity,
                None,
                Some(task),
            )
        {
            return Ok(false);
        }
        self.issue_publish(&mut state, task, &existing, &ext, unavailable)?;
        Ok(true)
    }
    fn issue_publish(
        &self,
        state: &mut ManagerState,
        task: &str,
        r: &ResolvedTarget,
        ext: &View,
        unavailable: bool,
    ) -> Result<ChooseOutcome, BrowserError> {
        let entry = state.task(task).ok_or_else(not_found_task)?;
        if !ready(&entry.record) {
            return Err(invalid_state("task-changed"));
        }
        let owner = entry.owner_window.clone();
        let version = entry.record.version;
        let risk = policy::download_risk(
            &entry.record.file_name,
            &r.file_name,
            entry.record.content_type.as_deref(),
        );
        let warning = quota::warning(
            risk,
            quota::low_space(&r.canonical_parent, &self.inner.paths.data),
        );
        let blocked = ext.conflict(r)
            || reserved_elsewhere(state, &r.target, &r.dir_identity, None, Some(task));
        let old: Vec<_> = state
            .decisions
            .iter()
            .filter(|d| d.publish.is_some() && d.decision.task_id.as_deref() == Some(task))
            .map(|d| d.decision.decision_id.clone())
            .collect();
        state
            .decisions
            .retain(|d| !old.contains(&d.decision.decision_id));
        if !old.is_empty() {
            offers::emit_removals(&self.inner, &owner, None, old);
        }
        let decision = DownloadDecision {
            decision_id: uuid::Uuid::new_v4().to_string(),
            kind: "publish-target".into(),
            route_label: None,
            warning_code: warning.map(str::to_owned),
            offer_id: None,
            task_id: Some(task.into()),
            file_name: Some(r.file_name.clone()),
            target_path: Some(r.target.to_string_lossy().into_owned()),
            message_code: Some(
                if unavailable {
                    "target-unavailable"
                } else if blocked {
                    "target-reserved"
                } else if r.target_identity.existed {
                    "target-changed"
                } else {
                    "publish-new-target"
                }
                .into(),
            ),
        };
        let id = decision.decision_id.clone();
        state.decisions.push(DecisionEntry {
            publish: Some((
                version,
                state::now_ms().saturating_add(DOWNLOAD_OFFER_TTL_MS),
            )),
            route: None,
            decision: decision.clone(),
            owner_window: owner.clone(),
            offer_id: String::new(),
            target_path: r.target.clone(),
            dir_identity: r.dir_identity.clone(),
            target_identity: r.target_identity.clone(),
        });
        self.inner.emit(
            DownloadDelta {
                decision: Some(decision),
                ..Default::default()
            },
            Some(&owner),
        );
        Ok(ChooseOutcome {
            decision_id: Some(id),
            ..Default::default()
        })
    }
    fn reviewed(state: &ManagerState, id: &str) -> Result<(DecisionEntry, String), BrowserError> {
        let d = state
            .decision(id)
            .cloned()
            .ok_or_else(|| invalid_state("decision-not-found"))?;
        let (version, until) = d.publish.ok_or_else(|| invalid_state("invalid-decision"))?;
        let task = d.decision.task_id.clone().ok_or_else(not_found_task)?;
        let e = state.task(&task).ok_or_else(not_found_task)?;
        if until <= state::now_ms()
            || e.owner_window != d.owner_window
            || e.record.version != version
            || !ready(&e.record)
        {
            return Err(BrowserError::stale_owner("task-changed"));
        }
        Ok((d, task))
    }
    /// This method is not an IPC action. Only the actual OS chooser supplies
    /// the path; it requests a new review, never authorizes a publication.
    pub(crate) fn reselect_publish(
        &self,
        owner: &str,
        id: &str,
        path: &Path,
    ) -> Result<ChooseOutcome, BrowserError> {
        let _gate = self
            .inner
            .budget
            .destinations
            .gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let ext = self.inner.budget.destinations.snapshot(&self.inner)?;
        let mut state = self.inner.lock_state();
        let (d, task) = Self::reviewed(&state, id)?;
        if d.owner_window != owner {
            return Err(BrowserError::stale_owner("decision-owner"));
        }
        let r = resolve(path)?;
        self.issue_publish(&mut state, &task, &r, &ext, false)
    }
    pub(in crate::browser::download) fn answer_publish(
        &self,
        id: &str,
        choice: &str,
    ) -> Result<ChooseOutcome, BrowserError> {
        let gate = self
            .inner
            .budget
            .destinations
            .gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let ext = if choice == "cancel" {
            View::default()
        } else {
            self.inner.budget.destinations.snapshot(&self.inner)?
        };
        let mut state = self.inner.lock_state();
        let (d, task) = Self::reviewed(&state, id)?;
        if choice == "cancel" {
            state.decisions.retain(|v| v.decision.decision_id != id);
            offers::emit_removals(&self.inner, &d.owner_window, None, vec![id.into()]);
            return Ok(ChooseOutcome {
                cancelled: true,
                ..Default::default()
            });
        }
        let (mut r, unavailable) = observed(&d.target_path, &d.dir_identity)?;
        if unavailable != (d.decision.message_code.as_deref() == Some("target-unavailable"))
            || r.dir_identity != d.dir_identity
            || r.target_identity != d.target_identity
            || r.target != d.target_path
        {
            return self.issue_publish(&mut state, &task, &r, &ext, unavailable);
        }
        let occupied = unavailable
            || ext.conflict(&r)
            || reserved_elsewhere(&state, &r.target, &r.dir_identity, None, Some(&task));
        match choice {
            "keep-both" => r = unused_sibling(&state, None, Some(&task), &r, &ext)?,
            "overwrite" | "save-here" if occupied => {
                return self.issue_publish(&mut state, &task, &r, &ext, unavailable);
            }
            "overwrite"
                if r.target_identity.existed
                    && d.decision.message_code.as_deref() == Some("target-changed") => {}
            "save-here"
                if !r.target_identity.existed
                    && d.decision.message_code.as_deref() == Some("publish-new-target") => {}
            _ => return Err(invalid_state("invalid-choice")),
        }
        let e = state.task_mut(&task).ok_or_else(not_found_task)?;
        let previous = e.record.clone();
        let moved = super::relocate::stage(&self.inner.paths, &previous, &r)?;
        let rec = &mut e.record;
        rec.file_name = r.file_name.clone();
        rec.target_path = r.target.clone();
        rec.target_display = r.target.to_string_lossy().into_owned();
        rec.partial_path = publish::partial_path_for(&r.canonical_parent, &task);
        rec.dir_identity = Some(r.dir_identity);
        rec.target_identity = Some(r.target_identity);
        rec.dedupe_key = publish::dedupe_key_for(&rec.url, &rec.target_path);
        rec.overwrite = choice == "overwrite";
        rec.state = DownloadState::Connecting;
        rec.error = None;
        rec.restart_reason = None;
        rec.can_cleanup = false;
        rec.retry_restarts = false;
        state::touch(rec);
        let payload = rec.to_task();
        if let Err(err) = self.inner.persist(&state) {
            state.task_mut(&task).unwrap().record = previous;
            return Err(err);
        }
        if let Some(m) = moved {
            m.commit();
        }
        state.decisions.retain(|v| v.decision.decision_id != id);
        offers::emit_removals(&self.inner, &d.owner_window, None, vec![id.into()]);
        self.inner.emit(
            DownloadDelta {
                task: Some(payload),
                ..Default::default()
            },
            Some(&d.owner_window),
        );
        drop(state);
        drop(gate);
        self.inner.spawn_worker(&task, WorkerMode::LocalPublish)?;
        Ok(ChooseOutcome {
            task_id: Some(task),
            ..Default::default()
        })
    }
}
