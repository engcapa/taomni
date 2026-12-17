//! Cross-window transfer transactions and window lifecycle (design §4.2,
//! contract §2/§10.4; review R05).
//!
//! Order: prepare (validate + freeze selected tabs/docs, create/locate target
//! group + window) → target mounts and measures → commit (see
//! `transfer_ops.rs`: native-view subset move, logical ownership handoff,
//! local-grant handoff, snapshot/focus updates) or rollback on
//! failure/cancel/target-close/10 s timeout. System close of a detached window
//! merges its tabs back to the main window; app exit never merges window by
//! window.

use super::checkpoint::CheckpointGroup;
use super::close_guard::{
    TransferGuard, close_busy, dirty_json, freeze_tabs, item_json, leave_json, probe_leave_for,
    validate_transfer_docs, with_guards,
};
use super::model::*;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{ActionCtx, ensure_unlocked, locate_owned_tab, stale};
use super::store::now_ms;
use super::transfer_ops::{current_plan, validate_transfer_frozen};
use super::view_transport::{LeaveProbe, LeaveProbeState, inner_transport};
use std::sync::Arc;
use tauri::AppHandle;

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
        "transfer-missing-view" => ("UNAVAILABLE", "transfer-missing-view", true),
        "transfer-stale" => ("CANCELLED", "transfer-stale", true),
        "transfer-leave-changed" => ("CANCELLED", "transfer-leave-changed", true),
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
    let _ = transfer_id;
    let weak = Arc::downgrade(service);
    let _ = std::thread::Builder::new()
        .name("browser-transfer-timeout".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(TRANSFER_TIMEOUT_MS + 40));
            if let Some(service) = weak.upgrade() {
                service.expire_transfers_at(now_ms());
            }
        });
}

fn terminal_response(terminal: &super::close_guard::TransferTerminal, already: bool) -> serde_json::Value {
    let committed = terminal.status == "committed";
    serde_json::json!({
        "transferId": terminal.transfer_id,
        "status": terminal.status,
        "sourceWindow": terminal.source_window,
        "sourceGroupId": terminal.source_group_id,
        "sourceLeaseId": terminal.source_lease_id,
        "sourceEpoch": terminal.source_epoch,
        "movedTabIds": terminal.moved_tab_ids,
        "stayTabIds": terminal.stay_tab_ids,
        "committed": committed,
        "already": already,
    })
}

