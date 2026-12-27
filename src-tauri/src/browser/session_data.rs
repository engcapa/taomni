//! History, bookmark library, data clearing and download actions for
//! `browser_apply` (design §3.2/§7/§8.2, contract §1).

use super::download::DownloadManager;
use super::model::*;
use super::preferences::ClearOptions;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{ActionCtx, not_found, stale};
use super::store;
use rusqlite::Connection;
use std::sync::Arc;
use tauri::AppHandle;

fn require_download(
    download: Option<&Arc<DownloadManager>>,
) -> Result<&Arc<DownloadManager>, BrowserError> {
    download.ok_or_else(|| BrowserError::unavailable("downloads-unavailable"))
}

impl BrowserService {
    pub(crate) fn act_history_read(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        cursor: Option<&str>,
        limit: Option<u32>,
        query: Option<&str>,
        site: Option<&str>,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = ctx;
        let now = store::now_ms();
        let page = match inner.history.as_mut() {
            Some(history) => history.read_history(cursor, limit, query, site, now)?,
            None => return Err(BrowserError::storage("history-unavailable")),
        };
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::to_value(page).unwrap_or(serde_json::Value::Null),
        ))
    }

    pub(crate) fn act_history_remove(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let removed = match inner.history.as_mut() {
            Some(history) => history.remove_history(id)?,
            None => return Err(BrowserError::storage("history-unavailable")),
        };
        inner.session.bump();
        self.push_snapshots_for_leases(inner);
        let revision = inner.session.revision;
        let _ = ctx;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "removed": removed }),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_history_clear(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        ctx: &ActionCtx,
        clear_restore: bool,
        clear_site_data: bool,
        clear_download_records: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let options = ClearOptions {
            clear_history: true,
            clear_restore,
            clear_site_data,
            clear_download_records,
        };
        let result = self.clear_data_locked(inner, app, db, vault, options, &ctx.window);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::to_value(result).unwrap_or(serde_json::Value::Null),
        ))
    }

    pub(crate) fn act_site_data_clear(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        ctx: &ActionCtx,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let options = ClearOptions {
            clear_site_data: true,
            ..ClearOptions::default()
        };
        let result = self.clear_data_locked(inner, app, db, vault, options, &ctx.window);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::to_value(result).unwrap_or(serde_json::Value::Null),
        ))
    }

    pub(crate) fn act_library_read(
        self: &Arc<Self>,
        inner: &mut Inner,
        db: &Connection,
        _ctx: &ActionCtx,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let bookmarks = self.settings(db, store::list_bookmarks)?;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "bookmarks": bookmarks }),
        ))
    }

    pub(crate) fn act_library_apply(
        self: &Arc<Self>,
        inner: &mut Inner,
        db: &Connection,
        ctx: &ActionCtx,
        operation: &LibraryOperation,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let mutation = self.settings(db, |db| match operation {
            LibraryOperation::Add { title, url } => store::add_bookmark(db, title, url),
            LibraryOperation::Update { id, title, url } => {
                store::update_bookmark(db, id, title, url)
            }
            LibraryOperation::Remove { id } => store::remove_bookmark(db, id),
        })?;
        inner.session.bump();
        self.push_snapshots_for_leases(inner);
        let revision = inner.session.revision;
        let _ = ctx;
        Ok(BrowserApplyResult::with_result(
            revision,
            mutation.to_result(),
        ))
    }

    /// Verify an offer/decision belongs to the calling window for actions that
    /// bind a pending native prompt to its original request window.
    fn ensure_owner(owner: Option<String>, caller: &str, detail: &str) -> Result<(), BrowserError> {
        match owner {
            Some(owner) if owner == caller => Ok(()),
            _ => Err(stale(detail)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_download_choose(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        download: Option<&Arc<DownloadManager>>,
        offer_id: &str,
        path: Option<&str>,
        overwrite: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = app;
        let manager = require_download(download)?;
        let owner = manager.owner_for_offer(offer_id);
        if owner.is_none() {
            return Err(not_found("offer"));
        }
        Self::ensure_owner(owner, &ctx.window, "offer-owner")?;
        let outcome = manager.choose_with_outcome(offer_id, path, overwrite)?;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "taskId": outcome.task_id,
                "decisionId": outcome.decision_id,
                "reusedTaskId": outcome.reused_task_id,
                "cancelled": outcome.cancelled,
            }),
        ))
    }

    pub(crate) fn act_download_simple(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        download: Option<&Arc<DownloadManager>>,
        action: &str,
        task_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let manager = require_download(download)?;
        Self::ensure_owner(manager.owner_for_task(task_id), &ctx.window, "task-owner")?;
        match action {
            "pause" => manager.pause(task_id)?,
            "resume" => manager.resume_at(task_id, inner.admit_network())?,
            "cancel" => manager.cancel(task_id)?,
            "retry" => manager.retry_at(task_id, inner.admit_network())?,
            "removeRecord" => manager.remove_record(task_id)?,
            "cleanup" => manager.cleanup(task_id)?,
            _ => {
                return Err(
                    BrowserError::new(ErrorCode::Unsupported, false).detail("download-action")
                );
            }
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "taskId": task_id, "action": action }),
        ))
    }

    pub(crate) fn act_download_reveal(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        download: Option<&Arc<DownloadManager>>,
        task_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let manager = require_download(download)?;
        Self::ensure_owner(manager.owner_for_task(task_id), &ctx.window, "task-owner")?;
        let Some(app) = app else {
            return Err(BrowserError::unavailable("app-unavailable"));
        };
        manager.reveal(app, task_id)?;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "taskId": task_id, "revealed": true }),
        ))
    }

    pub(crate) fn act_download_answer(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        download: Option<&Arc<DownloadManager>>,
        decision_id: &str,
        choice: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = app;
        let manager = require_download(download)?;
        let owner = manager.owner_for_decision(decision_id);
        if owner.is_none() {
            return Err(stale("decision-owner"));
        }
        Self::ensure_owner(owner, &ctx.window, "decision-owner")?;
        let outcome = manager.answer_at(decision_id, choice, Some(inner.admit_network()))?;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "taskId": outcome.task_id,
                "decisionId": outcome.decision_id,
                "reusedTaskId": outcome.reused_task_id,
                "cancelled": outcome.cancelled,
            }),
        ))
    }
}
