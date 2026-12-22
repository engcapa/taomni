//! Consent is sealed to a canonical directory, target identity and issued offer.
//! The frontend cannot authorize replacement by setting a flag on choose.
use super::*;
use std::path::Path;

pub(in crate::browser::download) fn reserved_elsewhere(
    state: &ManagerState,
    path: &Path,
    dir: &super::publish::DirIdentity,
    offer: Option<&str>,
    task: Option<&str>,
) -> bool {
    state.tasks.iter().any(|e| {
        Some(e.record.id.as_str()) != task
            && crate::browser::download::destinations::same_path(
                &e.record.target_path,
                e.record.dir_identity.as_ref(),
                path,
                dir,
            )
            && (!matches!(
                e.record.state,
                DownloadState::Completed | DownloadState::Cancelled
            ) || e.record.can_cleanup
                || e.record.publish_pending)
    }) || state.decisions.iter().any(|d| {
        (offer.is_none() || Some(d.offer_id.as_str()) != offer)
            && (task.is_none() || d.decision.task_id.as_deref() != task)
            && crate::browser::download::destinations::same_path(
                &d.target_path,
                Some(&d.dir_identity),
                path,
                dir,
            )
    })
}

impl DownloadManager {
    pub(super) fn present_decision(
        &self,
        state: &mut ManagerState,
        offer_id: &str,
        owner: &str,
        r: &ResolvedTarget,
        kind: &str,
        reason: &str,
    ) -> ChooseOutcome {
        if let Some(d) = state.decisions.iter().find(|d| {
            d.offer_id == offer_id
                && d.decision.kind == kind
                && d.decision.message_code.as_deref() == Some(reason)
                && d.target_path == r.target
                && d.dir_identity == r.dir_identity
                && d.target_identity == r.target_identity
        }) {
            return ChooseOutcome {
                decision_id: Some(d.decision.decision_id.clone()),
                ..Default::default()
            };
        }
        let old = take_decisions_for_offer(state, offer_id);
        for d in old {
            emit_removals(&self.inner, owner, None, vec![d.decision.decision_id]);
        }
        let decision = DownloadDecision {
            decision_id: uuid::Uuid::new_v4().to_string(),
            kind: kind.into(),
            offer_id: Some(offer_id.to_owned()),
            task_id: None,
            route_label: None,
            warning_code: None,
            file_name: Some(r.file_name.clone()),
            target_path: Some(r.target.to_string_lossy().into_owned()),
            message_code: Some(reason.into()),
        };
        let id = decision.decision_id.clone();
        state.decisions.push(DecisionEntry {
            route: None,
            publish: None,
            decision: decision.clone(),
            owner_window: owner.into(),
            offer_id: offer_id.into(),
            target_path: r.target.clone(),
            dir_identity: r.dir_identity.clone(),
            target_identity: r.target_identity.clone(),
        });
        self.inner.emit(
            DownloadDelta {
                decision: Some(decision),
                ..Default::default()
            },
            Some(owner),
        );
        ChooseOutcome {
            decision_id: Some(id),
            ..Default::default()
        }
    }
    pub fn answer(&self, id: &str, choice: &str) -> Result<(), BrowserError> {
        self.answer_with_outcome(id, choice).map(|_| ())
    }
    pub fn answer_with_outcome(
        &self,
        id: &str,
        choice: &str,
    ) -> Result<ChooseOutcome, BrowserError> {
        self.answer_at(id, choice, None)
    }
    pub(crate) fn answer_at(
        &self,
        id: &str,
        choice: &str,
        route: Option<Result<crate::browser::network::ResolvedEgress, BrowserError>>,
    ) -> Result<ChooseOutcome, BrowserError> {
        prune_expired(&self.inner);
        if self.inner.shutdown.load(Ordering::Acquire) {
            return Err(shutting_down());
        }
        let _gate = self
            .inner
            .budget
            .destinations
            .gate
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let ext = if matches!(
            choice.trim().to_ascii_lowercase().as_str(),
            "overwrite" | "keep-both" | "allow-once"
        ) {
            self.inner.budget.destinations.snapshot(&self.inner)?
        } else {
            Default::default()
        };
        let mut state = self.inner.lock_state();
        let d = state
            .decision(id)
            .cloned()
            .ok_or_else(|| not_found("decision-not-found"))?;
        if d.route.is_some() {
            drop(state);
            drop(_gate);
            return self.answer_route(
                id,
                choice,
                route.unwrap_or_else(|| self.inner.proxy_route()),
            );
        }
        if d.publish.is_some() {
            drop(state);
            drop(_gate);
            return self.answer_publish(id, choice);
        }
        let kind = d.decision.kind.as_str();
        let owner = d.owner_window.as_str();
        let choice = choice.trim().to_ascii_lowercase();
        if matches!(kind, "cleanup" | "restart") {
            let task = d.decision.task_id.as_deref();
            drop(state);
            drop(_gate);
            match (kind, choice.as_str(), task) {
                ("cleanup", "cleanup", Some(task)) => self.cleanup(task)?,
                ("restart", "restart", Some(task)) => {
                    self.retry_at(task, route.unwrap_or_else(|| self.inner.proxy_route()))?
                }
                (_, "cancel" | "keep", _) => {}
                _ => return Err(unsupported("invalid-choice")),
            }
            let mut state = self.inner.lock_state();
            take_decision(&mut state, id);
            emit_removals(&self.inner, owner, None, vec![id.into()]);
            return Ok(ChooseOutcome {
                cancelled: matches!(choice.as_str(), "cancel" | "keep"),
                ..Default::default()
            });
        }
        let offer = d.offer_id.as_str();
        if state.offer(offer).is_none() {
            return Err(stale("offer-expired"));
        }
        if choice == "cancel" {
            let e = take_offer(&mut state, offer).ok_or_else(|| stale("offer-expired"))?;
            let removed = take_decisions_for_offer(&mut state, offer)
                .into_iter()
                .map(|v| v.decision.decision_id)
                .collect();
            state.remember_consumed(offer);
            emit_removals(&self.inner, owner, Some(offer.into()), removed);
            drop(state);
            self.inner
                .cancel_engine(e.prepared.engine_transfer_id.as_deref());
            return Ok(ChooseOutcome {
                cancelled: true,
                ..Default::default()
            });
        }
        if choice == "keep" {
            take_decision(&mut state, id);
            if let Some(e) = state.offer_mut(offer) {
                e.risk_consent = None;
            }
            emit_removals(&self.inner, owner, None, vec![id.into()]);
            return Ok(ChooseOutcome::default());
        }
        let mut r = publish::resolve_target(
            d.target_path
                .to_str()
                .ok_or_else(|| unsupported("target-invalid"))?,
        )?;
        let same = r.dir_identity == d.dir_identity
            && r.target_identity == d.target_identity
            && r.target == d.target_path;
        let overwrite = match (kind, choice.as_str()) {
            ("risk", "allow-once") if same => {
                state
                    .offer_mut(offer)
                    .expect("offer checked under lock")
                    .risk_consent = Some((
                    r.target.clone(),
                    r.dir_identity.clone(),
                    r.target_identity.clone(),
                    d.decision.message_code.clone().unwrap_or_default(),
                ));
                false
            }
            ("risk", "allow-once") => false,
            ("overwrite", "overwrite") if !same => {
                return Ok(self.present_decision(
                    &mut state,
                    offer,
                    owner,
                    &r,
                    "overwrite",
                    "target-changed",
                ));
            }
            ("overwrite", "overwrite")
                if d.decision.message_code.as_deref() != Some("target-reserved") =>
            {
                true
            }
            ("overwrite", "keep-both") => {
                r = unused_sibling(&state, Some(offer), None, &r, &ext)?;
                false
            }
            _ => return Err(unsupported("invalid-choice")),
        };
        let outcome =
            self.finish_choice_locked(&mut state, offer, r, overwrite, Some(id.into()), &ext)?;
        drop(state);
        spawn_for_outcome(&self.inner, &outcome);
        Ok(outcome)
    }
}

