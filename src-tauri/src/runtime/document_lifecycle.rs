//! Core-owned document lifecycle boundary.
//!
//! Application shutdown and privileged restart share a reversible freeze for
//! the offline viewer and the surviving legacy Browser actors.
pub(crate) mod offline;
use crate::state::AppState;
use std::{future::Future, time::Duration};
use tauri::{AppHandle, Emitter, EventTarget, Manager};

/// Reject unapproved risk before the caller starts a privileged restart or
/// irreversible migration. A supplied receipt is revalidated during prepare.
pub(crate) fn require_approval(app: &AppHandle, approval: Option<&str>) -> Result<(), String> {
    if approval.is_none() {
        let state = app.state::<AppState>();
        state.core.local_html.ensure_unguarded_safe()?;
        state.core.browser.ensure_unguarded_safe()?;
    }
    Ok(())
}

/// An owned reversible freeze: the application exit gate prepares this once.
/// Dropping an uncommitted participant resumes the original document owners.
/// Only the committed worker can apply final decisions.
pub(crate) struct PreparedDocumentExit {
    app: AppHandle,
    offline: offline::Freeze,
    rollback: ResumeOnDrop<Box<dyn FnOnce() + Send>>,
}

/// A reversible preparation owns exactly one resume action until the
/// irreversible commit point. Unlike a detached cleanup task, cancellation
/// of this guard cannot silently leave the original owner frozen.
struct ResumeOnDrop<F: FnOnce()> {
    resume: Option<F>,
}

impl<F: FnOnce()> ResumeOnDrop<F> {
    fn new(resume: F) -> Self {
        Self {
            resume: Some(resume),
        }
    }

    fn commit(&mut self) {
        drop(self.resume.take());
    }
}

impl<F: FnOnce()> Drop for ResumeOnDrop<F> {
    fn drop(&mut self) {
        if let Some(resume) = self.resume.take() {
            resume();
        }
    }
}

pub(crate) async fn prepare(
    app: &AppHandle,
    approval: Option<&str>,
) -> Result<PreparedDocumentExit, String> {
    let state = app.state::<AppState>();
    if let Some(operation) = approval {
        state.core.browser.recheck_exit(operation).await?;
    }
    let offline = offline::Freeze::prepare(app, state.core.local_html.clone(), approval).await?;
    state.core.browser.prepare_for_exit(app, approval)?;
    let owner = app.clone();
    let resume: Box<dyn FnOnce() + Send> = Box::new(move || {
        if let Some(state) = owner.try_state::<AppState>() {
            state.core.browser.resume_after_refused_exit();
        }
    });
    Ok(PreparedDocumentExit {
        app: app.clone(),
        offline,
        rollback: ResumeOnDrop::new(resume),
    })
}

impl PreparedDocumentExit {
    /// Capture the original native views before the remaining fallible owner
    /// teardown. A refusal drops the freeze without applying deferred discards.
    /// After all fallible cleanup succeeds, finalization is irreversible.
    pub(crate) async fn finish(
        mut self,
        stop_other_owners: impl Future<Output = Result<(), String>>,
    ) -> Result<(), String> {
        let state = self.app.state::<AppState>();
        let sites = state.core.browser.observe_regular_user_exit(&self.app);
        stop_other_owners.await?;
        self.rollback.commit();

        let finalized = state.core.browser.finalize_actors();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(2500);
        self.offline.finalize().await;
        while finalized
            .iter()
            .any(|(service, id)| service.exit_finalize_pending(id))
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        for (service, id) in finalized {
            let pending = service.exit_finalize_pending_windows(&id);
            if !pending.is_empty() {
                tracing::warn!(
                    pending_windows = pending.len(),
                    "Browser final receipts timed out after confirmed teardown"
                );
            }
        }
        state.core.local_html.set_locked(true);
        state.core.proxy_editor.retire_application();
        state.core.browser.shutdown(&self.app);
        sites.finish(&self.app).await;
        Ok(())
    }
}

/// Best-effort fallback for a platform exit without the normal worker.
pub(crate) fn shutdown(app: &AppHandle, state: &AppState) {
    state.core.local_html.set_locked(true);
    state.core.proxy_editor.retire_application();
    state.core.browser.shutdown(app);
}

/// Keep credential-dependent operations covered and cancelled on the actual
/// Vault lock boundary. Unlock only clears the lock veto; it does not reload.
pub(crate) fn vault_locked(state: &AppState, app: &AppHandle) {
    state.core.proxy_editor.lock_application();
    let labels = state.core.local_html.suspend_for_vault();
    // No document locks are held across window operations. The renderer
    // confirms its redacted tree before it can be shown again.
    for label in &labels {
        if label.starts_with("html-preview-")
            && let Some(window) = app.get_webview_window(label)
            && window.hide().is_err()
        {
            tracing::warn!("Unable to hide the offline preview during lock");
        }
    }
    notify_viewers(app, labels);
    state.core.browser.on_vault_locked();
}

fn notify_viewers(app: &AppHandle, labels: Vec<String>) {
    for label in labels {
        if app
            .emit_to(EventTarget::labeled(label), "viewer-local-html-vault", ())
            .is_err()
        {
            tracing::warn!("Unable to notify the offline preview of the Vault transition");
        }
    }
}

pub(crate) fn vault_unlocked(state: &AppState, app: &AppHandle) {
    state.core.proxy_editor.unlock_application();
    notify_viewers(app, state.core.local_html.resume_after_unlock());
    if let Ok(db) = state.core.db.lock() {
        state
            .core
            .browser
            .on_vault_unlocked(&db, &state.core.vault, app);
    }
}

#[cfg(test)]
mod tests {
    use super::ResumeOnDrop;
    use std::cell::Cell;

    #[test]
    fn abandoned_document_freeze_resumes_exactly_once() {
        let resumed = Cell::new(0);
        {
            let _held = ResumeOnDrop::new(|| resumed.set(resumed.get() + 1));
            assert_eq!(resumed.get(), 0);
        }
        assert_eq!(resumed.get(), 1);
    }

    #[test]
    fn irreversible_commit_does_not_resume_document_owners() {
        let resumed = Cell::new(0);
        {
            let mut held = ResumeOnDrop::new(|| resumed.set(resumed.get() + 1));
            held.commit();
            held.commit();
        }
        assert_eq!(resumed.get(), 0);
    }
}
