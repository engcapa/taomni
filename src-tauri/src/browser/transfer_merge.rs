//! R05 transfer commit, rollback and merge-back implementation.

use super::close_guard::{
    FrozenTab, MergeContext, MergeStart, TransferGuard, TransferTerminal,
    close_detached_window_now, freeze_tab, leave_covered, probe_leave_for,
    record_transfer_terminal, with_guards,
};
use super::model::*;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::*;
use super::session_transfer::{spawn_timeout, transfer_ready_now};
use super::store::now_ms;
use super::transfer_ops::{current_plan, synthetic_transfer_guard, validate_transfer_frozen};
use super::view_transport::LeaveProbeState;
use super::view_transport::{ViewTransport, inner_transport, sync_visible};
use std::collections::HashSet;
use std::sync::Arc;
use tauri::AppHandle;

fn local_handoff(tab: &mut TabState) {
    if let Some(local) = tab.local.as_mut() {
        local.preview = None;
        local.needs_open = true;
        local.allow_network = false;
        local.proxy_mode = None;
        local.identity_key = None;
        local.document_generation = 0;
        tab.phase = TabPhase::Deferred;
        tab.error = None;
        tab.view_ready = false;
        tab.nav_id = tab.nav_id.saturating_add(1);
    }
}

fn relocate_views_back(
    transport: &dyn ViewTransport,
    inner: &Inner,
    transfer: &TransferState,
    moved: &[String],
) {
    if moved.is_empty() || !transport.engine_present() {
        return;
    }
    let Some(source) = inner.session.group(&transfer.source_group_id) else {
        return;
    };
    let layout = source.layout.clone();
    let (rect, visible) = layout
        .map(|layout| (layout.rect, layout.visible))
        .or_else(|| {
            inner
                .session
                .group(&transfer.target_group_id)
                .and_then(|group| group.layout.clone())
                .map(|layout| (layout.rect, layout.visible))
        })
        .unwrap_or((
            BrowserRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            },
            true,
        ));
    let _ = transport.move_views(moved, &transfer.source_window, rect, visible);
}

