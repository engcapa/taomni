//! Cross-window transfer transactions and window lifecycle (design §4.2,
//! contract §2/§10.4).
//!
//! Order: prepare (lock selected tabs, create/locate target group + window) →
//! target mounts and measures → commit (move native views, update ownership,
//! bump revision, emit snapshots to both windows, remove source projection) or
//! rollback on failure/cancel/target-close/10 s timeout. System close of a
//! detached window merges its tabs back to the main window; app exit never
//! merges window by window.

use super::checkpoint::CheckpointGroup;
use super::model::*;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::*;
use super::session_ops::{ActionCtx, stale};
use super::session_tabs::sync_visible_tab;
use super::store::now_ms;
use std::sync::Arc;
use tauri::{AppHandle, Manager};


/// Recover a destroyed window's tabs as restore entries without replaying any
/// request: blank tabs are dropped and unsafe/POST pages become unrestorable.
pub(crate) fn restore_entries_for_tabs(
    tabs: &[TabState],
    active: Option<&str>,
) -> (Vec<RestoreEntry>, Option<String>) {
    let group = CheckpointGroup {
        id: String::new(),
        active_id: active.map(str::to_string),
        tabs: tabs.iter().filter_map(checkpoint_tab).collect(),
    };
    let entries = restore_entries_from_checkpoint(&[group]);
    let active_id = active.and_then(|id| {
        entries
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.id.clone())
    });
    (entries, active_id)
}

pub(crate) fn notice_for(reason: &str) -> NoticeDelta {
    let (code, detail, retry) = match reason {
        "transfer-timeout" => ("TIMEOUT", "transfer-timeout", true),
        "transfer-move-failed" => ("UNAVAILABLE", "transfer-failed", true),
        "transfer-target-closed" => ("CANCELLED", "transfer-target-closed", true),
        "transfer-restart-required" => ("UNSUPPORTED", "transfer-restart-required", false),
        other => ("CANCELLED", other, true),
    };
    NoticeDelta {
        tab_id: None,
        code: code.into(),
        detail_id: Some(detail.into()),
        action: retry.then(|| "retry".to_string()),
        url: None,
    }
}

pub(crate) fn transfer_ready_now(inner: &Inner, transfer: &TransferState) -> bool {
    if !transfer.target_mounted {
        return false;
    }
    // A fresh detached window mounts with no tabs yet, so its shell surface
    // reports `visible=false` for the empty target group. Commit once the
    // target window has mounted and measured a non-empty rectangle; the shell
    // re-reports visibility once the transferred active page is shown.
    inner
        .session
        .group(&transfer.target_group_id)
        .and_then(|group| group.layout.as_ref())
        .is_some_and(|layout| !layout.rect.is_empty())
}

pub(crate) fn spawn_timeout(service: &Arc<BrowserService>, transfer_id: &str) {
    if service.app_handle().is_none() {
        return;
    }
    let weak = Arc::downgrade(service);
    let id = transfer_id.to_string();
    let _ = std::thread::Builder::new()
        .name("browser-transfer-timeout".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(TRANSFER_TIMEOUT_MS + 40));
            if let Some(service) = weak.upgrade() {
                service.expire_transfers_at(now_ms());
            }
        });
}

