//! App-exit batch implementation (review S03; extracted from close_coordinator.rs).
//!
//! Core freezes the main window, every detached window and hidden groups; each
//! original window resolves its local docs and leave confirmations; the exit
//! commits only after every window accepts.

mod publish;

use super::close_guard::{
    CloseGuard, CloseKind, DecisionOutcome, ExitBatch, ExitRequestEvent, ExitStatusEvent,
    ExitWindow, ExitWindowStatus, FrozenDoc, FrozenTab, dirty_json, freeze_tabs, item_json,
    leave_covered, leave_json, leave_state_str, probe_leave_for, prune_expired,
    revalidate_close_tabs, validate_close_decisions, validate_exit_main_docs, with_guards,
};
use super::model::*;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::{GroupState, MAIN_WINDOW, new_id};
use super::store::now_ms;
use super::view_transport::{LeaveProbe, inner_transport};
use std::sync::Arc;

impl BrowserService {
    // ── App-exit batch (review S03) ────────────────────────────────────────

    /// Locking entry point for `browser_exit_prepare`.
    pub(crate) fn exit_prepare(
        self: &Arc<Self>,
        docs: &[LocalDocSnapshot],
    ) -> Result<BrowserApplyResult, BrowserError> {
        self.exit_prepare_scoped(docs, None, true)
    }
    pub(crate) fn exit_prepare_scoped(
        self: &Arc<Self>,
        docs: &[LocalDocSnapshot],
        global: Option<&str>,
        main_receipt: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let mut inner = self.lock();
        let result = self.act_exit_prepare(&mut inner, docs, global, main_receipt);
        drop(inner);
        self.flush();
        result
    }

    /// Locking entry point for `browser_exit_commit`.
    pub(crate) fn exit_commit(
        self: &Arc<Self>,
        operation_id: &str,
        decisions: &[LocalDocDecision],
        confirmed_leave: &[String],
    ) -> Result<BrowserApplyResult, BrowserError> {
        let mut inner = self.lock();
        let result = self.act_exit_commit(&mut inner, operation_id, decisions, confirmed_leave);
        drop(inner);
        self.flush();
        result
    }

    /// Locking entry point for `browser_exit_cancel`.
    pub(crate) fn exit_cancel(
        self: &Arc<Self>,
        operation_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let mut inner = self.lock();
        let result = self.act_exit_cancel(&mut inner, operation_id);
        drop(inner);
        self.flush();
        result
    }