pub(in crate::browser::download) fn unused_sibling(
    state: &ManagerState,
    offer: Option<&str>,
    task: Option<&str>,
    r: &ResolvedTarget,
    foreign: &crate::browser::download::destinations::View,
) -> Result<ResolvedTarget, BrowserError> {
    let (stem, ext) = r
        .file_name
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map_or((r.file_name.as_str(), String::new()), |(stem, ext)| {
            (stem, format!(".{ext}"))
        });
    for n in 2..=10_000 {
        let suffix = format!(" ({n}){ext}");
        if suffix.len() >= 255 {
            return Err(unsupported("target-name-too-long"));
        }
        let mut stem = stem.to_owned();
        while stem.len() + suffix.len() > 255 {
            stem.pop();
        }
        let candidate = r.canonical_parent.join(format!("{stem}{suffix}"));
        match std::fs::symlink_metadata(&candidate) {
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(BrowserError::storage("target-inspect")),
        }
        if foreign.conflicts(&candidate, &r.dir_identity)
            || reserved_elsewhere(state, &candidate, &r.dir_identity, offer, task)
        {
            continue;
        }
        let target = publish::resolve_target(
            candidate
                .to_str()
                .ok_or_else(|| unsupported("target-invalid"))?,
        )?;
        if !target.target_identity.existed {
            return Ok(target);
        }
    }
    Err(BrowserError::storage("target-name-exhausted"))
}
