//! Drive the reversible offline viewer checks alongside the transitional
//! participant. No renderer can request a final discard or approve a peer.
use crate::{
    state::AppState,
    viewer::local_html::owner::{
        Owner,
        exit::{Delivery, Round, RoundPlan},
    },
};
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, EventTarget, Manager};
use tokio::time::timeout;

const REQUEST: &str = "viewer-local-html-exit";
const ABORT: &str = "viewer-local-html-exit-abort";
const WINDOW_TIMEOUT: Duration = Duration::from_secs(5);
const REVIEW_TIMEOUT: Duration = Duration::from_secs(300);
const COMMIT_TIMEOUT: Duration = Duration::from_millis(2500);

fn stale() -> String {
    "browser-exit-stale".into()
}

fn unavailable() -> String {
    "browser-exit-window-timeout".into()
}

async fn ask(app: &AppHandle, question: Delivery, round: Round) -> Result<(), String> {
    let target = app
        .get_webview_window(&question.label)
        .ok_or_else(unavailable)?;
    // The WebView must redeem the notice through its checked local route
    // and the same native instance before it can see the round or versions.
    app.emit_to(
        EventTarget::labeled(target.label()),
        REQUEST,
        &question.notice,
    )
    .map_err(|_| unavailable())?;
    timeout(WINDOW_TIMEOUT, question.claimed)
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| stale())?;
    let limit = if round == Round::Review {
        REVIEW_TIMEOUT
    } else {
        WINDOW_TIMEOUT
    };
    if !timeout(limit, question.response)
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| stale())?
    {
        return Err(stale());
    }
    Ok(())
}

pub(crate) fn release(app: &AppHandle, owner: &Owner, operation: &str, native: bool) {
    for label in owner.release_exit(operation, native) {
        let _ = app.emit_to(EventTarget::labeled(label), ABORT, operation);
    }
}

pub(super) struct Freeze {
    app: AppHandle,
    owner: Arc<Owner>,
    operation: Option<String>,
}

impl Drop for Freeze {
    fn drop(&mut self) {
        if let Some(id) = self.operation.take() {
            release(&self.app, &self.owner, &id, true);
        }
    }
}

impl Freeze {
    async fn collect(
        app: &AppHandle,
        owner: Arc<Owner>,
        plan: RoundPlan,
        round: Round,
    ) -> Result<Self, String> {
        let guard = Self {
            app: app.clone(),
            owner,
            operation: Some(plan.operation_id.clone()),
        };
        if round == Round::Review {
            // Present at most one save decision at a time.
            for question in plan.requests {
                ask(app, question, round).await?;
            }
        } else {
            futures::future::try_join_all(
                plan.requests
                    .into_iter()
                    .map(|question| ask(app, question, round)),
            )
            .await?;
        }
        guard
            .owner
            .verify_exit(&plan.operation_id, round)
            .map_err(|_| stale())?;
        Ok(guard)
    }

    pub(super) async fn prepare(
        app: &AppHandle,
        owner: Arc<Owner>,
        approval: Option<&str>,
    ) -> Result<Self, String> {
        let plan = owner.check_exit(approval).map_err(|_| stale())?;
        Self::collect(app, owner, plan, Round::Check).await
    }

    pub(super) async fn finalize(mut self) {
        let id = self.operation.take().expect("prepared offline exit");
        let Ok(plan) = self.owner.commit_exit(&id) else {
            tracing::warn!("Offline viewer exit was invalidated during final teardown");
            return;
        };
        let replies = futures::future::join_all(
            plan.requests
                .into_iter()
                .map(|question| ask(&self.app, question, Round::Commit)),
        );
        if !timeout(COMMIT_TIMEOUT, replies)
            .await
            .is_ok_and(|results| results.iter().all(Result::is_ok))
        {
            tracing::warn!("Offline viewer final receipts incomplete after confirmed teardown");
        }
    }
}

pub(crate) async fn review(app: &AppHandle, operation: &str) -> Result<bool, String> {
    let state = app.state::<AppState>();
    if !state.core.browser.has_exit_batch(operation) {
        return Err(stale());
    }
    let owner = state.core.local_html.clone();
    // A main renderer can reload after approving a child and before it
    // releases the receipt. Only supersede an already retired application
    // operation, never a live review or a native freeze.
    if let Some(previous) = owner.current_review()
        && previous != operation
        && !state.core.browser.has_exit_batch(&previous)
    {
        release(app, &owner, &previous, false);
    }
    let plan = owner.review_exit(operation).map_err(|_| stale())?;
    if plan.requests.is_empty() {
        return Ok(false);
    }
    let return_focus = plan.requests.iter().any(|request| request.label != "main");
    let mut guard = Freeze::collect(app, owner, plan, Round::Review).await?;
    if !state.core.browser.has_exit_batch(operation) {
        return Err(stale());
    }
    // The renderer holds this receipt through its remaining confirmations.
    // Native prepare rechecks and takes over the rollback guard.
    guard.operation = None;
    Ok(return_focus)
}
