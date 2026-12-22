//! Browser window lifecycle: close-request merge-back, system close and
//! unexpected destruction recovery (design §4.2, contract §2/§10.4; R02/R05).
//!
//! A native close request for a detached browser window with a mounted shell
//! lease is held (native close prevented, no merge yet) so the shell's close
//! coordinator can freeze the batch and resolve dirty local documents plus
//! platform leave protection. `close.prepare(kind="window")` attaches to the
//! hold; `close.commit` starts the guarded merge-back; `close.cancel` releases
//! the hold. If the shell never starts preflight (old build/dead renderer) the
//! 1.5 s fallback merges exactly like before. Windows without a mounted lease
//! keep the immediate merge fallback.

use super::close_guard::{
    clear_window_close_hold, hold_window_close, take_expired_window_close_hold, with_guards,
};
use super::model::NoticeDelta;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_transfer::restore_entries_for_tabs;
use super::view_transport::inner_transport;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

impl BrowserService {
    /// `CloseRequested` for a detached browser window: hold for R02 preflight
    /// when a shell lease is mounted, otherwise merge-back as before.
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
        if self.paths.private_browser() {
            let i = self.lock();
            if i.down || i.exiting || i.closing_windows.contains(label) {
                return;
            }
            // Never use the ordinary merge-to-main timer for an unresponsive
            // private renderer. A still-mounted shell gets its close request
            // and reviews resources; a never-mounted, empty shell may close.
            if !self.private_unmounted_empty(&i, label) {
                api.prevent_close();
            }
            return;
        }
        let (has_group, has_lease, involved) = {
            let inner = self.lock();
            if inner.down || inner.exiting || inner.closing_windows.contains(label) {
                return;
            }
            if Self::awaits_handoff(&inner, label) {
                api.prevent_close();
                return;
            }
            let has_group = inner.session.group_for_window(label).is_some();
            let has_lease = inner.session.active_lease_for(label).is_some();
            let involved =
                inner.session.transfers.iter().any(|transfer| {
                    transfer.source_window == label || transfer.target_window == label
                });
            if !has_group && !involved {
                return;
            }
            (has_group, has_lease, involved)
        };
        let _ = (has_group, involved);
        api.prevent_close();
        // Abort any pending transfer involving this window before preflight.
        let pending: Vec<(String, bool)> = {
            let inner = self.lock();
            inner
                .session
                .transfers
                .iter()
                .filter(|transfer| {
                    transfer.source_window == label || transfer.target_window == label
                })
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
        // A transfer rollback may have already marked this created target
        // window for closing (its own CloseWindow job follows).
        {
            let inner = self.lock();
            if inner.down || inner.exiting || inner.closing_windows.contains(label) {
                return;
            }
        }
        if has_lease {
            // Hold for R02 close preflight; the shell's `onCloseRequested`
            // listener calls close.prepare(kind="window") and later commit or
            // cancel. The fallback timer only fires if preflight never starts.
            let inner = self.lock();
            if inner.down || inner.exiting || inner.closing_windows.contains(label) {
                return;
            }
            let _ = hold_window_close(self, label);
            return;
        }
        // No mounted shell: only a proven empty/lossless window may merge
        // without edit decisions; a group with local tabs stays open so a
        // forced destroy still takes the recovery path below.
        {
            let mut inner = self.lock();
            if !self.window_close_timeout_auto_merge_allowed(&inner, label) {
                self.push_notice_delta(
                    &mut inner,
                    label,
                    NoticeDelta {
                        tab_id: None,
                        code: "TIMEOUT".into(),
                        detail_id: Some("close-needs-preflight".into()),
                        action: Some("retry".into()),
                        url: None,
                    },
                );
                self.push_snapshot(&mut inner, label);
                drop(inner);
                self.flush();
                return;
            }
            let _ = self.begin_merge_to_main(&mut inner, Some(app), label, None);
        }
        self.flush();
    }

