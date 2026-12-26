//! One-time, expiring approval of the exact new egress before reconnecting.
//! Only the secret-free route label crosses IPC, never proxy credentials.
use super::*;
use crate::browser::model::DownloadDecision;

impl DownloadManager {
    pub(super) fn require_route_consent(
        &self,
        id: &str,
        operation: &str,
        route: Option<&ResolvedEgress>,
    ) -> Result<Option<String>, BrowserError> {
        if self.inner.shutdown.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        let Some(route) = route else { return Ok(None) };
        let mut state = self.inner.lock_state();
        let entry = state.task(id).ok_or_else(not_found_task)?;
        let rec = &entry.record;
        if rec.transport != DownloadTransport::ManagedGet
            || rec.publish_pending
            || rec.route_version.is_empty()
            || rec.route_version == route.version
            || !(match operation {
                "resume" => rec.state == DownloadState::Paused,
                "retry" => matches!(
                    rec.state,
                    DownloadState::Failed
                        | DownloadState::Cancelled
                        | DownloadState::RestartRequired
                        | DownloadState::NeedsSource
                ),
                _ => false,
            })
        {
            return Ok(None);
        }
        let owner = entry.owner_window.clone();
        let dir = rec
            .dir_identity
            .clone()
            .ok_or_else(|| BrowserError::storage("target-dir-identity"))?;
        let target = rec.target_path.clone();
        let identity = rec.target_identity.clone().unwrap_or_default();
        let file = rec.file_name.clone();
        let now = state::now_ms();
        if let Some(d) = state.decisions.iter().find(|d| {
            d.decision.task_id.as_deref() == Some(id)
                && d.route.as_ref().is_some_and(|(op, ver, until)| {
                    op == operation && ver == &route.version && *until > now
                })
        }) {
            return Ok(Some(d.decision.decision_id.clone()));
        }
        let old: Vec<_> = state
            .decisions
            .iter()
            .filter(|d| d.route.is_some() && d.decision.task_id.as_deref() == Some(id))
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
            kind: "route".into(),
            warning_code: None,
            route_label: Some(route.label.clone()),
            offer_id: None,
            task_id: Some(id.into()),
            file_name: Some(file),
            target_path: None,
            message_code: Some("route-confirmation-required".into()),
        };
        let decision_id = decision.decision_id.clone();
        state.decisions.push(DecisionEntry {
            decision: decision.clone(),
            owner_window: owner.clone(),
            offer_id: String::new(),
            target_path: target,
            dir_identity: dir,
            target_identity: identity,
            publish: None,
            route: Some((
                operation.into(),
                route.version.clone(),
                now.saturating_add(DOWNLOAD_OFFER_TTL_MS),
            )),
        });
        self.inner.emit(
            DownloadDelta {
                decision: Some(decision),
                ..Default::default()
            },
            Some(&owner),
        );
        Ok(Some(decision_id))
    }

    pub(crate) fn answer_route(
        &self,
        id: &str,
        choice: &str,
        resolved: Result<ResolvedEgress, BrowserError>,
    ) -> Result<ChooseOutcome, BrowserError> {
        if !matches!(choice, "cancel" | "use-route") {
            return Err(invalid_state("invalid-choice"));
        }
        let mut state = self.inner.lock_state();
        let index = state
            .decisions
            .iter()
            .position(|d| d.decision.decision_id == id && d.route.is_some())
            .ok_or_else(|| invalid_state("decision-not-found"))?;
        let d = state.decisions.remove(index);
        let owner = d.owner_window;
        offers::emit_removals(&self.inner, &owner, None, vec![id.into()]);
        let (op, quoted, until) = d.route.expect("route checked");
        let task = d.decision.task_id.as_deref().ok_or_else(not_found_task)?;
        if choice == "cancel" {
            return Ok(ChooseOutcome {
                cancelled: true,
                ..Default::default()
            });
        }
        if until <= state::now_ms() {
            return Err(BrowserError::stale_owner("decision-expired"));
        }
        let entry = state.task_mut(task).ok_or_else(not_found_task)?;
        if entry.owner_window != owner {
            return Err(BrowserError::stale_owner("task-owner"));
        }
        if (op == "resume" && entry.record.state != DownloadState::Paused)
            || (op == "retry"
                && !matches!(
                    entry.record.state,
                    DownloadState::Failed
                        | DownloadState::Cancelled
                        | DownloadState::RestartRequired
                        | DownloadState::NeedsSource
                ))
        {
            return Err(invalid_state("task-changed"));
        }
        let route = resolved?;
        if route.version != quoted {
            drop(state);
            let decision_id = self.require_route_consent(task, &op, Some(&route))?;
            // Even if settings reverted, this answer never resumes behind the
            // user's back. They can resume explicitly in the unchanged route.
            return Ok(ChooseOutcome {
                decision_id,
                ..Default::default()
            });
        }
        entry.record.route_version = route.version.clone();
        entry.record.route = route.label.clone();
        entry.record.route_changed = true;
        drop(state);
        if op == "resume" {
            self.resume_at(task, Ok(route))?
        } else {
            self.retry_at(task, Ok(route))?
        }
        Ok(ChooseOutcome {
            task_id: Some(task.to_owned()),
            ..Default::default()
        })
    }
}