    /// Freeze an app-exit preflight covering the main window (even when its
    /// browser surface is unmounted), every detached window and hidden groups.
    /// Native pages are probed here; local documents are resolved by each
    /// original window before `exit_commit`.
    fn act_exit_prepare(
        self: &Arc<Self>,
        inner: &mut Inner,
        docs: &[LocalDocSnapshot],
        global: Option<&str>,
        main_receipt: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        if inner.down {
            return Err(BrowserError::unavailable("shutting-down"));
        }
        if inner.exiting {
            return Err(BrowserError::unavailable("exiting"));
        }
        inner.exit_finalize = None;
        let now = now_ms();
        let existing: Vec<String> = with_guards(self, |store| {
            prune_expired(store, now);
            store
                .exit_batches
                .iter()
                .map(|batch| batch.operation_id.clone())
                .collect()
        });
        for operation_id in existing {
            self.abort_exit_batch_inner(
                inner,
                Some(&operation_id),
                MAIN_WINDOW,
                "aborted",
                "exit-superseded",
            );
        }
        with_guards(self, |store| {
            prune_expired(store, now);
            if !store.close_guards.is_empty() || !store.window_holds.is_empty() {
                return Err(BrowserError::stale_owner("close-busy"));
            }
            Ok(())
        })?;
        if !inner.session.transfers.is_empty() {
            return Err(BrowserError::stale_owner("transfer-busy"));
        }
        let groups: Vec<GroupState> = inner.session.groups.clone();
        let leases: Vec<(String, String)> = inner
            .session
            .leases
            .iter()
            .map(|lease| (lease.window_label.clone(), lease.group_id.clone()))
            .collect();
        let has_lease = |window: &str, group_id: &str| {
            leases.iter().any(|(lease_window, lease_group)| {
                lease_window == window && lease_group == group_id
            })
        };
        let main_group = groups
            .iter()
            .find(|group| group.window_label == MAIN_WINDOW)
            .cloned();
        let mut detached: Vec<GroupState> = groups
            .iter()
            .filter(|group| group.window_label != MAIN_WINDOW)
            .cloned()
            .collect();
        detached.sort_by(|left, right| left.window_label.cmp(&right.window_label));
        for group in &detached {
            // A detached group with tabs but no mounted shell cannot resolve
            // its local edit decisions: fail closed instead of guessing.
            if !has_lease(&group.window_label, &group.id) && !group.tabs.is_empty() {
                return Err(BrowserError::new(ErrorCode::Unavailable, true)
                    .detail("exit-window-unavailable"));
            }
        }
        let revision = inner.session.revision;
        let mut main_guard: Option<CloseGuard> = None;
        let mut main_tabs: Vec<FrozenTab> = Vec::new();
        let mut main_docs: Vec<FrozenDoc> = Vec::new();
        let mut main_probe = LeaveProbe::allowed(true);
        let main_group_id = main_group
            .as_ref()
            .map(|group| group.id.clone())
            .unwrap_or_default();
        let mut operation_id = global.map(str::to_owned).unwrap_or_else(|| new_id("exit"));
        if let Some(group) = main_group.as_ref() {
            let tab_ids: Vec<String> = group.tabs.iter().map(|tab| tab.id.clone()).collect();
            main_tabs = freeze_tabs(inner, &group.id, &tab_ids)?;
            main_docs = validate_exit_main_docs(&main_tabs, docs)?;
            let transport = inner_transport(self, inner);
            main_probe = if !main_tabs.is_empty() && transport.engine_present() {
                probe_leave_for(transport.as_ref(), &main_tabs)
            } else {
                LeaveProbe::allowed(true)
            };
            if global.is_none() {
                operation_id = new_id("close");
            }
            main_guard = Some(CloseGuard {
                operation_id: operation_id.clone(),
                owner: MAIN_WINDOW.to_string(),
                kind: CloseKind::Window,
                group_id: group.id.clone(),
                revision,
                tab_ids,
                anchor_tab_id: None,
                tabs: main_tabs.clone(),
                docs: main_docs.clone(),
                leave: main_probe.items.clone(),
                platform_leave_supported: main_probe.supported,
                created_at: now,
                exit_batch: true,
                exit_batch_id: Some(operation_id.clone()),
            });
        }
        let mut windows: Vec<ExitWindow> = Vec::new();
        windows.push(ExitWindow {
            window: MAIN_WINDOW.to_string(),
            group_id: main_group_id.clone(),
            has_lease: main_group
                .as_ref()
                .is_some_and(|group| has_lease(MAIN_WINDOW, &group.id)),
            tab_ids: main_tabs.iter().map(|tab| tab.tab_id.clone()).collect(),
            status: if main_guard.is_some() {
                ExitWindowStatus::Pending
            } else {
                ExitWindowStatus::Approved
            },
            guard_operation_id: main_guard.as_ref().map(|guard| guard.operation_id.clone()),
            reason: None,
        });
        let mut requests: Vec<(String, String)> = Vec::new();
        for group in &detached {
            let lease = has_lease(&group.window_label, &group.id);
            let tab_ids: Vec<String> = group.tabs.iter().map(|tab| tab.id.clone()).collect();
            let should_request = lease && !tab_ids.is_empty();
            windows.push(ExitWindow {
                window: group.window_label.clone(),
                group_id: group.id.clone(),
                has_lease: lease,
                tab_ids,
                status: if should_request {
                    ExitWindowStatus::Pending
                } else {
                    ExitWindowStatus::Approved
                },
                guard_operation_id: None,
                reason: None,
            });
            if should_request {
                requests.push((group.window_label.clone(), group.id.clone()));
            }
        }
        let batch = ExitBatch {
            operation_id: operation_id.clone(),
            revision,
            created_at: now,
            windows,
            leases: Self::exit_leases(inner),
            main_receipt,
        };
        with_guards(self, |store| {
            if let Some(guard) = main_guard.clone() {
                store.close_guards.push(guard);
            }
            store.exit_batches.push(batch.clone());
        });
        for (window, group_id) in requests {
            inner.outbox.push(EmitJob::ExitRequest {
                window: window.clone(),
                event: ExitRequestEvent {
                    operation_id: operation_id.clone(),
                    window,
                    group_id,
                    intent: "exit".into(),
                },
            });
        }
        let response_items = main_tabs
            .iter()
            .enumerate()
            .map(|(order, tab)| item_json(tab, order, &main_docs))
            .collect::<Vec<_>>();
        let exit_windows: Vec<serde_json::Value> = batch
            .windows
            .iter()
            .map(|window| {
                let local_tabs: Vec<serde_json::Value> = groups
                    .iter()
                    .find(|group| group.window_label == window.window)
                    .map(|group| {
                        group
                            .tabs
                            .iter()
                            .filter_map(|tab| {
                                let local = tab.local.as_ref()?;
                                Some(serde_json::json!({
                                    "tabId": tab.id,
                                    "path": local.path,
                                    "name": local.name,
                                }))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                serde_json::json!({
                    "window": window.window,
                    "groupId": window.group_id,
                    "hasLease": window.has_lease,
                    "status": window.status.as_str(),
                    "tabIds": window.tab_ids,
                    "localTabs": local_tabs,
                })
            })
            .collect();
        let destructive = !main_tabs.is_empty();
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "operationId": operation_id,
                "kind": "window",
                "target": "window",
                "ownerWindow": MAIN_WINDOW,
                "groupId": main_group_id,
                "revision": revision,
                "tabIds": main_tabs.iter().map(|tab| tab.tab_id.clone()).collect::<Vec<_>>(),
                "items": response_items,
                "dirty": dirty_json(&main_docs),
                "leave": leave_json(&main_probe.items),
                "platformLeaveSupported": main_probe.supported,
                "leaveState": leave_state_str(main_probe.state),
                "destructive": destructive,
                "exitBatch": true,
                "exitWindows": exit_windows,
            }),
        ))
    }