    /// True when a timed-out window-close hold may merge without asking the
    /// shell: the window is proven empty, or it only holds live-movable web
    /// views (lossless reparenting, no reload and no local edit decisions).
    /// Any local tab may hold unsaved shell edits, so it keeps the window open
    /// and lets the user retry.
    fn window_close_timeout_auto_merge_allowed(
        self: &Arc<Self>,
        inner: &Inner,
        window: &str,
    ) -> bool {
        let Some(group) = inner.session.group_for_window(window) else {
            return true;
        };
        if group.tabs.is_empty() {
            return true;
        }
        if group.tabs.iter().any(|tab| tab.local.is_some()) {
            return false;
        }
        let transport = inner_transport(self, inner);
        transport.live_move() || !transport.engine_present()
    }

    /// Fallback when a held close request never reached close.prepare in time.
    ///
    /// Only proven-empty/lossless windows auto-merge. Windows that may hold
    /// uncommitted edits stay open with a distinct timeout notice so a new
    /// close request can run the full preflight again. Forced destruction of
    /// such a window still goes through the recovery path in `Destroyed`.
    pub(crate) fn expire_window_close_hold_at(self: &Arc<Self>, window: &str, created_at: u64) {
        let mut inner = self.lock();
        if inner.down || inner.exiting || inner.closing_windows.contains(window) {
            return;
        }
        if !take_expired_window_close_hold(self, window, created_at) {
            return;
        }
        if !self.window_close_timeout_auto_merge_allowed(&inner, window) {
            // Distinguish the timeout from a user confirmation: keep the
            // window and its edits intact and allow retry.
            self.push_notice_delta(
                &mut inner,
                window,
                NoticeDelta {
                    tab_id: None,
                    code: "TIMEOUT".into(),
                    detail_id: Some("close-timeout-retry".into()),
                    action: Some("retry".into()),
                    url: None,
                },
            );
            self.push_snapshot(&mut inner, window);
            drop(inner);
            self.flush();
            return;
        }
        let app = self.app_handle();
        let _ = self.begin_merge_to_main(&mut inner, app.as_ref(), window, None);
        drop(inner);
        self.flush();
    }

    /// Start the legacy merge-to-main transfer for a detached window's tabs.
    /// Returns `true` when the window was marked as closing because it had no
    /// tabs/group left.
    pub(crate) fn start_merge_to_main_inner(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        label: &str,
    ) -> bool {
        self.begin_merge_to_main(inner, app, label, None).no_tabs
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
        // A destroyed window during an exit preflight aborts the whole exit
        // batch and releases every participating guard (main keeps its edits
        // and can retry). Forced-destroy recovery below still recovers tabs.
        self.abort_exit_batch_for_window(inner, label, "exit-window-lost");
        // A window destroyed while a close guard/hold is pending must not leave
        // stale guards behind.
        with_guards(self, |store| {
            store.close_guards.retain(|guard| guard.owner != label);
            store.window_holds.retain(|hold| hold.window != label);
        });
        let _ = clear_window_close_hold(self, label);
        let closing = inner.closing_windows.remove(label);
        let exiting = inner.down || inner.exiting;
        // A cached open result targeting this window, or attributed to this
        // caller label (deterministic plugin labels can be reused), must not
        // replay after the window instance is gone.
        inner
            .open_requests
            .retain(|record| record.target_window != label && record.caller != label);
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
        inner
            .session
            .leases
            .retain(|lease| lease.window_label != label);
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
                self.rollback_transfer_locked(
                    inner,
                    app,
                    transfer_id,
                    "transfer-source-closed",
                    None,
                );
            }
            if exiting || closing || self.paths.private_browser() {
                if self.paths.private_browser() {
                    if let Some(local) = local.as_ref() {
                        let _ = local.close_window(label);
                    }
                    if let Some(driver) = driver.as_ref() {
                        driver.destroy_window(label);
                    }
                }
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
            if label != MAIN_WINDOW && !exiting && !self.paths.private_browser() {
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