impl BrowserService {
    /// Commit a prepared transfer whose target window is mounted and measured.
    pub(crate) fn commit_transfer_impl(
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
        let stored_guard = with_guards(self, |store| {
            store
                .transfer_guards
                .iter()
                .find(|guard| guard.transfer_id == transfer_id)
                .cloned()
        });
        let mut guard = match stored_guard {
            Some(guard) => guard,
            None => match synthetic_transfer_guard(inner, &transfer) {
                Some(guard) => guard,
                None => {
                    self.rollback_transfer_locked(inner, app, transfer_id, "transfer-stale", None);
                    return;
                }
            },
        };
        let mut current_tabs = match validate_transfer_frozen(inner, &transfer, &guard) {
            Ok(tabs) => tabs,
            Err(error) => {
                self.rollback_transfer_locked(
                    inner,
                    app,
                    transfer_id,
                    "transfer-stale",
                    Some(error),
                );
                return;
            }
        };
        // Target group must still belong to the transfer target window before
        // any native view is reparented.
        let target_ok = inner
            .session
            .group(&transfer.target_group_id)
            .is_some_and(|group| group.window_label == transfer.target_window);
        if !target_ok {
            self.rollback_transfer_locked(inner, app, transfer_id, "transfer-stale", None);
            return;
        }
        let transport = inner_transport(self, inner);
        let plan = current_plan(transport.as_ref(), &guard.frozen, &current_tabs);
        if !plan.missing_view_ids.is_empty() {
            self.rollback_transfer_locked(
                inner,
                app,
                transfer_id,
                "transfer-missing-view",
                Some(BrowserError::unavailable("transfer-missing-view")),
            );
            return;
        }
        let live = transport.live_move() || !transport.engine_present();
        if !live {
            if plan.moved_ids.is_empty() {
                self.rollback_transfer_locked(
                    inner,
                    app,
                    transfer_id,
                    "transfer-restart-required",
                    None,
                );
                return;
            }
            if plan.requires_reload_confirm && !guard.confirmed_reload {
                // Wait for `transfer.confirm`; the preparation timeout bounds
                // how long the target window may stay open unconfirmed.
                return;
            }
            if !plan.reload_ids.is_empty() && transport.engine_present() {
                let reload_tabs: Vec<FrozenTab> = guard
                    .frozen
                    .iter()
                    .filter(|tab| plan.reload_ids.iter().any(|id| id == &tab.tab_id))
                    .cloned()
                    .collect();
                let probe = probe_leave_for(transport.as_ref(), &reload_tabs);
                let covered = probe.state == LeaveProbeState::Allowed
                    || leave_covered(&probe, &guard.confirmed_leave);
                if !covered {
                    self.rollback_transfer_locked(
                        inner,
                        app,
                        transfer_id,
                        "transfer-leave-changed",
                        None,
                    );
                    return;
                }
            }
            // Destructive rebuild: the user confirmed reload impact. Stop the
            // old source views first, then prepare the safe GET replay state.
            for id in &plan.reload_ids {
                transport.destroy_view(id);
            }
            for tab in &mut current_tabs {
                if !plan.reload_ids.iter().any(|id| id == &tab.id) {
                    continue;
                }
                let url = tab
                    .pending_url
                    .clone()
                    .or_else(|| tab.committed_url.clone());
                if let Some(url) = url {
                    tab.begin_navigation(Some("GET".to_string()));
                    tab.pending_url = Some(url);
                }
                tab.view_ready = false;
                tab.error = None;
            }
        } else {
            // Live move: only actual native views reach the driver. If the
            // subset is empty Core still commits the logical handoff and
            // records the target layout for when a native page is shown.
            if plan.move_view_ids.is_empty() {
                transport.set_window_layout(
                    &transfer.target_window,
                    layout.rect.clone(),
                    layout.visible,
                );
            } else {
                if let Err(error) = transport.move_views(
                    &plan.move_view_ids,
                    &transfer.target_window,
                    layout.rect.clone(),
                    layout.visible,
                ) {
                    self.rollback_transfer_locked(
                        inner,
                        app,
                        transfer_id,
                        "transfer-move-failed",
                        Some(error),
                    );
                    return;
                }
                guard.moved_view_ids = plan.move_view_ids.clone();
                for tab in &mut current_tabs {
                    if plan.move_view_ids.iter().any(|id| id == &tab.id) && tab.kind == TabKind::Web
                    {
                        tab.view_ready = true;
                    }
                }
            }
        }
        // Everything that can fail is done. Clone the source group's current
        // ordered tabs and build the post-commit projections.
        let Some(source) = inner.session.group(&transfer.source_group_id).cloned() else {
            relocate_views_back(transport.as_ref(), inner, &transfer, &guard.moved_view_ids);
            self.rollback_transfer_locked(inner, app, transfer_id, "transfer-stale", None);
            return;
        };
        if inner.session.group(&transfer.target_group_id).is_none() {
            relocate_views_back(transport.as_ref(), inner, &transfer, &guard.moved_view_ids);
            self.rollback_transfer_locked(inner, app, transfer_id, "transfer-stale", None);
            return;
        }
        let moved_set: HashSet<&str> = plan.moved_ids.iter().map(String::as_str).collect();
        let updated: std::collections::HashMap<String, TabState> = current_tabs
            .into_iter()
            .map(|tab| (tab.id.clone(), tab))
            .collect();
        let mut moved_ordered: Vec<TabState> = Vec::new();
        for frozen in &guard.frozen {
            if !moved_set.contains(frozen.tab_id.as_str()) {
                continue;
            }
            let Some(mut tab) = updated.get(&frozen.tab_id).cloned() else {
                continue;
            };
            if tab.kind == TabKind::Local {
                local_handoff(&mut tab);
            }
            // A tab the user moved with its group is permanently user-owned;
            // a moved auto-placeholder must never be consumed by a later merge.
            tab.mark_user_owned();
            moved_ordered.push(tab);
        }
        let mut remaining: Vec<TabState> = Vec::new();
        for tab in &source.tabs {
            if moved_set.contains(tab.id.as_str()) {
                continue;
            }
            let next = updated.get(&tab.id).cloned().unwrap_or_else(|| tab.clone());
            remaining.push(next);
        }
        let source_active_index = source.active_index();
        let new_source_active = source
            .active_tab_id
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
            .filter(|id| moved_set.contains(id.as_str()))
            .or_else(|| moved_ordered.last().map(|tab| tab.id.clone()));
        let mut existing_target_active = inner
            .session
            .group(&transfer.target_group_id)
            .and_then(|group| group.active_tab_id.clone());
        let source_empty_detached = remaining.is_empty() && source.kind == GroupKind::Detached;
        {
            if let Some(target) = inner.session.group_mut(&transfer.target_group_id) {
                // Only consume an unused Core auto-placeholder when the target
                // has no user pages of its own: the incoming transfer replaces
                // that placeholder instead of appending after it (which left an
                // extra "New tab" in merge-back). User-created blanks and
                // pinned/edited/moved-in pages are preserved.
                let target_has_user_page =
                    target.tabs.iter().any(|tab| !tab.is_unused_placeholder());
                if !target_has_user_page && !moved_ordered.is_empty() {
                    target.tabs.retain(|tab| !tab.is_unused_placeholder());
                    if existing_target_active
                        .as_ref()
                        .is_some_and(|active| target.tabs.iter().all(|tab| &tab.id != active))
                    {
                        existing_target_active = None;
                    }
                }
                target.tabs.extend(moved_ordered.iter().cloned());
                if let Some(active) = target_active.as_ref() {
                    target.active_tab_id = Some(active.clone());
                } else if target.active_tab_id.is_none() {
                    target.active_tab_id = existing_target_active
                        .or_else(|| target.tabs.last().map(|tab| tab.id.clone()));
                }
            }
            if let Some(active) = target_active.as_ref() {
                inner
                    .session
                    .touch_active(&transfer.target_group_id, Some(active.clone()));
            }
            if source_empty_detached {
                inner.session.remove_group(&transfer.source_group_id);
            } else if let Some(group) = inner.session.group_mut(&transfer.source_group_id) {
                group.tabs = remaining;
                group.active_tab_id = new_source_active.clone();
            }
            if let Some(active) = new_source_active.as_ref() {
                inner
                    .session
                    .touch_active(&transfer.source_group_id, Some(active.clone()));
            }
            inner.session.transfers.retain(|t| t.id != transfer.id);
            with_guards(self, |store| {
                store
                    .transfer_guards
                    .retain(|guard| guard.transfer_id != transfer.id);
            });
            inner.session.bump();
        }
        // Revoke old local grants only after the ownership commit succeeded.
        for tab in &moved_ordered {
            if tab.kind == TabKind::Local {
                if let Some(local) = inner.local.clone() {
                    let _ = local.close_tab(&tab.id, &transfer.source_window);
                }
            }
        }
        let target_window = transfer.target_window.clone();
        let source_window = transfer.source_window.clone();
        sync_visible(
            transport.as_ref(),
            inner,
            &target_window,
            &transfer.target_group_id,
            target_active.as_deref(),
        );
        self.push_snapshot(inner, &target_window);
        if source_empty_detached {
            if let Some(local) = inner.local.clone() {
                let _ = local.close_window(&source_window);
            }
            if let Some(download) = inner.download.clone() {
                let _ = download.transfer_owner(&source_window, &target_window);
            }
        } else if inner.session.group(&transfer.source_group_id).is_some() {
            sync_visible(
                transport.as_ref(),
                inner,
                &source_window,
                &transfer.source_group_id,
                new_source_active.as_deref(),
            );
            self.push_snapshot(inner, &source_window);
        }
        self.persist_checkpoint(inner, &target_window);
        // Resume pending loads only after the ownership commit: Deferred and
        // blank tabs are never loaded; Loading tabs without a view are claimed
        // once through the shared R06 scheduler.
        self.start_pending_loads(inner, app, &transfer.target_group_id);
        let moved_ids: Vec<String> = moved_ordered.iter().map(|tab| tab.id.clone()).collect();
        let stay_ids = plan.stay_ids.clone();
        self.track_handoff(
            inner,
            &transfer,
            &moved_ids,
            source_empty_detached && !guard.auto_timeout,
        );
        record_transfer_terminal(
            self,
            TransferTerminal {
                transfer_id: transfer.id.clone(),
                status: "committed".into(),
                source_window: source_window.clone(),
                source_group_id: transfer.source_group_id.clone(),
                source_lease_id: transfer.source_lease_id.clone(),
                source_epoch: transfer.source_epoch,
                moved_tab_ids: moved_ids.clone(),
                stay_tab_ids: stay_ids.clone(),
            },
        );
        let mut change = self.make_change(
            inner,
            &source_window,
            "transfer",
            None,
            None,
            serde_json::json!({
                "transferId": transfer.id.clone(),
                "status": "committed",
                "sourceWindow": source_window.clone(),
                "sourceGroupId": transfer.source_group_id.clone(),
                "sourceLeaseId": transfer.source_lease_id.clone(),
                "sourceEpoch": transfer.source_epoch,
                "targetWindow": transfer.target_window.clone(),
                "targetGroupId": transfer.target_group_id.clone(),
                "movedTabIds": moved_ids,
                "stayTabIds": stay_ids,
            }),
        );
        // Removing the last tab also removes its source lease. Preserve the
        // frozen envelope even when make_change can no longer resolve it.
        change.group_id = transfer.source_group_id.clone();
        change.epoch = transfer.source_epoch;
        inner.outbox.push(EmitJob::Change {
            window: source_window.clone(),
            change,
        });
        if source_empty_detached {
            // Unmounted fallback merges have no renderer to acknowledge.
            if guard.auto_timeout {
                inner.closing_windows.insert(source_window.clone());
                inner.outbox.push(EmitJob::CloseWindow {
                    window: source_window,
                });
            }
        }
    }

