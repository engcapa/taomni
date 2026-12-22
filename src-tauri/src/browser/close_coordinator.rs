//! R02 close coordinator actions: prepare / commit / cancel for single-tab
//! and batch closes, window close merge-back, and the atomic batch commit.

use super::close_guard::{
    CloseGuard, CloseKind, DecisionOutcome, ExitBatch, ExitRequestEvent, ExitStatusEvent,
    ExitWindow, ExitWindowStatus, FrozenDoc, FrozenTab, MergeContext, WindowCloseHold, dirty_json,
    drop_guard, freeze_tabs, item_json, leave_covered, leave_json, leave_state_str,
    probe_leave_for, prune_expired, revalidate_close_tabs, validate_close_decisions,
    validate_close_docs, validate_exit_main_docs, with_guards,
};
use super::model::*;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::{GroupState, MAIN_WINDOW, TabState, new_id, successor_after_close};
use super::session_ops::{ActionCtx, ensure_unlocked, locate_owned_tab};
use super::session_tab_support::{
    destroy_tab_resources, finish_after_tab_change, new_blank_tab, record_closed,
};
use super::store::now_ms;
use super::view_transport::{ViewTransport, inner_transport, sync_visible};
use std::collections::HashSet;
use std::sync::Arc;
use tauri::AppHandle;

