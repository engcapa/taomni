//! Core-owned approval for ordinary shutdown, updater and MFA restart.
//! Each owner authenticates its document roster before the irreversible step.
pub(crate) mod offline;
use crate::{
    state::AppState,
    viewer::local_html::owner::{Owner, exit::Round},
};
use std::future::Future;
use tauri::{AppHandle, Emitter, EventTarget, Manager};

fn check_approval(owner: &Owner, approval: Option<&str>) -> Result<(), String> {
    if let Some(operation) = approval {
        owner
            .verify_exit(operation, Round::Review)
            .map_err(|_| "browser-exit-stale".to_owned())
    } else {
        owner.ensure_unguarded_safe()
    }
}

/// Reject a stale receipt before privileged preparation. The worker rechecks
/// and freezes the exact same roster after all other reversible preparation.
pub(crate) fn require_approval(app: &AppHandle, approval: Option<&str>) -> Result<(), String> {
    check_approval(&app.state::<AppState>().core.local_html, approval)
}

/// Waiting for an in-flight capture operation can outlive an accepted review.
/// Return the operation guard only if that exact review is still valid.
pub(crate) async fn reviewed_relaunch_lock<'a>(
    operation: &'a tokio::sync::Mutex<()>,
    owner: &Owner,
    approval: Option<&str>,
) -> Result<tokio::sync::MutexGuard<'a, ()>, String> {
    let guard = operation.lock().await;
    check_approval(owner, approval)?;
    Ok(guard)
}

pub(crate) struct PreparedDocumentExit {
    app: AppHandle,
    offline: offline::Freeze,
}

pub(crate) async fn prepare(
    app: &AppHandle,
    approval: Option<&str>,
) -> Result<PreparedDocumentExit, String> {
    let owner = app.state::<AppState>().core.local_html.clone();
    Ok(PreparedDocumentExit {
        app: app.clone(),
        offline: offline::Freeze::prepare(app, owner, approval).await?,
    })
}

impl PreparedDocumentExit {
    /// The offline freeze rolls back on drop, including cancellation while
    /// another owner is still stopping. Only explicit finalization consumes it.
    pub(crate) async fn finish(
        self,
        stop_other_owners: impl Future<Output = Result<(), String>>,
    ) -> Result<(), String> {
        stop_other_owners.await?;
        self.offline.finalize().await;
        shutdown(&self.app.state::<AppState>());
        Ok(())
    }
}

pub(crate) fn shutdown(state: &AppState) {
    state.core.local_html.set_locked(true);
    state.core.proxy_editor.retire_application();
}

/// Keep credential-dependent operations covered and cancelled on the actual
/// Vault lock boundary. Unlock only clears the lock veto; it does not reload.
pub(crate) fn vault_locked(state: &AppState, app: &AppHandle) {
    state.core.proxy_editor.lock_application();
    let labels = state.core.local_html.suspend_for_vault();
    // Remove in-memory views in all owners, including inactive panels.
    // Only confirmed host shutdown establishes the native lock boundary.
    if app.emit("browser-owner-revoked", ()).is_err() {
        tracing::warn!("Unable to notify browser windows of Vault lock");
    }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_checks_an_actual_review_even_when_the_roster_was_empty() {
        let owner = Owner::for_profile("empty-restart");
        check_approval(&owner, None).unwrap();
        assert_eq!(
            check_approval(&owner, Some("unissued")).unwrap_err(),
            "browser-exit-stale",
        );
        let first = owner.begin_exit().unwrap().operation_id;
        assert!(check_approval(&owner, Some(&first)).is_err());
        assert!(owner.check_exit(Some(&first)).is_err());
        let review = owner.review_exit(&first).unwrap();
        assert!(review.requests.is_empty());
        check_approval(&owner, Some(&first)).unwrap();
        assert!(check_approval(&owner, Some("another")).is_err());
        assert!(check_approval(&owner, None).is_err());
        owner.release_exit(&first, false);
        assert!(check_approval(&owner, Some(&first)).is_err());
        check_approval(&owner, None).unwrap();
    }

    #[tokio::test]
    async fn queued_relaunch_cannot_use_a_replaced_review_or_keep_the_lock() {
        let owner = Owner::for_profile("queued-relaunch");
        let first = owner.begin_exit().unwrap().operation_id;
        owner.review_exit(&first).unwrap();
        check_approval(&owner, Some(&first)).unwrap();

        let operation = tokio::sync::Mutex::new(());
        let busy = operation.lock().await;
        let queued = reviewed_relaunch_lock(&operation, &owner, Some(&first));
        tokio::pin!(queued);
        assert!(futures::poll!(&mut queued).is_pending());
        owner.release_exit(&first, false);
        let next = owner.begin_exit().unwrap().operation_id;
        owner.review_exit(&next).unwrap();
        drop(busy);

        assert_eq!(queued.await.unwrap_err(), "browser-exit-stale");
        let guard = reviewed_relaunch_lock(&operation, &owner, Some(&next))
            .await
            .unwrap();
        assert!(operation.try_lock().is_err());
        drop(guard);
        assert!(operation.try_lock().is_ok());
        owner.verify_exit(&next, Round::Review).unwrap();
    }

    #[test]
    fn only_a_native_rollback_can_release_the_checked_empty_roster() {
        let owner = Owner::for_profile("empty-rollback");
        let held = owner.begin_exit().unwrap().operation_id;
        owner.review_exit(&held).unwrap();
        let checked = owner.check_exit(Some(&held)).unwrap();
        assert!(checked.requests.is_empty());
        assert!(check_approval(&owner, Some(&held)).is_err());
        owner.release_exit(&held, false);
        owner.verify_exit(&held, Round::Check).unwrap();
        owner.release_exit(&held, true);
        assert!(owner.check_exit(Some(&held)).is_err());
        owner.ensure_unguarded_safe().unwrap();
        let last = owner.begin_exit().unwrap().operation_id;
        owner.review_exit(&last).unwrap();
        owner.check_exit(Some(&last)).unwrap();
        owner.commit_exit(&last).unwrap();
        owner.release_exit(&last, true);
        owner.verify_exit(&last, Round::Commit).unwrap();
        assert!(owner.ensure_unguarded_safe().is_err());
    }
}