    /// Roll back a pending transfer without partial mutation; native views are
    /// relocated to the source window and source visibility/focus restored.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rollback_transfer_impl(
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
        record_transfer_terminal(
            self,
            TransferTerminal {
                transfer_id: transfer.id.clone(),
                status: match reason {
                    "transfer-timeout" => "timeout",
                    "transfer-aborted" => "aborted",
                    _ => "rolled_back",
                }
                .into(),
                source_window: transfer.source_window.clone(),
                source_group_id: transfer.source_group_id.clone(),
                source_lease_id: transfer.source_lease_id.clone(),
                source_epoch: transfer.source_epoch,
                moved_tab_ids: Vec::new(),
                stay_tab_ids: transfer.tab_ids.clone(),
            },
        );
        let guard = with_guards(self, |store| {
            let index = store
                .transfer_guards
                .iter()
                .position(|guard| guard.transfer_id == transfer_id);
            index.map(|index| store.transfer_guards.remove(index))
        });
        if let Some(guard) = guard.as_ref() {
            relocate_views_back(
                inner_transport(self, inner).as_ref(),
                inner,
                &transfer,
                &guard.moved_view_ids,
            );
        }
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
        // Restore source projection/visibility (and parent focus ordering) when
        // the source window is still alive.
        if let Some(source) = inner.session.group(&transfer.source_group_id).cloned() {
            let transport = inner_transport(self, inner);
            if transport.engine_present() {
                if let Some(layout) = source.layout.as_ref() {
                    transport.set_window_layout(
                        &transfer.source_window,
                        layout.rect.clone(),
                        layout.visible,
                    );
                }
                sync_visible(
                    transport.as_ref(),
                    inner,
                    &transfer.source_window,
                    &transfer.source_group_id,
                    source.active_tab_id.as_deref(),
                );
            }
        }
        if reason != "transfer-source-closed"
            && inner.session.group(&transfer.source_group_id).is_some()
        {
            let window = transfer.source_window.clone();
            let mut notice = super::session_transfer::notice_for(reason);
            if let Some(error) = error {
                notice.code = match error.code {
                    ErrorCode::Timeout => "TIMEOUT".into(),
                    ErrorCode::Cancelled => "CANCELLED".into(),
                    ErrorCode::ProxyFailed => "PROXY_FAILED".into(),
                    _ => "UNAVAILABLE".into(),
                };
                // Keep the deterministic reason detail (e.g. `transfer-failed`,
                // `transfer-missing-view`) so the shell can reset close state;
                // native detail ids are internal and may be arbitrary.
                let _ = error.detail_id;
                notice.action = Some("retry".into());
            }
            self.push_notice_delta(inner, &window, notice);
            self.push_snapshot(inner, &window);
        }
        let status = match reason {
            "transfer-timeout" => "timeout",
            "transfer-aborted" => "aborted",
            _ => "rolled_back",
        };
        self.push_change(
            inner,
            &transfer.source_window,
            "transfer",
            None,
            None,
            serde_json::json!({
                "transferId": transfer.id.clone(),
                "status": status,
                "sourceWindow": transfer.source_window.clone(),
                "sourceGroupId": transfer.source_group_id.clone(),
                "sourceLeaseId": transfer.source_lease_id.clone(),
                "sourceEpoch": transfer.source_epoch,
                "reason": reason,
            }),
        );
        let _ = app;
    }

    /// Create or reuse a merge-back transfer for a detached window. With
    /// `context == None` this is the legacy fallback path (old shell / unmounted
    /// window) which already treats the close as confirmed.
    pub(crate) fn begin_merge_to_main(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        label: &str,
        context: Option<MergeContext>,
    ) -> MergeStart {
        if let Some(existing) = inner
            .session
            .transfers
            .iter()
            .find(|transfer| transfer.source_window == label)
            .map(|transfer| transfer.id.clone())
        {
            return MergeStart {
                transfer_id: Some(existing),
                merged: false,
                closing: false,
                no_tabs: false,
            };
        }
        let Some(group) = inner.session.group_for_window(label).cloned() else {
            close_detached_window_now(inner, label);
            return MergeStart {
                transfer_id: None,
                merged: false,
                closing: true,
                no_tabs: true,
            };
        };
        if group.kind != GroupKind::Detached {
            return MergeStart::default();
        }
        if group.tabs.is_empty() {
            close_detached_window_now(inner, label);
            return MergeStart {
                transfer_id: None,
                merged: false,
                closing: true,
                no_tabs: true,
            };
        }
        let existing_main = inner.session.main_group().map(|group| group.id.clone());
        let (target_group_id, created_target_group) = match existing_main {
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
        let target_mounted =
            inner.session.leases.iter().any(|lease| {
                lease.window_label == MAIN_WINDOW && lease.group_id == target_group_id
            });
        let transfer_id = new_id("xfer");
        let frozen: Vec<FrozenTab> = group.tabs.iter().map(freeze_tab).collect();
        let tab_ids: Vec<String> = frozen.iter().map(|tab| tab.tab_id.clone()).collect();
        let auto_timeout = context.is_none();
        let (docs, confirmed_reload, leave, platform_leave_supported, confirmed_leave) =
            match context {
                Some(context) => (
                    context.docs,
                    context.confirmed_reload,
                    context.leave,
                    context.platform_leave_supported,
                    context.confirmed_leave,
                ),
                None => (Vec::new(), true, Vec::new(), true, Vec::new()),
            };
        inner.session.transfers.push(TransferState {
            id: transfer_id.clone(),
            operation_id: transfer_id.clone(),
            source_window: label.to_string(),
            source_group_id: group.id.clone(),
            source_lease_id: inner
                .session
                .leases
                .iter()
                .find(|lease| lease.window_label == label && lease.group_id == group.id)
                .map(|lease| lease.lease_id.clone())
                .unwrap_or_default(),
            source_epoch: inner
                .session
                .leases
                .iter()
                .find(|lease| lease.window_label == label && lease.group_id == group.id)
                .map(|lease| lease.epoch)
                .unwrap_or(0),
            target_window: MAIN_WINDOW.into(),
            target_group_id: target_group_id.clone(),
            target_kind: GroupKind::Main,
            tab_ids: tab_ids.clone(),
            source_active_id: group.active_tab_id.clone(),
            phase: TransferPhase::Preparing,
            target_mounted,
            target_ready_signal: false,
            created_at: now_ms(),
            created_target_window: false,
            created_target_group,
            close_source_on_commit: true,
        });
        with_guards(self, |store| {
            store.transfer_guards.push(TransferGuard {
                transfer_id: transfer_id.clone(),
                source_window: label.to_string(),
                target_window: MAIN_WINDOW.into(),
                target_group_id: target_group_id.clone(),
                tab_ids: tab_ids.clone(),
                frozen,
                docs,
                requires_reload_confirm: false,
                reload_tab_ids: Vec::new(),
                stay_tab_ids: Vec::new(),
                confirmed_reload,
                leave,
                platform_leave_supported,
                confirmed_leave,
                merge_back: true,
                auto_timeout,
                moved_view_ids: Vec::new(),
                created_at: now_ms(),
            });
        });
        self.push_open_request(
            inner,
            MAIN_WINDOW,
            OpenRequestEvent {
                operation_id: transfer_id.clone(),
                group_id: target_group_id.clone(),
                resource: OpenResource::Home,
                mode: "open".into(),
            },
        );
        if let Some(pending) = inner.session.transfer(&transfer_id).cloned() {
            if transfer_ready_now(inner, &pending) {
                self.commit_transfer(inner, app, &transfer_id);
            }
        }
        spawn_timeout(self, &transfer_id);
        let merged = super::close_guard::transfer_terminal(self, &transfer_id)
            .is_some_and(|t| t.status == "committed" && !t.moved_tab_ids.is_empty());
        let closing = merged && inner.session.group_for_window(label).is_none();
        MergeStart {
            transfer_id: Some(transfer_id),
            merged,
            closing,
            no_tabs: false,
        }
    }
}
