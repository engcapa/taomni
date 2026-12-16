//! Browser window lifecycle: close-request merge-back, system close and
//! unexpected destruction recovery (design §4.2, contract §2/§10.4).

use super::model::*;
use super::service::{BrowserService, EmitJob, Inner};
use super::session::*;
use super::store::now_ms;
use super::session_transfer::{
    notice_for, restore_entries_for_tabs, spawn_timeout, transfer_ready_now,
};
use std::sync::Arc;
use tauri::{AppHandle, Manager};

impl BrowserService {
    /// `CloseRequested` for a detached browser window: merge tabs back to the
    /// main window instead of closing. Exiting/closing windows close normally.
    pub(crate) fn on_close_requested(
        self: &Arc<Self>,
        app: &AppHandle,
        label: &str,
        api: &tauri::CloseRequestApi,
    ) {
        if label == MAIN_WINDOW || !is_detached_label(label) {
            return;
        }
        if let Some(gate) = app.try_state::<crate::app_exit::ExitGate>() {
            if gate.is_committed() || gate.platform_exit_allowed() {
                return;
            }
        }
        {
            let inner = self.lock();
            if inner.down || inner.exiting || inner.closing_windows.contains(label) {
                return;
            }
            let has_group = inner.session.group_for_window(label).is_some();
            let involved = inner
                .session
                .transfers
                .iter()
                .any(|transfer| transfer.source_window == label || transfer.target_window == label);
            if !has_group && !involved {
                return;
            }
        }
        api.prevent_close();
        // Abort any pending transfer involving this window before merging.
        let pending: Vec<(String, bool)> = {
            let inner = self.lock();
            inner
                .session
                .transfers
                .iter()
                .filter(|transfer| transfer.source_window == label || transfer.target_window == label)
                .map(|transfer| (transfer.id.clone(), transfer.target_window == label))
                .collect()
        };
        for (transfer_id, is_target) in pending {
            let reason = if is_target {
                "transfer-target-closed"
            } else {
                "transfer-aborted"
            };
            self.rollback_transfer(&transfer_id, reason, None);
        }
        {
            let mut inner = self.lock();
            self.start_merge_to_main_inner(&mut inner, Some(app), label);
        }
        self.flush();
    }

    /// Start the merge-to-main transfer for a detached window's tabs. Returns
    /// `true` when the window was marked as closing because it had no tabs.
    pub(crate) fn start_merge_to_main_inner(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        label: &str,
    ) -> bool {
        let Some(group) = inner.session.group_for_window(label).cloned() else {
            inner.closing_windows.insert(label.to_string());
            return true;
        };
        if group.kind != GroupKind::Detached {
            return false;
        }
        if group.tabs.is_empty() {
            inner.closing_windows.insert(label.to_string());
            return true;
        }
        if inner
            .session
            .transfers
            .iter()
            .any(|transfer| transfer.source_window == label)
        {
            return false;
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
        let target_mounted = inner
            .session
            .leases
            .iter()
            .any(|lease| lease.window_label == MAIN_WINDOW && lease.group_id == target_group_id);
        let transfer_id = new_id("xfer");
        let tab_ids: Vec<String> = group.tabs.iter().map(|tab| tab.id.clone()).collect();
        inner.session.transfers.push(TransferState {
            id: transfer_id.clone(),
            operation_id: transfer_id.clone(),
            source_window: label.to_string(),
            source_group_id: group.id.clone(),
            target_window: MAIN_WINDOW.into(),
            target_group_id: target_group_id.clone(),
            target_kind: GroupKind::Main,
            tab_ids,
            source_active_id: group.active_tab_id.clone(),
            phase: TransferPhase::Preparing,
            target_mounted,
            target_ready_signal: false,
            created_at: now_ms(),
            created_target_window: false,
            created_target_group,
            close_source_on_commit: true,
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
        false
    }

    /// `Destroyed` handler for browser windows (and the main window).
    pub(crate) fn on_window_destroyed(self: &Arc<Self>, app: &AppHandle, label: &str) {
        let mut inner = self.lock();
        self.handle_window_destroyed(&mut inner, Some(app), label);
        drop(inner);
        self.flush();
    }

    /// Testable core of `Destroyed`: clean up or recover tabs for `label`.
    pub(crate) fn handle_window_destroyed(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        label: &str,
    ) {
        let closing = inner.closing_windows.remove(label);
        let exiting = inner.down || inner.exiting;
        let local = inner.local.clone();
        let download = inner.download.clone();
        let driver = inner.driver.clone();
        // A pending transfer targeting this window rolls back.
        let targeting: Vec<String> = inner
            .session
            .transfers
            .iter()
            .filter(|transfer| transfer.target_window == label)
            .map(|transfer| transfer.id.clone())
            .collect();
        for transfer_id in targeting {
            let reason = if exiting {
                "transfer-aborted"
            } else {
                "transfer-target-closed"
            };
            self.rollback_transfer_locked(inner, app, &transfer_id, reason, None);
        }
        inner.session.leases.retain(|lease| lease.window_label != label);
        let group = inner.session.group_for_window(label).cloned();
        if let Some(group) = group {
            let sourced: Vec<String> = inner
                .session
                .transfers
                .iter()
                .filter(|transfer| transfer.source_window == label)
                .map(|transfer| transfer.id.clone())
                .collect();
            for transfer_id in &sourced {
                self.rollback_transfer_locked(inner, app, transfer_id, "transfer-source-closed", None);
            }
            if exiting || closing {
                inner.session.transfers.retain(|transfer| {
                    transfer.source_window != label && transfer.target_window != label
                });
                inner.session.remove_group(&group.id);
            } else {
                // Unexpected destruction: recover restorable tabs as a pending
                // restore card instead of replaying requests into dead views.
                let (entries, active) =
                    restore_entries_for_tabs(&group.tabs, group.active_tab_id.as_deref());
                inner.session.remove_group(&group.id);
                if let Some(local) = local.as_ref() {
                    let _ = local.close_window(label);
                }
                if let Some(driver) = driver.as_ref() {
                    driver.destroy_window(label);
                }
                if label != MAIN_WINDOW {
                    if let Some(download) = download.as_ref() {
                        let _ = download.transfer_owner(label, MAIN_WINDOW);
                    }
                }
                if !entries.is_empty() {
                    if label == MAIN_WINDOW {
                        let pending = super::checkpoint::PendingData::new(
                            inner.working_generation.saturating_add(1),
                            entries,
                            active,
                        );
                        if let Some(history) = inner.history.as_mut() {
                            let _ = history.save_pending(&pending);
                        }
                        inner.pending = Some(pending);
                    } else {
                        self.recover_tabs(inner, entries, active);
                    }
                }
            }
        } else {
            if let Some(local) = local.as_ref() {
                let _ = local.close_window(label);
            }
            if let Some(driver) = driver.as_ref() {
                driver.destroy_window(label);
            }
            if label != MAIN_WINDOW && !exiting {
                if let Some(download) = download.as_ref() {
                    let _ = download.transfer_owner(label, MAIN_WINDOW);
                }
            }
            inner.session.transfers.retain(|transfer| {
                transfer.target_window != label && transfer.source_window != label
            });
        }
    }
}