impl BrowserService {
    /// Freeze a close batch. No session mutation, no resource destruction.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_close_prepare(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        kind: &str,
        tab_id: Option<&str>,
        docs: &[LocalDocSnapshot],
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = app;
        let kind = CloseKind::parse(kind.trim()).ok_or_else(|| {
            BrowserError::new(ErrorCode::PolicyDenied, false).detail("close-kind")
        })?;
        let window = ctx.window.clone();
        let group = inner
            .session
            .group(&ctx.group_id)
            .cloned()
            .ok_or_else(|| BrowserError::stale_owner("group"))?;
        if group.window_label != window {
            return Err(BrowserError::stale_owner("group"));
        }
        if inner
            .session
            .transfers
            .iter()
            .any(|transfer| transfer.source_window == window || transfer.target_window == window)
        {
            return Err(BrowserError::stale_owner("transfer-busy"));
        }
        let now = now_ms();
        with_guards(self, |store| {
            prune_expired(store, now);
            if store.close_guards.iter().any(|guard| guard.owner == window) {
                return Err(BrowserError::stale_owner("close-busy"));
            }
            if let Some(hold) = store.window_holds.iter().find(|hold| hold.window == window) {
                if hold.prepared || kind != CloseKind::Window {
                    return Err(BrowserError::stale_owner("close-busy"));
                }
            }
            Ok(())
        })?;
        // A detached window whose exit batch is pending attaches as an exit
        // child: commit approves its decisions/probe instead of merging.
        let mut exit_batch_id: Option<String> = None;
        let exit_child = if kind == CloseKind::Window && window != MAIN_WINDOW {
            let active = with_guards(self, |store| {
                store
                    .exit_batches
                    .iter()
                    .find(|batch| batch.window(&window).is_some())
                    .cloned()
            });
            match active {
                Some(batch) => {
                    let Some(entry) = batch.window(&window) else {
                        return Err(BrowserError::stale_owner("exit-stale"));
                    };
                    if entry.group_id != ctx.group_id
                        || entry.status != super::close_guard::ExitWindowStatus::Pending
                        || entry.guard_operation_id.is_some()
                    {
                        self.abort_exit_batch_inner(
                            inner,
                            Some(&batch.operation_id),
                            &window,
                            "failed",
                            "exit-stale",
                        );
                        return Err(BrowserError::stale_owner("exit-stale"));
                    }
                    exit_batch_id = Some(batch.operation_id.clone());
                    true
                }
                None => false,
            }
        } else {
            false
        };
        let tab_id_clean = tab_id.map(str::trim).filter(|value| !value.is_empty());
        let anchor = match kind {
            CloseKind::Tab | CloseKind::Others | CloseKind::Right => {
                let anchor = tab_id_clean.ok_or_else(|| {
                    BrowserError::new(ErrorCode::PolicyDenied, false).detail("close-anchor")
                })?;
                locate_owned_tab(inner, &ctx.group_id, anchor)?;
                ensure_unlocked(inner, anchor)?;
                Some(anchor.to_string())
            }
            CloseKind::All | CloseKind::Window => None,
        };
        let all_ids: Vec<String> = group.tabs.iter().map(|tab| tab.id.clone()).collect();
        let target_ids: Vec<String> = match kind {
            CloseKind::Tab => anchor.iter().cloned().collect(),
            CloseKind::Others => {
                let anchor = anchor.as_deref().unwrap_or_default();
                all_ids
                    .iter()
                    .filter(|id| id.as_str() != anchor)
                    .cloned()
                    .collect()
            }
            CloseKind::Right => {
                let anchor = anchor.as_deref().unwrap_or_default();
                let position = all_ids
                    .iter()
                    .position(|id| id == anchor)
                    .ok_or_else(|| BrowserError::stale_owner("close-anchor"))?;
                all_ids[position + 1..].to_vec()
            }
            CloseKind::All | CloseKind::Window => all_ids.clone(),
        };
        for id in &target_ids {
            ensure_unlocked(inner, id)?;
        }
        let frozen = freeze_tabs(inner, &ctx.group_id, &target_ids)?;
        let frozen_docs = validate_close_docs(&frozen, docs)?;
        let transport = inner_transport(self, inner);
        let destructive = if exit_child {
            // App exit destroys every native view, even on live-move platforms.
            true
        } else {
            match kind {
                CloseKind::Window => window == MAIN_WINDOW || !transport.live_move(),
                _ => true,
            }
        };
        let probe = if destructive && transport.engine_present() {
            probe_leave_for(transport.as_ref(), &frozen)
        } else {
            super::view_transport::LeaveProbe::allowed(true)
        };
        let operation_id = new_id("close");
        let guard = CloseGuard {
            operation_id: operation_id.clone(),
            owner: window.clone(),
            kind,
            group_id: ctx.group_id.clone(),
            revision: inner.session.revision,
            tab_ids: target_ids,
            anchor_tab_id: anchor,
            tabs: frozen,
            docs: frozen_docs,
            leave: probe.items.clone(),
            platform_leave_supported: probe.supported,
            created_at: now,
            exit_batch: exit_child,
            exit_batch_id: exit_batch_id.clone(),
        };
        let revision = guard.revision;
        let response_items = guard
            .tabs
            .iter()
            .enumerate()
            .map(|(order, tab)| item_json(tab, order, &guard.docs))
            .collect::<Vec<_>>();
        let dirty = dirty_json(&guard.docs);
        let leave = leave_json(&guard.leave);
        let platform_leave_supported = guard.platform_leave_supported;
        let leave_state = leave_state_str(probe.state);
        let tab_ids = guard.tab_ids.clone();
        let group_id = guard.group_id.clone();
        with_guards(self, |store| {
            store.close_guards.retain(|guard| guard.owner != ctx.window);
            store.close_guards.push(guard);
            if exit_child {
                store.window_holds.retain(|hold| hold.window != ctx.window);
                if let Some(batch) = store
                    .exit_batches
                    .iter_mut()
                    .find(|batch| batch.window(&ctx.window).is_some())
                {
                    if let Some(entry) = batch.window_mut(&ctx.window) {
                        entry.guard_operation_id = Some(operation_id.clone());
                    }
                }
            } else if kind == CloseKind::Window {
                if let Some(hold) = store
                    .window_holds
                    .iter_mut()
                    .find(|hold| hold.window == ctx.window)
                {
                    hold.prepared = true;
                    hold.guard_operation_id = Some(operation_id.clone());
                } else {
                    store.window_holds.push(WindowCloseHold {
                        window: ctx.window.clone(),
                        created_at: now,
                        prepared: true,
                        guard_operation_id: Some(operation_id.clone()),
                    });
                }
            }
        });
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "operationId": operation_id,
                "kind": kind_str(kind),
                "target": if kind == CloseKind::Window { "window" } else { "close" },
                "ownerWindow": window,
                "groupId": group_id,
                "revision": revision,
                "tabIds": tab_ids,
                "items": response_items,
                "dirty": dirty,
                "leave": leave,
                "platformLeaveSupported": platform_leave_supported,
                "leaveState": leave_state,
                "destructive": destructive,
                "exitBatch": exit_child,
                "exitBatchId": exit_batch_id,
            }),
        ))
    }

    /// Commit a prepared close batch after revalidating every frozen invariant.
    pub(crate) fn act_close_commit(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        operation_id: &str,
        decisions: &[LocalDocDecision],
        confirmed_leave: &[String],
    ) -> Result<BrowserApplyResult, BrowserError> {
        let operation_id = operation_id.trim();
        let guard = with_guards(self, |store| {
            prune_expired(store, now_ms());
            store
                .close_guards
                .iter()
                .find(|guard| guard.operation_id == operation_id)
                .cloned()
        });
        let Some(guard) = guard else {
            return Err(BrowserError::stale_owner("close-stale"));
        };
        if guard.owner != ctx.window {
            return Err(BrowserError::stale_owner("close-owner"));
        }
        if guard.exit_batch {
            if guard.owner == MAIN_WINDOW {
                return self.act_exit_commit(inner, operation_id, decisions, confirmed_leave);
            }
            return self.act_exit_child_commit(inner, &guard, decisions, confirmed_leave);
        }
        if inner.session.revision != guard.revision {
            drop_guard(self, &guard.operation_id, &guard.owner, true);
            return Err(BrowserError::stale_owner("close-stale"));
        }
        if revalidate_close_tabs(inner, &guard).is_err() {
            drop_guard(self, &guard.operation_id, &guard.owner, true);
            return Err(BrowserError::stale_owner("close-stale"));
        }
        match validate_close_decisions(&guard, decisions) {
            Ok(DecisionOutcome::Cancelled) => {
                drop_guard(self, &guard.operation_id, &guard.owner, true);
                let active = inner
                    .session
                    .group(&guard.group_id)
                    .and_then(|group| group.active_tab_id.clone());
                let revision = inner.session.revision;
                return Ok(BrowserApplyResult::with_result(
                    revision,
                    serde_json::json!({
                        "operationId": guard.operation_id,
                        "cancelled": true,
                        "blocked": false,
                        "mode": "cancelled",
                        "closedTabs": [],
                        "activeTabId": active,
                        "merged": false,
                        "closing": false,
                    }),
                ));
            }
            Ok(DecisionOutcome::Proceed) => {}
            Err(error) => {
                if error.detail_id.as_deref() == Some("close-stale") {
                    drop_guard(self, &guard.operation_id, &guard.owner, true);
                }
                return Err(error);
            }
        }
        let transport = inner_transport(self, inner);
        let destructive = match guard.kind {
            CloseKind::Window => ctx.window == MAIN_WINDOW || !transport.live_move(),
            _ => true,
        };
        if destructive && transport.engine_present() {
            // Re-probe inside the commit critical section: a page that started
            // blocking, navigated, was replaced or can no longer be verified
            // must not slip through on an earlier confirmation.
            let probe = probe_leave_for(transport.as_ref(), &guard.tabs);
            if probe.state != super::view_transport::LeaveProbeState::Allowed
                && !leave_covered(&probe, confirmed_leave)
            {
                let revision = inner.session.revision;
                return Ok(BrowserApplyResult::with_result(
                    revision,
                    serde_json::json!({
                        "operationId": guard.operation_id,
                        "cancelled": false,
                        "blocked": true,
                        "mode": "leave-required",
                        "leave": leave_json(&probe.items),
                        "platformLeaveSupported": probe.supported,
                        "leaveState": leave_state_str(probe.state),
                        "closedTabs": [],
                        "activeTabId": inner.session.group(&guard.group_id).and_then(|g| g.active_tab_id.clone()),
                        "merged": false,
                        "closing": false,
                    }),
                ));
            }
        }
        if guard.kind == CloseKind::Window && self.paths.private_browser() {
            self.commit_private_close(inner, &ctx.window)?;
            drop_guard(self, &guard.operation_id, &guard.owner, true);
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({
                    "operationId":guard.operation_id,"cancelled":false,"blocked":false,"mode":"closed","closedTabs":guard.tabs.iter().map(|t|t.tab_id.clone()).collect::<Vec<_>>(),"merged":false,"closing":true
                }),
            ));
        }
        if guard.kind == CloseKind::Window {
            drop_guard(self, &guard.operation_id, &guard.owner, true);
            if ctx.window == MAIN_WINDOW {
                let active = inner
                    .session
                    .group(&guard.group_id)
                    .and_then(|group| group.active_tab_id.clone());
                let revision = inner.session.revision;
                return Ok(BrowserApplyResult::with_result(
                    revision,
                    serde_json::json!({
                        "operationId": guard.operation_id,
                        "cancelled": false,
                        "blocked": false,
                        "mode": "confirmed",
                        "closedTabs": [],
                        "activeTabId": active,
                        "merged": false,
                        "closing": false,
                    }),
                ));
            }
            let context = MergeContext {
                frozen: guard.tabs.clone(),
                docs: guard.docs.clone(),
                confirmed_reload: true,
                leave: guard.leave.clone(),
                platform_leave_supported: guard.platform_leave_supported,
                confirmed_leave: confirmed_leave.to_vec(),
            };
            let started = self.begin_merge_to_main(inner, app, &ctx.window, Some(context));
            let revision = inner.session.revision;
            let mut payload = serde_json::json!({
                "operationId": guard.operation_id,
                "cancelled": false,
                "blocked": false,
                "mode": "merge",
                "closedTabs": [],
                "activeTabId": inner.session.group(&guard.group_id).and_then(|g| g.active_tab_id.clone()),
                "merged": started.merged,
                "closing": started.closing,
                "transferId": started.transfer_id,
            });
            if let Some(id) = started.transfer_id.as_deref() {
                if let Some(terminal) = super::close_guard::transfer_terminal(self, id) {
                    payload.as_object_mut().unwrap().extend(
                        super::session_transfer::terminal_response(&terminal, false)
                            .as_object()
                            .unwrap()
                            .clone(),
                    );
                } else if inner.session.transfer(id).is_none() {
                    return Err(
                        BrowserError::new(ErrorCode::StaleOwner, false).detail("transfer-stale")
                    );
                }
            }
            return Ok(BrowserApplyResult::with_result(revision, payload));
        }
        drop_guard(self, &guard.operation_id, &guard.owner, true);
        let (closed_tabs, active_after) = self.execute_close_tabs(
            inner,
            &ctx.window,
            &ctx.group_id,
            &guard,
            transport.as_ref(),
        )?;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "operationId": guard.operation_id,
                "cancelled": false,
                "blocked": false,
                "mode": "closed",
                "closedTabs": closed_tabs,
                "activeTabId": active_after,
                "merged": false,
                "closing": false,
            }),
        ))
    }

    /// Cancel a prepared close (idempotent) and release any window-close hold.
    pub(crate) fn act_close_cancel(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        operation_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let operation_id = operation_id.trim();
        let exit_abort = with_guards(self, |store| {
            prune_expired(store, now_ms());
            if let Some(guard) = store
                .close_guards
                .iter()
                .find(|guard| guard.operation_id == operation_id)
            {
                if guard.owner != ctx.window {
                    return Err(BrowserError::stale_owner("close-owner"));
                }
                if guard.exit_batch {
                    return Ok(Some((guard.owner.clone(), None)));
                }
                return Ok(None);
            }
            if let Some(batch) = store
                .exit_batches
                .iter()
                .find(|batch| batch.window(&ctx.window).is_some())
            {
                return Ok(Some((ctx.window.clone(), Some(batch.operation_id.clone()))));
            }
            Ok(None)
        })?;
        if let Some((source, batch_operation)) = exit_abort {
            self.abort_exit_batch_inner(
                inner,
                batch_operation.as_deref(),
                &source,
                "cancelled",
                "exit-cancelled",
            );
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({
                    "operationId": operation_id,
                    "cancelled": true,
                    "already": false,
                    "closedTabs": [],
                }),
            ));
        }
        let outcome = with_guards(self, |store| {
            prune_expired(store, now_ms());
            if let Some(index) = store
                .close_guards
                .iter()
                .position(|guard| guard.operation_id == operation_id)
            {
                if store.close_guards[index].owner != ctx.window {
                    return Err(BrowserError::stale_owner("close-owner"));
                }
                store.close_guards.remove(index);
                store.window_holds.retain(|hold| hold.window != ctx.window);
                return Ok(false);
            }
            // Idempotent cancel / cleanup after a stale rejection: release any
            // hold this window still owns.
            store.window_holds.retain(|hold| hold.window != ctx.window);
            Ok(true)
        })?;
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "operationId": operation_id,
                "cancelled": true,
                "already": outcome,
                "closedTabs": [],
            }),
        ))
    }

    /// Apply a validated close batch atomically. All fallible checks ran before
    /// this function; resource release happens exactly once per closed tab.
    fn execute_close_tabs(
        self: &Arc<Self>,
        inner: &mut Inner,
        window: &str,
        group_id: &str,
        guard: &CloseGuard,
        transport: &dyn ViewTransport,
    ) -> Result<(Vec<String>, Option<String>), BrowserError> {
        let before: Vec<TabState> = inner
            .session
            .group(group_id)
            .ok_or_else(|| BrowserError::stale_owner("group"))?
            .tabs
            .clone();
        let active_before = inner
            .session
            .group(group_id)
            .and_then(|group| group.active_tab_id.clone());
        let closed_set: HashSet<&str> = guard.tab_ids.iter().map(String::as_str).collect();
        let closed_tabs: Vec<TabState> = before
            .iter()
            .filter(|tab| closed_set.contains(tab.id.as_str()))
            .cloned()
            .collect();
        let remaining: Vec<TabState> = before
            .iter()
            .filter(|tab| !closed_set.contains(tab.id.as_str()))
            .cloned()
            .collect();
        let (mut new_active, add_blank): (Option<String>, bool) = match guard.kind {
            CloseKind::Tab => {
                let closed_id = guard
                    .tab_ids
                    .first()
                    .map(String::as_str)
                    .unwrap_or_default();
                let index = before
                    .iter()
                    .position(|tab| tab.id == closed_id)
                    .unwrap_or(0);
                let successor = successor_after_close(&before, index, active_before.as_deref());
                (successor, remaining.is_empty())
            }
            CloseKind::Others => (guard.anchor_tab_id.clone(), false),
            CloseKind::Right => {
                let anchor = guard.anchor_tab_id.clone();
                let active_kept = active_before
                    .clone()
                    .filter(|id| remaining.iter().any(|tab| &tab.id == id));
                (active_kept.or(anchor), false)
            }
            CloseKind::All => (None, true),
            CloseKind::Window => {
                return Err(BrowserError::new(ErrorCode::Unsupported, true).detail("close-window"));
            }
        };
        if inner.session.group(group_id).is_none() {
            return Err(BrowserError::stale_owner("group"));
        }
        // Release each closed tab once while it is still in the session so
        // local preview sessions and their owner window are resolved from the
        // live tab state, then apply the group mutation atomically.
        for tab in &closed_tabs {
            record_closed(inner, tab);
            destroy_tab_resources(inner, &tab.id, window);
        }
        {
            let group = inner
                .session
                .group_mut(group_id)
                .ok_or_else(|| BrowserError::stale_owner("group"))?;
            group.tabs = remaining;
            group.active_tab_id = new_active.clone();
        }
        if add_blank && new_active.is_none() {
            new_active = new_blank_tab(inner, group_id);
        } else if let Some(active) = new_active.as_ref() {
            inner.session.touch_active(group_id, Some(active.clone()));
        }
        inner.session.bump();
        sync_visible(transport, inner, window, group_id, new_active.as_deref());
        let _ = finish_after_tab_change(self, inner, window);
        let closed_ids: Vec<String> = closed_tabs.iter().map(|tab| tab.id.clone()).collect();
        Ok((closed_ids, new_active))
    }
}

fn kind_str(kind: CloseKind) -> &'static str {
    match kind {
        CloseKind::Tab => "tab",
        CloseKind::Others => "others",
        CloseKind::Right => "right",
        CloseKind::All => "all",
        CloseKind::Window => "window",
    }
}