    /// Approve one detached window's part of the exit batch without closing or
    /// merging it. Commit validates its frozen docs/leave and releases its
    /// guard; the window stays open until the process exits.
    pub(crate) fn act_exit_child_commit(
        self: &Arc<Self>,
        inner: &mut Inner,
        guard: &CloseGuard,
        decisions: &[LocalDocDecision],
        confirmed_leave: &[String],
    ) -> Result<BrowserApplyResult, BrowserError> {
        let window = guard.owner.clone();
        let fail = |this: &Arc<Self>, inner: &mut Inner, reason: &str, error: BrowserError| {
            this.abort_exit_batch_inner(inner, None, &window, "failed", reason);
            error
        };
        if inner.session.revision != guard.revision {
            return Err(fail(
                self,
                inner,
                "exit-stale",
                BrowserError::stale_owner("close-stale"),
            ));
        }
        if revalidate_close_tabs(inner, guard).is_err() {
            return Err(fail(
                self,
                inner,
                "exit-stale",
                BrowserError::stale_owner("close-stale"),
            ));
        }
        match validate_close_decisions(guard, decisions) {
            Ok(DecisionOutcome::Cancelled) => {
                self.abort_exit_batch_inner(inner, None, &window, "cancelled", "exit-cancelled");
                let revision = inner.session.revision;
                return Ok(BrowserApplyResult::with_result(
                    revision,
                    serde_json::json!({
                        "operationId": guard.operation_id,
                        "cancelled": true,
                        "blocked": false,
                        "mode": "cancelled",
                        "closedTabs": [],
                        "activeTabId": inner.session.group(&guard.group_id).and_then(|group| group.active_tab_id.clone()),
                        "merged": false,
                        "closing": false,
                        "exitBatch": true,
                    }),
                ));
            }
            Ok(DecisionOutcome::Proceed) => {}
            Err(error) => {
                if error.detail_id.as_deref() == Some("close-stale") {
                    return Err(fail(self, inner, "close-stale", error));
                }
                return Err(error);
            }
        }
        let transport = inner_transport(self, inner);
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
                    "activeTabId": inner.session.group(&guard.group_id).and_then(|group| group.active_tab_id.clone()),
                    "merged": false,
                    "closing": false,
                    "exitBatch": true,
                }),
            ));
        }
        let updated_batch = with_guards(self, |store| {
            store
                .close_guards
                .retain(|candidate| candidate.operation_id != guard.operation_id);
            if let Some(batch) = store
                .exit_batches
                .iter_mut()
                .find(|batch| batch.window(&window).is_some())
            {
                if let Some(entry) = batch.window_mut(&window) {
                    entry.status = ExitWindowStatus::Approved;
                    entry.guard_operation_id = None;
                }
                return Some(batch.clone());
            }
            None
        });
        if let Some(batch) = updated_batch {
            self.emit_exit_status(inner, &batch, &window, "approved", None);
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "operationId": guard.operation_id,
                "cancelled": false,
                "blocked": false,
                "mode": "confirmed",
                "closedTabs": [],
                "activeTabId": inner.session.group(&guard.group_id).and_then(|group| group.active_tab_id.clone()),
                "merged": false,
                "closing": false,
                "exitBatch": true,
            }),
        ))
    }

    /// Commit the app-exit preflight: validate the main window, require every
    /// detached window to be approved and release all exit guards without
    /// closing or merging any tabs.
    pub(crate) fn act_exit_commit(
        self: &Arc<Self>,
        inner: &mut Inner,
        operation_id: &str,
        decisions: &[LocalDocDecision],
        confirmed_leave: &[String],
    ) -> Result<BrowserApplyResult, BrowserError> {
        self.inspect_exit_commit(inner, operation_id, decisions, confirmed_leave, true)
    }
    /// Validate, but do not retire any actor's guard until all actors agree.
    pub(crate) fn inspect_exit_commit(
        self: &Arc<Self>,
        inner: &mut Inner,
        operation_id: &str,
        decisions: &[LocalDocDecision],
        confirmed_leave: &[String],
        publish: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let operation_id = operation_id.trim();
        let batch = with_guards(self, |store| {
            prune_expired(store, now_ms());
            store
                .exit_batches
                .iter()
                .find(|batch| batch.operation_id == operation_id)
                .cloned()
        });
        let Some(batch) = batch else {
            return Err(BrowserError::stale_owner("close-stale"));
        };
        if inner.session.revision != batch.revision || Self::exit_leases(inner) != batch.leases {
            self.abort_exit_batch_inner(
                inner,
                Some(&batch.operation_id),
                MAIN_WINDOW,
                "failed",
                "exit-stale",
            );
            return Err(BrowserError::stale_owner("close-stale"));
        }
        let main_guard = with_guards(self, |store| {
            store
                .close_guards
                .iter()
                .find(|guard| guard.exit_batch && guard.owner == MAIN_WINDOW)
                .cloned()
        });
        if let Some(guard) = main_guard.as_ref() {
            if guard.operation_id != batch.operation_id {
                self.abort_exit_batch_inner(
                    inner,
                    Some(&batch.operation_id),
                    MAIN_WINDOW,
                    "failed",
                    "exit-stale",
                );
                return Err(BrowserError::stale_owner("close-stale"));
            }
            if revalidate_close_tabs(inner, guard).is_err() {
                self.abort_exit_batch_inner(
                    inner,
                    Some(&batch.operation_id),
                    MAIN_WINDOW,
                    "failed",
                    "exit-stale",
                );
                return Err(BrowserError::stale_owner("close-stale"));
            }
            match validate_close_decisions(guard, decisions) {
                Ok(DecisionOutcome::Cancelled) => {
                    self.abort_exit_batch_inner(
                        inner,
                        Some(&batch.operation_id),
                        MAIN_WINDOW,
                        "cancelled",
                        "exit-cancelled",
                    );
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
                            "exitBatch": true,
                        }),
                    ));
                }
                Ok(DecisionOutcome::Proceed) => {}
                Err(error) => {
                    if error.detail_id.as_deref() == Some("close-stale") {
                        self.abort_exit_batch_inner(
                            inner,
                            Some(&batch.operation_id),
                            MAIN_WINDOW,
                            "failed",
                            "close-stale",
                        );
                    }
                    return Err(error);
                }
            }
            let transport = inner_transport(self, inner);
            if transport.engine_present() {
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
                            "activeTabId": inner.session.group(&guard.group_id).and_then(|group| group.active_tab_id.clone()),
                            "merged": false,
                            "closing": false,
                            "exitBatch": true,
                        }),
                    ));
                }
            }
        } else if !decisions.is_empty() {
            return Err(
                BrowserError::new(ErrorCode::PolicyDenied, false).detail("close-decision-target")
            );
        }
        let pending: Vec<String> = batch
            .windows
            .iter()
            .filter(|window| {
                window.window != MAIN_WINDOW && window.status == ExitWindowStatus::Pending
            })
            .map(|window| window.window.clone())
            .collect();
        if !pending.is_empty() {
            let active = main_guard.as_ref().and_then(|guard| {
                inner
                    .session
                    .group(&guard.group_id)
                    .and_then(|group| group.active_tab_id.clone())
            });
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({
                    "operationId": batch.operation_id,
                    "cancelled": false,
                    "blocked": false,
                    "mode": "exit-pending",
                    "exitPending": pending,
                    "closedTabs": [],
                    "activeTabId": active,
                    "merged": false,
                    "closing": false,
                    "exitBatch": true,
                }),
            ));
        }
        if batch.windows.iter().any(|window| {
            window.window != MAIN_WINDOW && window.status != ExitWindowStatus::Approved
        }) {
            self.abort_exit_batch_inner(
                inner,
                Some(&batch.operation_id),
                MAIN_WINDOW,
                "failed",
                "exit-window-failed",
            );
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({
                    "operationId": batch.operation_id,
                    "cancelled": true,
                    "blocked": false,
                    "mode": "cancelled",
                    "closedTabs": [],
                    "activeTabId": null,
                    "merged": false,
                    "closing": false,
                    "exitBatch": true,
                }),
            ));
        }
        let active = main_guard.as_ref().and_then(|guard| {
            inner
                .session
                .group(&guard.group_id)
                .and_then(|group| group.active_tab_id.clone())
        });
        if publish {
            self.seal_exit_batch(inner, &batch);
        }
        Ok(BrowserApplyResult::with_result(
            inner.session.revision,
            serde_json::json!({
                "operationId": batch.operation_id,
                "cancelled": false,
                "blocked": false,
                "mode": "confirmed",
                "closedTabs": [],
                "activeTabId": active,
                "merged": false,
                "closing": false,
                "exitBatch": true,
            }),
        ))
    }

    fn act_exit_cancel(
        self: &Arc<Self>,
        inner: &mut Inner,
        operation_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let operation_id = operation_id.trim();
        let existed = self.abort_exit_batch_inner(
            inner,
            Some(operation_id),
            MAIN_WINDOW,
            "cancelled",
            "exit-cancelled",
        );
        if let Some(state) = inner
            .exit_finalize
            .take_if(|s| s.operation_id == operation_id)
        {
            for window in state.windows {
                inner.outbox.push(EmitJob::ExitStatus {
                    window: window.clone(),
                    event: ExitStatusEvent {
                        receipt_id: None,
                        operation_id: operation_id.into(),
                        window,
                        source_window: MAIN_WINDOW.into(),
                        status: "aborted".into(),
                        reason: Some("exit-cancelled".into()),
                        remaining: vec![],
                    },
                });
            }
        }
        Ok(BrowserApplyResult::with_result(
            inner.session.revision,
            serde_json::json!({
                "operationId": operation_id,
                "cancelled": true,
                "already": !existed,
                "closedTabs": [],
            }),
        ))
    }

    /// Release every exit guard and notify all participating windows that the
    /// batch was cancelled/failed. Keeps tabs, windows and uncommitted edits.
    pub(crate) fn abort_exit_batch_inner(
        self: &Arc<Self>,
        inner: &mut Inner,
        operation_id: Option<&str>,
        source_window: &str,
        status: &str,
        reason: &str,
    ) -> bool {
        let removed = with_guards(self, |store| {
            let index = match operation_id {
                Some(operation_id) => store
                    .exit_batches
                    .iter()
                    .position(|batch| batch.operation_id == operation_id),
                None => store
                    .exit_batches
                    .iter()
                    .position(|batch| batch.window(source_window).is_some()),
            };
            let index = index?;
            let batch = store.exit_batches.remove(index);
            for window in &batch.windows {
                store
                    .close_guards
                    .retain(|guard| !(guard.exit_batch && guard.owner == window.window));
                store
                    .window_holds
                    .retain(|hold| hold.window != window.window);
            }
            Some(batch)
        });
        let Some(batch) = removed else {
            return false;
        };
        for window in &batch.windows {
            inner.outbox.push(EmitJob::ExitStatus {
                window: window.window.clone(),
                event: ExitStatusEvent {
                    receipt_id: None,
                    operation_id: batch.operation_id.clone(),
                    window: window.window.clone(),
                    source_window: source_window.to_string(),
                    status: status.to_string(),
                    reason: Some(reason.to_string()),
                    remaining: Vec::new(),
                },
            });
        }
        true
    }

    /// Abort an exit batch when one of its windows is destroyed unexpectedly.
    pub(crate) fn abort_exit_batch_for_window(
        self: &Arc<Self>,
        inner: &mut Inner,
        window: &str,
        reason: &str,
    ) -> bool {
        self.abort_exit_batch_inner(inner, None, window, "failed", reason)
    }

    fn emit_exit_status(
        self: &Arc<Self>,
        inner: &mut Inner,
        batch: &ExitBatch,
        source_window: &str,
        status: &str,
        reason: Option<&str>,
    ) {
        let remaining = batch.pending_windows();
        for window in &batch.windows {
            inner.outbox.push(EmitJob::ExitStatus {
                window: window.window.clone(),
                event: ExitStatusEvent {
                    receipt_id: None,
                    operation_id: batch.operation_id.clone(),
                    window: window.window.clone(),
                    source_window: source_window.to_string(),
                    status: status.to_string(),
                    reason: reason.map(str::to_string),
                    remaining: remaining.clone(),
                },
            });
        }
    }
}