impl BrowserService {
    pub(crate) fn act_transfer_prepare(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_ids: &[String],
        target: &str,
        docs: &[LocalDocSnapshot],
    ) -> Result<BrowserApplyResult, BrowserError> {
        if tab_ids.is_empty() || tab_ids.len() > 64 {
            return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("transfer-tabs"));
        }
        let mut unique: Vec<String> = Vec::new();
        for id in tab_ids {
            if id.is_empty() || unique.contains(id) {
                return Err(
                    BrowserError::new(ErrorCode::Unsupported, false).detail("transfer-tabs")
                );
            }
            unique.push(id.clone());
        }
        let target_kind = match target {
            "detached" => GroupKind::Detached,
            "main" => GroupKind::Main,
            _ => {
                return Err(
                    BrowserError::new(ErrorCode::Unsupported, false).detail("transfer-target")
                );
            }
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
            locate_owned_tab(inner, &ctx.group_id, tab_id)?;
            ensure_unlocked(inner, tab_id)?;
        }
        if close_busy(self, &ctx.window) {
            return Err(stale("close-busy"));
        }
        if inner
            .session
            .transfers
            .iter()
            .any(|transfer| transfer.source_window == ctx.window)
        {
            return Err(stale("transfer-busy"));
        }
        // Freeze and validate the logical set + shell document decisions before
        // creating any target window/group so failure leaves no trace.
        let frozen = freeze_tabs(inner, &ctx.group_id, &unique)?;
        let frozen_docs = validate_transfer_docs(&frozen, docs)?;
        let transport = inner_transport(self, inner);
        let current: Vec<TabState> = frozen
            .iter()
            .filter_map(|tab| inner.session.tab(&tab.tab_id).cloned())
            .collect();
        let plan = current_plan(transport.as_ref(), &frozen, &current);
        let destructive = plan.requires_reload_confirm;
        let probe: LeaveProbe = if destructive && transport.engine_present() {
            let reload_tabs: Vec<super::close_guard::FrozenTab> = frozen
                .iter()
                .filter(|tab| plan.reload_ids.iter().any(|id| id == &tab.tab_id))
                .cloned()
                .collect();
            probe_leave_for(transport.as_ref(), &reload_tabs)
        } else {
            LeaveProbe::allowed(true)
        };
        let leave = probe.items.clone();
        let platform_leave_supported = probe.supported;
        let leave_state = probe.state;
        let created_at = now_ms();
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
        let target_mounted =
            inner.session.leases.iter().any(|lease| {
                lease.window_label == target_window && lease.group_id == target_group_id
            });
        inner.session.transfers.push(TransferState {
            id: transfer_id.clone(),
            operation_id: operation_id.clone(),
            source_window: ctx.window.clone(),
            source_group_id: ctx.group_id.clone(),
            source_lease_id: ctx.lease_id.clone(),
            source_epoch: ctx.epoch,
            target_window: target_window.clone(),
            target_group_id: target_group_id.clone(),
            target_kind,
            tab_ids: unique.clone(),
            source_active_id,
            phase: TransferPhase::Preparing,
            target_mounted,
            target_ready_signal: false,
            created_at,
            created_target_window,
            created_target_group,
            close_source_on_commit: false,
        });
        with_guards(self, |store| {
            store.transfer_guards.push(TransferGuard {
                transfer_id: transfer_id.clone(),
                source_window: ctx.window.clone(),
                target_window: target_window.clone(),
                target_group_id: target_group_id.clone(),
                tab_ids: unique.clone(),
                frozen: frozen.clone(),
                docs: frozen_docs.clone(),
                requires_reload_confirm: plan.requires_reload_confirm,
                reload_tab_ids: plan.reload_ids.clone(),
                stay_tab_ids: plan.stay_ids.clone(),
                confirmed_reload: false,
                leave: leave.clone(),
                platform_leave_supported,
                confirmed_leave: Vec::new(),
                merge_back: false,
                auto_timeout: false,
                moved_view_ids: Vec::new(),
                created_at,
            });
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
        let committed = inner.session.transfer(&transfer_id).is_none()
            && frozen.iter().any(|tab| {
                inner
                    .session
                    .group(&ctx.group_id)
                    .is_none_or(|group| !group.tabs.iter().any(|live| live.id == tab.tab_id))
            });
        let moved_tab_ids: Vec<String> = if committed {
            frozen
                .iter()
                .map(|tab| tab.tab_id.clone())
                .filter(|id| {
                    inner
                        .session
                        .group(&ctx.group_id)
                        .is_none_or(|group| !group.tabs.iter().any(|live| &live.id == id))
                })
                .collect()
        } else {
            Vec::new()
        };
        let items: Vec<serde_json::Value> = frozen
            .iter()
            .enumerate()
            .map(|(order, tab)| item_json(tab, order, &frozen_docs))
            .collect();
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "transferId": transfer_id,
                "operationId": operation_id,
                "targetWindow": target_window,
                "targetGroupId": target_group_id,
                "target": target,
                "tabIds": unique,
                "items": items,
                "dirty": dirty_json(&frozen_docs),
                "requiresReloadConfirm": plan.requires_reload_confirm,
                "reloadTabIds": plan.reload_ids,
                "stayTabIds": plan.stay_ids,
                "leave": leave_json(&leave),
                "platformLeaveSupported": platform_leave_supported,
                "leaveState": super::close_guard::leave_state_str(leave_state),
                "destructive": destructive,
                "committed": committed,
                "movedTabIds": moved_tab_ids,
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
            return match super::close_guard::transfer_terminal(self, transfer_id) {
                Some(terminal) => Ok(BrowserApplyResult::with_result(
                    revision,
                    terminal_response(&terminal, true),
                )),
                None => Err(stale("transfer-stale")),
            };
        };
        if transfer.source_window != ctx.window && transfer.target_window != ctx.window {
            return Err(stale("transfer-owner"));
        }
        if let Some(entry) = inner
            .session
            .transfers
            .iter_mut()
            .find(|t| t.id == transfer_id)
        {
            entry.target_ready_signal = true;
        }
        if let Some(current) = inner.session.transfer(transfer_id).cloned() {
            if transfer_ready_now(inner, &current) {
                self.commit_transfer(inner, app, transfer_id);
            }
        }
        let revision = inner.session.revision;
        let payload = if inner.session.transfer(transfer_id).is_none() {
            match super::close_guard::transfer_terminal(self, transfer_id) {
                Some(terminal) => terminal_response(&terminal, false),
                None => serde_json::json!({ "transferId": transfer_id, "committed": false }),
            }
        } else {
            serde_json::json!({ "transferId": transfer_id, "committed": false, "ready": true })
        };
        Ok(BrowserApplyResult::with_result(revision, payload))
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

    /// Confirm destructive reload impact (and any reported leave protection)
    /// for a prepared transfer; releases a commit that was waiting for it.
    pub(crate) fn act_transfer_confirm(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        transfer_id: &str,
        confirmed_leave: &[String],
    ) -> Result<BrowserApplyResult, BrowserError> {
        let Some(transfer) = inner.session.transfer(transfer_id).cloned() else {
            let revision = inner.session.revision;
            return match super::close_guard::transfer_terminal(self, transfer_id) {
                Some(terminal) => {
                    let committed = terminal.status == "committed";
                    Ok(BrowserApplyResult::with_result(
                        revision,
                        serde_json::json!({
                            "transferId": transfer_id,
                            "confirmed": committed,
                            "blocked": false,
                            "already": true,
                            "committed": committed,
                            "status": terminal.status,
                            "sourceWindow": terminal.source_window,
                            "sourceGroupId": terminal.source_group_id,
                            "sourceLeaseId": terminal.source_lease_id,
                            "sourceEpoch": terminal.source_epoch,
                            "movedTabIds": terminal.moved_tab_ids,
                            "stayTabIds": terminal.stay_tab_ids,
                        }),
                    ))
                }
                None => Err(stale("transfer-stale")),
            };
        };
        if transfer.source_window != ctx.window && transfer.target_window != ctx.window {
            return Err(stale("transfer-owner"));
        }
        let Some(guard) = with_guards(self, |store| {
            store
                .transfer_guards
                .iter()
                .find(|guard| guard.transfer_id == transfer_id)
                .cloned()
        }) else {
            return Err(stale("transfer-stale"));
        };
        let current_tabs = match validate_transfer_frozen(inner, &transfer, &guard) {
            Ok(tabs) => tabs,
            Err(error) => {
                self.rollback_transfer_locked(
                    inner,
                    app,
                    transfer_id,
                    "transfer-stale",
                    Some(error),
                );
                return Err(stale("transfer-stale"));
            }
        };
        let transport = inner_transport(self, inner);
        let plan = current_plan(transport.as_ref(), &guard.frozen, &current_tabs);
        let live = transport.live_move() || !transport.engine_present();
        let mut leave = guard.leave.clone();
        let mut platform_leave_supported = guard.platform_leave_supported;
        let mut leave_state = LeaveProbeState::Allowed;
        if !live && !plan.reload_ids.is_empty() && transport.engine_present() {
            let reload_tabs: Vec<super::close_guard::FrozenTab> = guard
                .frozen
                .iter()
                .filter(|tab| plan.reload_ids.iter().any(|id| id == &tab.tab_id))
                .cloned()
                .collect();
            let probe = probe_leave_for(transport.as_ref(), &reload_tabs);
            if probe.state != LeaveProbeState::Allowed
                && !super::close_guard::leave_covered(&probe, confirmed_leave)
            {
                let revision = inner.session.revision;
                return Ok(BrowserApplyResult::with_result(
                    revision,
                    serde_json::json!({
                        "transferId": transfer_id,
                        "confirmed": false,
                        "blocked": true,
                        "leave": leave_json(&probe.items),
                        "platformLeaveSupported": probe.supported,
                        "leaveState": super::close_guard::leave_state_str(probe.state),
                        "committed": false,
                    }),
                ));
            }
            leave = probe.items.clone();
            platform_leave_supported = probe.supported;
            leave_state = probe.state;
        }
        with_guards(self, |store| {
            if let Some(guard) = store
                .transfer_guards
                .iter_mut()
                .find(|guard| guard.transfer_id == transfer_id)
            {
                guard.confirmed_reload = true;
                guard.confirmed_leave = confirmed_leave.to_vec();
                guard.leave = leave;
                guard.platform_leave_supported = platform_leave_supported;
                guard.requires_reload_confirm = plan.requires_reload_confirm;
                guard.reload_tab_ids = plan.reload_ids.clone();
                guard.stay_tab_ids = plan.stay_ids.clone();
            }
        });
        if let Some(current) = inner.session.transfer(transfer_id).cloned() {
            if transfer_ready_now(inner, &current) {
                self.commit_transfer(inner, app, transfer_id);
            }
        }
        let revision = inner.session.revision;
        let payload = if inner.session.transfer(transfer_id).is_none() {
            match super::close_guard::transfer_terminal(self, transfer_id) {
                Some(terminal) => {
                    let committed = terminal.status == "committed";
                    serde_json::json!({
                        "transferId": transfer_id,
                        "confirmed": committed,
                        "blocked": false,
                        "committed": committed,
                        "status": terminal.status,
                        "sourceWindow": terminal.source_window,
                        "sourceGroupId": terminal.source_group_id,
                        "sourceLeaseId": terminal.source_lease_id,
                        "sourceEpoch": terminal.source_epoch,
                        "movedTabIds": terminal.moved_tab_ids,
                        "stayTabIds": terminal.stay_tab_ids,
                    })
                }
                None => serde_json::json!({
                    "transferId": transfer_id,
                    "confirmed": true,
                    "blocked": false,
                    "committed": false,
                }),
            }
        } else {
            serde_json::json!({
                "transferId": transfer_id,
                "confirmed": true,
                "blocked": false,
                "committed": false,
            })
        };
        Ok(BrowserApplyResult::with_result(revision, payload))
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
        self.commit_transfer_impl(inner, app, transfer_id);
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
        self.rollback_transfer_impl(inner, app, transfer_id, reason, error);
    }
}