impl BrowserService {
    pub(crate) fn act_transfer_prepare(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_ids: &[String],
        target: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        if tab_ids.is_empty() || tab_ids.len() > 64 {
            return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("transfer-tabs"));
        }
        let mut unique: Vec<String> = Vec::new();
        for id in tab_ids {
            if id.is_empty() || unique.contains(id) {
                return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("transfer-tabs"));
            }
            unique.push(id.clone());
        }
        let target_kind = match target {
            "detached" => GroupKind::Detached,
            "main" => GroupKind::Main,
            _ => return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("transfer-target")),
        };
        let source_group = inner
            .session
            .group(&ctx.group_id)
            .ok_or_else(|| stale("group"))?
            .clone();
        if target_kind == GroupKind::Main && source_group.kind == GroupKind::Main {
            return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("same-window"));
        }
        for tab_id in &unique {
            super::session_ops::locate_owned_tab(inner, &ctx.group_id, tab_id)?;
            super::session_ops::ensure_unlocked(inner, tab_id)?;
        }
        if inner
            .session
            .transfers
            .iter()
            .any(|transfer| transfer.source_window == ctx.window)
        {
            return Err(stale("transfer-busy"));
        }
        let transfer_id = new_id("xfer");
        let operation_id = transfer_id.clone();
        let (target_window, target_group_id, created_target_window, created_target_group) =
            match target_kind {
                GroupKind::Detached => {
                    let uuid = uuid::Uuid::new_v4().to_string();
                    let window_label = format!("{DETACHED_PREFIX}{uuid}");
                    if let Some(app) = app {
                        super::windowing::create_browser_window(app, &uuid)?;
                    }
                    let group_id = new_id("grp");
                    let seq = inner.session.next_seq();
                    inner.session.groups.push(GroupState {
                        id: group_id.clone(),
                        window_label: window_label.clone(),
                        kind: GroupKind::Detached,
                        active_tab_id: None,
                        tabs: Vec::new(),
                        created_seq: seq,
                        layout: None,
                    });
                    (window_label, group_id, true, true)
                }
                GroupKind::Main => {
                    let existing_main = inner.session.main_group().map(|group| group.id.clone());
                    let (group_id, created) = match existing_main {
                        Some(id) => (id, false),
                        None => {
                            let id = new_id("grp");
                            let seq = inner.session.next_seq();
                            inner.session.groups.push(GroupState {
                                id: id.clone(),
                                window_label: MAIN_WINDOW.into(),
                                kind: GroupKind::Main,
                                active_tab_id: None,
                                tabs: Vec::new(),
                                created_seq: seq,
                                layout: None,
                            });
                            (id, true)
                        }
                    };
                    (MAIN_WINDOW.to_string(), group_id, false, created)
                }
            };
        let source_active_id = source_group
            .active_tab_id
            .clone()
            .filter(|id| unique.contains(id));
        let target_mounted = inner
            .session
            .leases
            .iter()
            .any(|lease| lease.window_label == target_window && lease.group_id == target_group_id);
        inner.session.transfers.push(TransferState {
            id: transfer_id.clone(),
            operation_id: operation_id.clone(),
            source_window: ctx.window.clone(),
            source_group_id: ctx.group_id.clone(),
            target_window: target_window.clone(),
            target_group_id: target_group_id.clone(),
            target_kind,
            tab_ids: unique,
            source_active_id,
            phase: TransferPhase::Preparing,
            target_mounted,
            target_ready_signal: false,
            created_at: now_ms(),
            created_target_window,
            created_target_group,
            close_source_on_commit: false,
        });
        if target_kind == GroupKind::Main {
            self.push_open_request(
                inner,
                &target_window,
                OpenRequestEvent {
                    operation_id: transfer_id.clone(),
                    group_id: target_group_id.clone(),
                    resource: OpenResource::Home,
                    mode: "open".into(),
                },
            );
        }
        if let Some(pending) = inner.session.transfer(&transfer_id).cloned() {
            if transfer_ready_now(inner, &pending) {
                self.commit_transfer(inner, app, &transfer_id);
            }
        }
        spawn_timeout(self, &transfer_id);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "transferId": transfer_id,
                "operationId": operation_id,
                "targetWindow": target_window,
                "targetGroupId": target_group_id,
                "target": target,
            }),
        ))
    }

    pub(crate) fn act_transfer_ready(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        transfer_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let Some(transfer) = inner.session.transfer(transfer_id).cloned() else {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "committed": true, "already": true }),
            ));
        };
        if transfer.source_window != ctx.window && transfer.target_window != ctx.window {
            return Err(stale("transfer-owner"));
        }
        if let Some(entry) = inner.session.transfers.iter_mut().find(|t| t.id == transfer_id) {
            entry.target_ready_signal = true;
        }
        if let Some(current) = inner.session.transfer(transfer_id).cloned() {
            if transfer_ready_now(inner, &current) {
                self.commit_transfer(inner, app, transfer_id);
            }
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "committed": inner.session.transfer(transfer_id).is_none(),
            }),
        ))
    }

    pub(crate) fn act_transfer_abort(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        transfer_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let Some(transfer) = inner.session.transfer(transfer_id).cloned() else {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "aborted": true, "already": true }),
            ));
        };
        if transfer.source_window != ctx.window && transfer.target_window != ctx.window {
            return Err(stale("transfer-owner"));
        }
        self.rollback_transfer_locked(inner, app, transfer_id, "transfer-aborted", None);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "aborted": true }),
        ))
    }

    /// Rollback a pending transfer without holding the state lock.
    pub(crate) fn rollback_transfer(
        self: &Arc<Self>,
        transfer_id: &str,
        reason: &str,
        error: Option<BrowserError>,
    ) {
        let mut inner = self.lock();
        if inner.session.transfer(transfer_id).is_none() {
            return;
        }
        self.rollback_transfer_locked(&mut inner, None, transfer_id, reason, error);
        drop(inner);
        self.flush();
    }

    /// Expire transfer preparations older than the 10 s deadline.
    pub(crate) fn expire_transfers_at(self: &Arc<Self>, now: u64) {
        let expired: Vec<String> = {
            let inner = self.lock();
            inner
                .session
                .transfers
                .iter()
                .filter(|transfer| now.saturating_sub(transfer.created_at) >= TRANSFER_TIMEOUT_MS)
                .map(|transfer| transfer.id.clone())
                .collect()
        };
        if expired.is_empty() {
            return;
        }
        for transfer_id in expired {
            self.rollback_transfer(&transfer_id, "transfer-timeout", None);
        }
    }

    /// Called after `browser_open` or a `layout` update: commit any transfer
    /// whose target window is now mounted and measured.
    pub(crate) fn maybe_commit_for_window(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        window: &str,
    ) {
        if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
            for transfer in &inner.session.transfers {
                if transfer.target_window == window {
                    eprintln!(
                        "[browser-debug] maybe_commit window={window} xfer={} mounted={} ready={} layout={:?}",
                        transfer.id,
                        transfer.target_mounted,
                        transfer_ready_now(inner, transfer),
                        inner
                            .session
                            .group(&transfer.target_group_id)
                            .and_then(|group| group.layout.as_ref())
                            .map(|layout| (layout.visible, layout.rect.clone()))
                    );
                }
            }
        }
        let ready: Vec<String> = inner
            .session
            .transfers
            .iter()
            .filter(|transfer| transfer.target_window == window)
            .filter(|transfer| transfer_ready_now(inner, transfer))
            .map(|transfer| transfer.id.clone())
            .collect();
        for transfer_id in ready {
            self.commit_transfer(inner, app, &transfer_id);
        }
    }

    /// Commit a prepared transfer whose target window is measured and visible.
    pub(crate) fn commit_transfer(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        transfer_id: &str,
    ) {
        let Some(transfer) = inner.session.transfer(transfer_id).cloned() else {
            return;
        };
        let Some(layout) = inner
            .session
            .group(&transfer.target_group_id)
            .and_then(|group| group.layout.clone())
        else {
            return;
        };
        // Move native views. Without live move only safe replayable GET pages
        // move; anything else stays in the source window with a notice.
        let mut moved_ids: Vec<String> = Vec::new();
        let driver = inner.driver.clone();
        if let Some(driver) = driver.as_ref() {
            if driver.caps().live_move {
                match driver.move_views(
                    &transfer.tab_ids,
                    &transfer.target_window,
                    layout.rect.clone(),
                    layout.visible,
                ) {
                    Ok(()) => moved_ids = transfer.tab_ids.clone(),
                    Err(error) => {
                        self.rollback_transfer_locked(
                            inner,
                            app,
                            transfer_id,
                            "transfer-move-failed",
                            Some(error),
                        );
                        return;
                    }
                }
            } else {
                for tab_id in &transfer.tab_ids {
                    let moveable = inner.session.tab(tab_id).is_some_and(|tab| {
                        tab.kind == TabKind::Web
                            && is_get_method(tab.committed_method.as_deref())
                            && (tab.committed_url.is_some() || tab.pending_url.is_some())
                    });
                    if moveable {
                        driver.destroy_view(tab_id);
                        moved_ids.push(tab_id.clone());
                    }
                }
            }
        } else {
            moved_ids = transfer.tab_ids.clone();
        }
        if moved_ids.is_empty() {
            self.rollback_transfer_locked(
                inner,
                app,
                transfer_id,
                "transfer-restart-required",
                None,
            );
            return;
        }
        let Some(source) = inner.session.group(&transfer.source_group_id).cloned() else {
            self.rollback_transfer_locked(inner, app, transfer_id, "transfer-aborted", None);
            return;
        };
        let source_active_index = source.active_index();
        let source_active_id = source.active_tab_id.clone();
        let mut remaining: Vec<TabState> = Vec::new();
        let mut moved_tabs: Vec<TabState> = Vec::new();
        for tab in source.tabs.clone() {
            if moved_ids.contains(&tab.id) {
                moved_tabs.push(tab);
            } else {
                remaining.push(tab);
            }
        }
        // Moving a local HTML tab to another window invalidates its old
        // window-bound grant/session: the target requires a fresh grant.
        for tab in &mut moved_tabs {
            if tab.kind == TabKind::Local {
                if let Some(local) = tab.local.as_mut() {
                    if let Some(local_service) = inner.local.clone() {
                        let _ = local_service.close_tab(&tab.id, &transfer.source_window);
                    }
                    local.preview = None;
                    local.needs_open = true;
                    local.allow_network = false;
                    local.proxy_mode = None;
                    local.identity_key = None;
                    tab.phase = TabPhase::Deferred;
                    tab.error = None;
                    tab.nav_id = 0;
                }
            }
        }
        let moved_ordered: Vec<TabState> = transfer
            .tab_ids
            .iter()
            .filter_map(|id| moved_tabs.iter().find(|tab| &tab.id == id).cloned())
            .collect();
        let new_source_active = source_active_id
            .clone()
            .filter(|id| remaining.iter().any(|tab| &tab.id == id))
            .or_else(|| {
                if remaining.is_empty() {
                    None
                } else {
                    let index = source_active_index
                        .unwrap_or(0)
                        .min(remaining.len().saturating_sub(1));
                    Some(remaining[index].id.clone())
                }
            });
        let target_active = transfer
            .source_active_id
            .clone()
            .filter(|id| moved_ordered.iter().any(|tab| &tab.id == id))
            .or_else(|| moved_ordered.last().map(|tab| tab.id.clone()));
        {
            if let Some(group) = inner.session.group_mut(&transfer.source_group_id) {
                group.tabs = remaining;
                group.active_tab_id = new_source_active.clone();
            }
            if let Some(active) = new_source_active.as_ref() {
                inner
                    .session
                    .touch_active(&transfer.source_group_id, Some(active.clone()));
            }
            if let Some(group) = inner.session.group_mut(&transfer.target_group_id) {
                group.tabs.extend(moved_ordered);
                if target_active.is_some() {
                    group.active_tab_id = target_active.clone();
                } else if group.active_tab_id.is_none() {
                    group.active_tab_id = group.tabs.last().map(|tab| tab.id.clone());
                }
            }
            if let Some(active) = target_active.as_ref() {
                inner
                    .session
                    .touch_active(&transfer.target_group_id, Some(active.clone()));
            }
            inner.session.transfers.retain(|t| t.id != transfer.id);
        }
        inner.session.bump();
        let target_window = transfer.target_window.clone();
        let source_window = transfer.source_window.clone();
        sync_visible_tab(
            inner,
            &target_window,
            &transfer.target_group_id,
            target_active.as_deref(),
        );
        self.push_snapshot(inner, &target_window);
        let source_empty_detached = inner.session.group(&transfer.source_group_id).is_some_and(
            |group| group.kind == GroupKind::Detached && group.tabs.is_empty(),
        );
        if source_empty_detached {
            if let Some(local) = inner.local.clone() {
                let _ = local.close_window(&source_window);
            }
            inner.session.remove_group(&transfer.source_group_id);
            inner.closing_windows.insert(source_window.clone());
            inner.outbox.push(EmitJob::CloseWindow {
                window: source_window.clone(),
            });
            if let Some(download) = inner.download.clone() {
                let _ = download.transfer_owner(&source_window, &target_window);
            }
        } else if inner.session.group(&transfer.source_group_id).is_some() {
            sync_visible_tab(
                inner,
                &source_window,
                &transfer.source_group_id,
                new_source_active.as_deref(),
            );
            self.push_snapshot(inner, &source_window);
        }
        self.persist_checkpoint(inner, &target_window);
        let _ = app;
    }

    /// Rollback implementation shared by abort/timeout/target-close/move error.
    pub(crate) fn rollback_transfer_locked(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        transfer_id: &str,
        reason: &str,
        error: Option<BrowserError>,
    ) {
        let Some(position) = inner
            .session
            .transfers
            .iter()
            .position(|transfer| transfer.id == transfer_id)
        else {
            return;
        };
        if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
            eprintln!("[browser-debug] rollback xfer={transfer_id} reason={reason}");
        }
        let transfer = inner.session.transfers.remove(position);
        if transfer.created_target_window {
            inner.session.remove_group(&transfer.target_group_id);
            inner
                .session
                .leases
                .retain(|lease| lease.window_label != transfer.target_window);
            inner.closing_windows.insert(transfer.target_window.clone());
            inner.outbox.push(EmitJob::CloseWindow {
                window: transfer.target_window.clone(),
            });
        } else if transfer.target_kind == GroupKind::Main && transfer.created_target_group {
            let has_lease = inner
                .session
                .leases
                .iter()
                .any(|lease| lease.window_label == MAIN_WINDOW);
            if has_lease {
                self.push_snapshot(inner, MAIN_WINDOW);
            } else {
                inner.session.remove_group(&transfer.target_group_id);
            }
        }
        if reason != "transfer-source-closed"
            && inner.session.group(&transfer.source_group_id).is_some()
        {
            let window = transfer.source_window.clone();
            let mut notice = notice_for(reason);
            if let Some(error) = error {
                notice.code = match error.code {
                    ErrorCode::Timeout => "TIMEOUT".into(),
                    ErrorCode::Cancelled => "CANCELLED".into(),
                    ErrorCode::ProxyFailed => "PROXY_FAILED".into(),
                    _ => "UNAVAILABLE".into(),
                };
                notice.detail_id = error.detail_id;
                notice.action = Some("retry".into());
            }
            self.push_notice_delta(inner, &window, notice);
            self.push_snapshot(inner, &window);
        }
        let _ = app;
    }
}
