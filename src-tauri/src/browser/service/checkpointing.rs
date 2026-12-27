//! Working-checkpoint persistence and generation invalidation.

use super::*;

impl BrowserService {
    // ── Checkpoint persistence ─────────────────────────────────────────────

    /// Persist the current working checkpoint. Returns the generation outcome.
    pub(crate) fn save_working(
        &self,
        inner: &mut Inner,
        clean_exit: bool,
    ) -> Result<SaveWorkingOutcome, BrowserError> {
        if self.paths.private_browser() {
            return Ok(SaveWorkingOutcome::Saved);
        }
        let Some(history) = inner.history.as_mut() else {
            return Err(BrowserError::storage("history-unavailable"));
        };
        let generation = inner.working_generation.saturating_add(1);
        let checkpoint = inner
            .session
            .build_working_checkpoint(generation, clean_exit);
        let outcome = history.save_working(&checkpoint)?;
        match &outcome {
            SaveWorkingOutcome::Saved | SaveWorkingOutcome::Degraded { .. } => {
                inner.working_generation = generation;
            }
            SaveWorkingOutcome::PreservedNewerSchema => {}
        }
        Ok(outcome)
    }

    /// Save after a session mutation; storage failures surface as a retryable
    /// notice instead of rolling back an already-applied in-memory change.
    pub(crate) fn persist_checkpoint(&self, inner: &mut Inner, window: &str) {
        if !inner.started || inner.down {
            return;
        }
        match self.save_working(inner, false) {
            Ok(_) => {}
            Err(error) => {
                let key_problem = matches!(
                    error.detail_id.as_deref(),
                    Some("key-unavailable") | Some("key-permissions")
                );
                if key_problem && inner.key_notice_emitted {
                    return;
                }
                if key_problem {
                    inner.key_notice_emitted = true;
                }
                let detail = error
                    .detail_id
                    .clone()
                    .unwrap_or_else(|| "checkpoint-write".into());
                self.push_notice(
                    inner,
                    window,
                    None,
                    "STORAGE_FAILED",
                    Some(&detail),
                    Some("retry"),
                    None,
                );
            }
        }
    }

    /// Release the session view of the current profile generation.
    pub(crate) fn invalidate_generation(&self, new_generation: &str) {
        let local = self.local_service();
        let download = self.lock().download.clone();
        {
            let mut inner = self.lock();
            if inner.generation == new_generation {
                return;
            }
            inner.generation = new_generation.to_string();
            inner.open_requests.clear();
            inner.site_rules = Default::default();
            inner.site_requests = Default::default();
            inner.session.invalidate();
            inner.identity.clear_bindings();
            inner.session.groups.clear();
            inner.pending = None;
            inner.prompt_dismissed = false;
            inner.route = RouteState::Unresolved;
            inner.key_notice_emitted = false;
            if let Some(history) = inner.history.as_mut() {
                let _ = history.clear_pending();
                let _ = history.clear_working();
                let _ = history.set_site_clear_pending();
            }
            inner.site_clear_pending = true;
        }
        let _ = local.invalidate_all();
        if let Some(manager) = download {
            let _ = manager.on_network_changed();
        }
    }
}
