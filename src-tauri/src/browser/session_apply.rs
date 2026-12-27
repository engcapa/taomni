//! `browser_apply` dispatcher (contract §1).
//!
//! Layout, focus, find and download actions ignore `baseRevision`; every other
//! action requires an exact match against the session revision in the same
//! critical section as its mutation. Repeated request IDs return the original
//! result. Handlers run under the state lock and queue directed events; the
//! outbox is flushed after the lock is released.

use super::model::*;
use super::preferences;
use super::service::{BrowserService, Inner};
use super::service_prefs::PreferencesConfirmation;
use super::session::*;
use super::session_ops::{Entered, enter_action, policy};
use rusqlite::Connection;
use std::sync::Arc;
use tauri::AppHandle;

impl BrowserService {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_action(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        caller: &str,
        lease_id: &str,
        epoch: u64,
        request_id: &str,
        base_revision: u64,
        action: BrowserAction,
    ) -> Result<BrowserApplyResult, BrowserError> {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let request_id = request_id.trim();
        if request_id.len() > 128 || request_id.chars().any(char::is_control) {
            return Err(policy("request-id"));
        }
        let needs_download = matches!(
            action,
            BrowserAction::DownloadChoose { .. }
                | BrowserAction::DownloadPause { .. }
                | BrowserAction::DownloadResume { .. }
                | BrowserAction::DownloadCancel { .. }
                | BrowserAction::DownloadRetry { .. }
                | BrowserAction::DownloadRemoveRecord { .. }
                | BrowserAction::DownloadCleanup { .. }
                | BrowserAction::DownloadReveal { .. }
                | BrowserAction::DownloadAnswer { .. }
                | BrowserAction::HistoryClear { .. }
                | BrowserAction::SiteDataClear
        );
        let needs_local = matches!(
            action,
            BrowserAction::LocalOpen(_)
                | BrowserAction::LocalReload { .. }
                | BrowserAction::LocalNetwork { .. }
        );
        let needs_route = matches!(
            action,
            BrowserAction::Create { .. }
                | BrowserAction::Navigate { .. }
                | BrowserAction::Back { .. }
                | BrowserAction::Forward { .. }
                | BrowserAction::Reload { .. }
                | BrowserAction::Reopen
                | BrowserAction::LocalOpen(_)
                | BrowserAction::LocalReload { .. }
                | BrowserAction::LocalNetwork { .. }
                | BrowserAction::SessionRestore { .. }
                | BrowserAction::TransferReady { .. }
                | BrowserAction::TransferPrepare { .. }
                | BrowserAction::TransferConfirm { .. }
                | BrowserAction::CloseCommit { .. }
                | BrowserAction::NetworkRead
                | BrowserAction::NetworkWrite { .. }
        );
        let needs_prefs = needs_local
            || matches!(
                action,
                BrowserAction::PreferencesWrite { .. } | BrowserAction::NetworkWrite { .. }
            );
        // Lazy subsystem setup happens before taking the state lock.
        self.ensure_started()?;
        let download = if needs_download {
            self.ensure_download().ok()
        } else {
            None
        };
        let local = if needs_local {
            Some(self.local_service())
        } else {
            None
        };
        let prefs = if needs_prefs {
            self.settings(db, preferences::read_preferences).ok()
        } else {
            None
        };
        if needs_route {
            let _ = self.prepare_route(db, vault);
        }
        let exact = !matches!(
            action,
            BrowserAction::Layout(_)
                | BrowserAction::Focus { .. }
                | BrowserAction::Find { .. }
                | BrowserAction::DownloadChoose { .. }
                | BrowserAction::DownloadPause { .. }
                | BrowserAction::DownloadResume { .. }
                | BrowserAction::DownloadCancel { .. }
                | BrowserAction::DownloadRetry { .. }
                | BrowserAction::DownloadRemoveRecord { .. }
                | BrowserAction::DownloadCleanup { .. }
                | BrowserAction::DownloadReveal { .. }
                | BrowserAction::DownloadAnswer { .. }
                | BrowserAction::CloseCommit { .. }
                | BrowserAction::CloseCancel { .. }
                | BrowserAction::TransferConfirm { .. }
        );
        let outcome = {
            let mut inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.exiting {
                return Err(BrowserError::unavailable("exiting"));
            }
            let ctx = match enter_action(
                &mut inner,
                caller,
                lease_id,
                epoch,
                request_id,
                base_revision,
                exact,
            )? {
                Entered::Done(result) => return Ok(result),
                Entered::Proceed(ctx) => ctx,
            };
            let result = match action {
                BrowserAction::PermissionAnswer {
                    tab_id,
                    request,
                    choice,
                } => self.answer_site(&mut inner, &ctx, &tab_id, &request, choice),
                BrowserAction::ProtocolDetails {
                    tab_id,
                    request,
                    reveal,
                } => {
                    #[cfg(windows)]
                    {
                        self.protocol_details(&inner, &ctx, &tab_id, &request, reveal)
                    }
                    #[cfg(not(windows))]
                    {
                        let _ = (tab_id, request, reveal);
                        Err(BrowserError::unavailable("original-protocol-request"))
                    }
                }
                BrowserAction::PopupAnswer {
                    tab_id,
                    request,
                    decision,
                } => {
                    #[cfg(windows)]
                    {
                        self.answer_popup(&mut inner, &ctx, &tab_id, request, &decision)
                    }
                    #[cfg(not(windows))]
                    {
                        let _ = (tab_id, request, decision);
                        Err(policy("popup"))
                    }
                }
                BrowserAction::Layout(action) => self.act_layout(&mut inner, app, &ctx, &action),
                BrowserAction::Focus { target, tab_id } => {
                    self.act_focus(&mut inner, &ctx, &target, tab_id.as_deref())
                }
                BrowserAction::Find {
                    tab_id,
                    text,
                    direction,
                    clear,
                } => self.act_find(
                    &mut inner,
                    &ctx,
                    &tab_id,
                    &text,
                    direction.as_deref(),
                    clear.unwrap_or(false),
                ),
                BrowserAction::Create {
                    url,
                    active,
                    pinned,
                    background,
                } => self.act_create(
                    &mut inner,
                    app,
                    &ctx,
                    url.as_deref(),
                    active,
                    pinned.unwrap_or(false),
                    background.unwrap_or(false),
                ),
                BrowserAction::Select { tab_id } => self.act_select(&mut inner, app, &ctx, &tab_id),
                BrowserAction::Move { tab_id, to_index } => {
                    self.act_move(&mut inner, &ctx, &tab_id, to_index)
                }
                BrowserAction::Pin { tab_id, pinned } => {
                    self.act_pin(&mut inner, &ctx, &tab_id, pinned)
                }
                BrowserAction::TabClaim { tab_id } => self.act_claim_tab(&mut inner, &ctx, &tab_id),
                BrowserAction::Navigate { tab_id, url } => {
                    self.act_navigate(&mut inner, app, &ctx, &tab_id, &url)
                }
                BrowserAction::Back { tab_id } => {
                    self.act_history_move(&mut inner, &ctx, &tab_id, true)
                }
                BrowserAction::Forward { tab_id } => {
                    self.act_history_move(&mut inner, &ctx, &tab_id, false)
                }
                BrowserAction::Reload { tab_id } => self.act_reload(&mut inner, app, &ctx, &tab_id),
                BrowserAction::Stop { tab_id } => self.act_stop(&mut inner, &ctx, &tab_id),
                BrowserAction::Zoom {
                    tab_id,
                    delta,
                    reset,
                } => self.act_zoom(&mut inner, &ctx, &tab_id, delta, reset.unwrap_or(false)),
                BrowserAction::Close { tab_id } => self.act_close(&mut inner, app, &ctx, &tab_id),
                BrowserAction::CloseOthers { tab_id } => {
                    self.act_close_others(&mut inner, app, &ctx, &tab_id)
                }
                BrowserAction::CloseRight { tab_id } => {
                    self.act_close_right(&mut inner, app, &ctx, &tab_id)
                }
                BrowserAction::CloseAll => self.act_close_all(&mut inner, app, &ctx),
                BrowserAction::ClosePrepare { kind, tab_id, docs } => {
                    self.act_close_prepare(&mut inner, app, &ctx, &kind, tab_id.as_deref(), &docs)
                }
                BrowserAction::CloseCommit {
                    operation_id,
                    decisions,
                    confirmed_leave,
                } => self.act_close_commit(
                    &mut inner,
                    app,
                    &ctx,
                    &operation_id,
                    &decisions,
                    &confirmed_leave,
                ),
                BrowserAction::CloseCancel { operation_id } => {
                    self.act_close_cancel(&mut inner, &ctx, &operation_id)
                }
                BrowserAction::Reopen => self.act_reopen(&mut inner, app, &ctx),
                BrowserAction::LocalOpen(action) => self.act_local_open(
                    &mut inner,
                    app,
                    db,
                    &ctx,
                    local.as_ref(),
                    prefs.as_ref(),
                    &action,
                ),
                BrowserAction::LocalReload { tab_id } => self.act_local_reload(
                    &mut inner,
                    app,
                    db,
                    vault,
                    &ctx,
                    local.as_ref(),
                    prefs.as_ref(),
                    &tab_id,
                ),
                BrowserAction::LocalNetwork { tab_id, allow } => self.act_local_network(
                    &mut inner,
                    app,
                    db,
                    vault,
                    &ctx,
                    local.as_ref(),
                    prefs.as_ref(),
                    &tab_id,
                    allow,
                ),
                BrowserAction::SessionRestore { generation } => {
                    self.act_session_restore(&mut inner, app, &ctx, generation)
                }
                BrowserAction::SessionDefer => self.act_session_defer(&mut inner, &ctx),
                BrowserAction::SessionDiscard => self.act_session_discard(&mut inner, &ctx),
                BrowserAction::HistoryRead {
                    cursor,
                    limit,
                    query,
                    site,
                } => self.act_history_read(
                    &mut inner,
                    &ctx,
                    cursor.as_deref(),
                    limit,
                    query.as_deref(),
                    site.as_deref(),
                ),
                BrowserAction::HistoryRemove { id } => {
                    self.act_history_remove(&mut inner, &ctx, &id)
                }
                BrowserAction::HistoryClear {
                    clear_restore,
                    clear_site_data,
                    clear_download_records,
                } => self.act_history_clear(
                    &mut inner,
                    app,
                    db,
                    vault,
                    &ctx,
                    clear_restore.unwrap_or(false),
                    clear_site_data.unwrap_or(false),
                    clear_download_records.unwrap_or(false),
                ),
                BrowserAction::LibraryRead => self.act_library_read(&mut inner, db, &ctx),
                BrowserAction::LibraryApply { operation } => {
                    self.act_library_apply(&mut inner, db, &ctx, &operation)
                }
                BrowserAction::SiteDataClear => {
                    self.act_site_data_clear(&mut inner, app, db, vault, &ctx)
                }
                BrowserAction::PreferencesRead => {
                    let prefs = self.settings(db, preferences::read_preferences)?;
                    Ok(BrowserApplyResult::with_result(
                        inner.session.revision,
                        serde_json::json!({ "preferences": crate::proxy::editor::runtime::readonly_prefs(&prefs) }),
                    ))
                }
                BrowserAction::PreferencesWrite {
                    expected_revision,
                    preferences,
                    confirmed_leave,
                    leave_token,
                } => {
                    let confirmation = PreferencesConfirmation {
                        confirmed_leave,
                        leave_token,
                    };
                    let result = Self::write_preferences_locked(
                        self,
                        &mut inner,
                        app,
                        db,
                        vault,
                        expected_revision,
                        &preferences,
                        &confirmation,
                    )?;
                    if result.accepted {
                        Ok(BrowserApplyResult::with_result(
                            inner.session.revision,
                            serde_json::json!({ "preferences": result.preferences.as_ref().map(crate::proxy::editor::runtime::readonly_prefs) }),
                        ))
                    } else if let Some(leave_required) = result.leave_required {
                        Ok(BrowserApplyResult {
                            accepted: false,
                            revision: inner.session.revision,
                            operation_id: None,
                            result: Some(serde_json::json!({
                                "preferences": result.preferences.as_ref().map(crate::proxy::editor::runtime::readonly_prefs),
                                "leaveRequired": leave_required,
                            })),
                        })
                    } else {
                        let mut conflict = BrowserApplyResult::conflict(inner.session.revision);
                        conflict.result = Some(serde_json::json!({
                            "preferences": result.preferences.as_ref().map(crate::proxy::editor::runtime::readonly_prefs),
                        }));
                        Ok(conflict)
                    }
                }
                BrowserAction::NetworkRead => {
                    let value = self.network_read_locked(&inner, db)?;
                    Ok(BrowserApplyResult::with_result(
                        inner.session.revision,
                        value,
                    ))
                }
                BrowserAction::NetworkWrite {
                    network,
                    confirmed_leave,
                    leave_token,
                } => {
                    let confirmation = PreferencesConfirmation {
                        confirmed_leave,
                        leave_token,
                    };
                    let value = Self::network_write_locked(
                        self,
                        &mut inner,
                        app,
                        db,
                        vault,
                        network,
                        &confirmation,
                    )?;
                    let revision = inner.session.revision;
                    Ok(BrowserApplyResult::with_result(revision, value))
                }
                BrowserAction::TransferPrepare {
                    tab_ids,
                    target,
                    docs,
                } => self.act_transfer_prepare(&mut inner, app, &ctx, &tab_ids, &target, &docs),
                BrowserAction::TransferReady { transfer_id } => {
                    self.act_transfer_ready(&mut inner, app, &ctx, &transfer_id)
                }
                BrowserAction::TransferAbort { transfer_id } => {
                    self.act_transfer_abort(&mut inner, app, &ctx, &transfer_id)
                }
                BrowserAction::TransferConfirm {
                    transfer_id,
                    confirmed_leave,
                } => {
                    self.act_transfer_confirm(&mut inner, app, &ctx, &transfer_id, &confirmed_leave)
                }
                BrowserAction::DownloadChoose {
                    offer_id,
                    path,
                    overwrite,
                } => self.act_download_choose(
                    &mut inner,
                    app,
                    &ctx,
                    download.as_ref(),
                    &offer_id,
                    path.as_deref(),
                    overwrite.unwrap_or(false),
                ),
                BrowserAction::DownloadPause { task_id } => {
                    self.act_download_simple(&mut inner, &ctx, download.as_ref(), "pause", &task_id)
                }
                BrowserAction::DownloadResume { task_id } => self.act_download_simple(
                    &mut inner,
                    &ctx,
                    download.as_ref(),
                    "resume",
                    &task_id,
                ),
                BrowserAction::DownloadCancel { task_id } => self.act_download_simple(
                    &mut inner,
                    &ctx,
                    download.as_ref(),
                    "cancel",
                    &task_id,
                ),
                BrowserAction::DownloadRetry { task_id } => {
                    self.act_download_simple(&mut inner, &ctx, download.as_ref(), "retry", &task_id)
                }
                BrowserAction::DownloadRemoveRecord { task_id } => self.act_download_simple(
                    &mut inner,
                    &ctx,
                    download.as_ref(),
                    "removeRecord",
                    &task_id,
                ),
                BrowserAction::DownloadCleanup { task_id } => self.act_download_simple(
                    &mut inner,
                    &ctx,
                    download.as_ref(),
                    "cleanup",
                    &task_id,
                ),
                BrowserAction::DownloadReveal { task_id } => {
                    self.act_download_reveal(&mut inner, app, &ctx, download.as_ref(), &task_id)
                }
                BrowserAction::DownloadAnswer {
                    decision_id,
                    choice,
                } => self.act_download_answer(
                    &mut inner,
                    app,
                    &ctx,
                    download.as_ref(),
                    &decision_id,
                    &choice,
                ),
            };
            if let Ok(result) = &result {
                if !request_id.is_empty()
                    && !inner
                        .applied_requests
                        .iter()
                        .any(|(window, id, _)| window == caller && id == request_id)
                {
                    inner.applied_requests.push((
                        caller.to_string(),
                        request_id.to_string(),
                        result.clone(),
                    ));
                    if inner.applied_requests.len() > 256 {
                        inner.applied_requests.remove(0);
                    }
                }
            }
            result
        };
        self.flush();
        outcome
    }
}

/// Helper for tests: snapshot revision via the service lock.
#[cfg(test)]
pub(crate) fn current_revision(inner: &Inner) -> u64 {
    inner.session.revision
}
