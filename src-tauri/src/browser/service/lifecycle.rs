//! Vault lock, proxy change, exit and backup-restore lifecycle hooks.
//!
//! This module is the single entry point for network policy changes. Every
//! transition closes the gate first (monotonic version + `Pending`/`Failed`,
//! web tabs failed with a retry target), applies native blocking/pauses
//! outside the state lock, then commits `Ready` only after the driver confirms
//! `set_proxy`. Events are always flushed after releasing the state lock.

use super::*;
use std::sync::Arc;
use tauri::Manager;

/// Notice code/detail helper for a route gate failure.
fn proxy_failed_notice(error: &BrowserError) -> NoticeDelta {
    NoticeDelta {
        tab_id: None,
        code: "PROXY_FAILED".into(),
        detail_id: error.detail_id.clone(),
        action: Some("retry".into()),
        url: None,
    }
}

impl BrowserService {
    // ── Vault / proxy lifecycle hooks ──────────────────────────────────────

    /// Vault lock: hide all pages, terminate credential-dependent (and any
    /// other) background networking, revoke local grants/transports and pause
    /// downloads. Nothing is auto-replayed after unlock; the user retries
    /// explicitly.
    pub(crate) fn on_vault_locked(self: &Arc<Self>) {
        let error = vault_locked_error();
        let tab_error = gate_tab_error(&error);
        let plan = {
            let mut inner = self.lock();
            if inner.down {
                return;
            }
            if inner.vault_locked {
                return;
            }
            inner.vault_locked = true;
            let (_version, mut plan) = self.close_gate_locked(
                &mut inner,
                RouteState::Failed(error),
                &tab_error,
                true,
                true,
            );
            plan.hide_windows = all_session_windows(&inner);
            plan.block_driver = true;
            plan
        };
        let block_result = self.apply_gate_plan(plan);
        if let Err(block_error) = block_result {
            // Lock/network block keeps priority: stay failed, keep every view
            // torn down (apply_gate_plan did that) and report that old egress
            // could not be confirmed stopped.
            let error = block_unconfirmed_error(&block_error);
            let mut inner = self.lock();
            if !inner.down {
                if matches!(inner.route, RouteState::Ready(_)) {
                    inner.route = RouteState::Failed(vault_locked_error());
                    inner.route_applied_version = 0;
                    inner.network_version = inner.network_version.wrapping_add(1).max(1);
                }
                self.push_notice_to_leases(&mut inner, proxy_failed_notice(&error));
            }
        }
        self.flush();
    }

    /// Clear the lock state and re-validate the route for the current policy.
    /// Tabs stay failed with their previous retry target; nothing is reloaded,
    /// shown or replayed until the user explicitly retries (no silent replay,
    /// no direct fallback).
    pub(crate) fn on_vault_unlocked(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: &AppHandle,
    ) {
        self.attach_app(app);
        self.apply_vault_unlocked(db, vault, Some(app));
    }

    /// Testable vault-unlock path (no `AppHandle` required).
    pub(crate) fn apply_vault_unlocked(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: Option<&AppHandle>,
    ) {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let (driver, app_proxy_path) = {
            let mut inner = self.lock();
            if inner.down || !inner.vault_locked {
                return;
            }
            inner.vault_locked = false;
            inner.route = RouteState::Unresolved;
            inner.route_applied_version = 0;
            inner.network_version = inner.network_version.wrapping_add(1).max(1);
            (inner.driver.clone(), Self::app_proxy_path(&inner))
        };
        let resolution = match self.settings(db, preferences::read_preferences) {
            Ok(prefs) => Self::resolve_route_for_prefs(&app_proxy_path, &prefs, db, vault),
            Err(error) => Err(error),
        };
        let result = self.transition_route(driver, resolution);
        if let Err(error) = &result {
            let tab_error = gate_tab_error(error);
            let route_error = {
                let mut inner = self.lock();
                if inner.down {
                    None
                } else {
                    let changed = inner.refresh_gate_failed_tab_errors(&tab_error);
                    if !changed.is_empty() {
                        inner.session.bump();
                        for (tab, window) in &changed {
                            self.push_tab_event(&mut inner, tab, window);
                        }
                    }
                    match &inner.route {
                        RouteState::Failed(route_error) => Some(route_error.clone()),
                        _ => None,
                    }
                }
            };
            if let Some(route_error) = route_error {
                let mut inner = self.lock();
                if !inner.down {
                    self.push_notice_to_leases(&mut inner, proxy_failed_notice(&route_error));
                }
            }
        }
        self.flush();
    }

    /// Application proxy settings changed globally. This is a *policy* change:
    /// if the browser follows the app proxy (`network.mode == "app"`), old
    /// egress is closed immediately and tabs fail with a retry target until a
    /// new route is confirmed by the driver. A dedicated browser route
    /// (`custom` / `none`) is never overwritten by the global setting. Local
    /// HTML keeps its own proxy scope; only active local network previews in
    /// `app` mode are revoked.
    pub(crate) fn on_app_proxy_changed(
        self: &Arc<Self>,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: &AppHandle,
    ) {
        self.apply_app_proxy_changed(db, vault, Some(app));
    }

    /// Testable app-proxy change path (no `AppHandle` required). Never holds
    /// the state lock while resolving, applying the driver, blocking native
    /// views or flushing events (R10).
    pub(crate) fn apply_app_proxy_changed(
        self: &Arc<Self>,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: Option<&AppHandle>,
    ) {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let prefs_result = self.settings(db, preferences::read_preferences);
        let (driver, app_proxy_path, down) = {
            let inner = self.lock();
            (
                inner.driver.clone(),
                Self::app_proxy_path(&inner),
                inner.down,
            )
        };
        if down {
            return;
        }
        let prefs = match prefs_result {
            Ok(prefs) => prefs,
            Err(error) => {
                // R10: do not hold the state lock while flushing. R03: an
                // unreadable preference row could change either egress, so
                // fail closed for browser and active local network.
                let tab_error = gate_tab_error(&error);
                let plan = {
                    let mut inner = self.lock();
                    if inner.down {
                        return;
                    }
                    let revoke_local = inner.has_active_local_network();
                    let (_version, mut plan) = self.close_gate_locked(
                        &mut inner,
                        RouteState::Failed(error.clone()),
                        &tab_error,
                        true,
                        revoke_local,
                    );
                    plan.hide_windows = all_session_windows(&inner);
                    plan.block_driver = true;
                    self.push_notice_to_leases(&mut inner, proxy_failed_notice(&error));
                    plan
                };
                if let Err(block_error) = self.apply_gate_plan(plan) {
                    let block_error = block_unconfirmed_error(&block_error);
                    let mut inner = self.lock();
                    if !inner.down {
                        self.push_notice_to_leases(&mut inner, proxy_failed_notice(&block_error));
                    }
                }
                self.flush();
                return;
            }
        };

        // While the vault is locked the gate is already failed/blocked with
        // the vault-locked error; a global proxy edit must not reopen native
        // egress. Unlock re-checks the current policy explicitly.
        if self.lock().vault_locked {
            return;
        }

        let local_follows_app = prefs.local_html.network.mode == "app";
        if prefs.network.mode != "app" {
            // Dedicated browser route: a global app proxy change must not
            // overwrite it or close its gate. Only local previews that follow
            // the app proxy and currently have network enabled are revoked.
            if local_follows_app {
                let plan = {
                    let mut inner = self.lock();
                    if inner.down || !inner.has_active_local_network() {
                        None
                    } else {
                        let affected = inner.mark_local_previews_revoked();
                        if affected.is_empty() {
                            None
                        } else {
                            inner.session.bump();
                            for window in &affected {
                                self.push_snapshot(&mut inner, window);
                            }
                            self.persist_checkpoint(&mut inner, MAIN_WINDOW);
                            Some(GatePlan {
                                driver: None,
                                transport: None,
                                download: None,
                                local: inner.local.clone(),
                                destroy_tabs: Vec::new(),
                                hide_windows: Vec::new(),
                                block_driver: false,
                                pause_downloads: false,
                                revoke_local: true,
                            })
                        }
                    }
                };
                if let Some(plan) = plan {
                    let _ = self.apply_gate_plan(plan);
                    self.flush();
                }
            }
            return;
        }

        // Global policy change that the browser follows: close old egress
        // immediately (admission + native block + views + downloads + local in
        // app mode) before resolving the new route.
        let provisional = gate_tab_error(&route_changing_error());
        let (version, plan) = {
            let mut inner = self.lock();
            if inner.down {
                return;
            }
            let revoke_local = local_follows_app && inner.has_active_local_network();
            let (version, mut plan) = self.close_gate_locked(
                &mut inner,
                RouteState::Pending,
                &provisional,
                true,
                revoke_local,
            );
            plan.hide_windows = all_session_windows(&inner);
            plan.block_driver = true;
            (version, plan)
        };
        if let Err(block_error) = self.apply_gate_plan(plan) {
            // Block failure keeps the gate closed: never apply the new route
            // on top of unconfirmed old egress. Report the block error and
            // leave every active tab failed with its retry target.
            let error = block_unconfirmed_error(&block_error);
            let tab_error = gate_tab_error(&error);
            {
                let mut inner = self.lock();
                if !inner.down && inner.network_version == version {
                    inner.route = RouteState::Failed(error.clone());
                    inner.route_applied_version = 0;
                    let changed = inner.refresh_gate_failed_tab_errors(&tab_error);
                    if !changed.is_empty() {
                        inner.session.bump();
                        for (tab, window) in &changed {
                            self.push_tab_event(&mut inner, tab, window);
                        }
                    }
                    self.push_notice_to_leases(&mut inner, proxy_failed_notice(&error));
                }
            }
            self.flush();
            return;
        }

        let resolution = Self::resolve_route_for_prefs(&app_proxy_path, &prefs, db, vault);
        let outcome = match resolution {
            Ok(route) => self
                .apply_route_to_driver(driver.as_ref(), &route)
                .map(|()| route),
            Err(error) => Err(error),
        };
        let stale = {
            let mut inner = self.lock();
            if inner.down || inner.network_version != version {
                true
            } else {
                match outcome {
                    Ok(route) => {
                        inner.route = RouteState::Ready(route);
                        inner.route_applied_version = version;
                        let changed = inner.refresh_gate_failed_tab_errors(&route_changed_error());
                        if !changed.is_empty() {
                            inner.session.bump();
                            for (tab, window) in &changed {
                                self.push_tab_event(&mut inner, tab, window);
                            }
                        }
                        false
                    }
                    Err(error) => {
                        let tab_error = gate_tab_error(&error);
                        inner.route = RouteState::Failed(error.clone());
                        inner.route_applied_version = 0;
                        let changed = inner.refresh_gate_failed_tab_errors(&tab_error);
                        if !changed.is_empty() {
                            inner.session.bump();
                            for (tab, window) in &changed {
                                self.push_tab_event(&mut inner, tab, window);
                            }
                        }
                        self.push_notice_to_leases(&mut inner, proxy_failed_notice(&error));
                        false
                    }
                }
            }
        };
        if stale {
            // A newer lock/failure/route superseded this attempt: never let a
            // stale success open the driver; align native state and tab errors
            // with the winning state without overwriting it.
            self.reconcile_driver(driver.as_ref());
            let mut inner = self.lock();
            if !inner.down {
                let (tab_error, notice) = if inner.vault_locked {
                    (Some(vault_locked_error()), None)
                } else {
                    match &inner.route {
                        RouteState::Ready(_) => (Some(route_changed_error()), None),
                        RouteState::Failed(error) => {
                            (Some(gate_tab_error(error)), Some(error.clone()))
                        }
                        _ => (Some(gate_tab_error(&route_changing_error())), None),
                    }
                };
                if let Some(error) = tab_error {
                    let changed = inner.refresh_gate_failed_tab_errors(&error);
                    if !changed.is_empty() {
                        inner.session.bump();
                        for (tab, window) in &changed {
                            self.push_tab_event(&mut inner, tab, window);
                        }
                    }
                }
                if let Some(error) = notice {
                    self.push_notice_to_leases(&mut inner, proxy_failed_notice(&error));
                }
            }
        }
        self.flush();
    }

    // ── Exit lifecycle ─────────────────────────────────────────────────────

    /// Unit-test hook: run the exit preparation without a Tauri `AppHandle`.
    #[cfg(test)]
    pub(crate) fn prepare_exit_for_tests(&self) -> Result<(), String> {
        let already = self.lock().exiting;
        if already {
            return Ok(());
        }
        self.lock().exiting = true;
        let result = self.prepare_exit_inner();
        if result.is_err() {
            self.lock().exiting = false;
        }
        result
    }

    pub(crate) fn resume_after_refused_exit(&self) {
        let mut inner = self.lock();
        if !inner.down {
            inner.exiting = false;
        }
    }

    pub(crate) fn prepare_for_exit(
        &self,
        app: &AppHandle,
        operation: Option<&str>,
    ) -> Result<(), String> {
        self.attach_app(app);
        {
            let mut inner = self.lock();
            if inner.down || inner.exiting {
                return Ok(());
            }
            if let Some(id) = operation {
                let state = inner.exit_finalize.as_ref().ok_or("browser-exit-stale")?;
                if state.phase != ExitFinalizePhase::Checking
                    || state.operation_id != id
                    || !state.pending.is_empty()
                    || state.leases != Self::exit_leases(&inner)
                    || state.revision != inner.session.revision
                {
                    return Err("browser-exit-stale".into());
                }
            }
            inner.exiting = true;
        }
        let result = self.prepare_exit_inner();
        if result.is_err() {
            let mut inner = self.lock();
            inner.exiting = false;
        }
        result
    }

    pub(super) fn prepare_exit_inner(&self) -> Result<(), String> {
        // 1. Pause active downloads and flush their encrypted log first.
        let download = self.lock().download.clone();
        if let Some(manager) = download {
            if let Err(error) = manager.prepare_exit() {
                // A missing/corrupt local key must never block exiting or write
                // the task log in clear: sensitive persistence degrades to a
                // warning while the exit checkpoint records the degraded reason.
                let key_problem = matches!(
                    error.detail_id.as_deref(),
                    Some("key-unavailable") | Some("key-permissions")
                );
                if key_problem {
                    tracing::warn!(
                        detail = error.detail_id.as_deref().unwrap_or("key-unavailable"),
                        "Browser download log not persisted; local key unavailable"
                    );
                } else {
                    return Err(format!(
                        "浏览器下载任务未能安全暂停({})，请重试退出",
                        error.detail_id.as_deref().unwrap_or("storage")
                    ));
                }
            }
        }
        // 2. Freeze a final clean-exit checkpoint generation.
        self.ensure_started().map_err(|error| {
            format!(
                "浏览器会话未能保存({})，请重试退出",
                error.detail_id.as_deref().unwrap_or("storage")
            )
        })?;
        let outcome = {
            let mut inner = self.lock();
            let save = self.save_working(&mut inner, true);
            match save {
                Ok(outcome) => outcome,
                Err(error) => {
                    return Err(format!(
                        "浏览器会话未能保存({})，请重试退出",
                        error.detail_id.as_deref().unwrap_or("storage")
                    ));
                }
            }
        };
        if let SaveWorkingOutcome::Degraded { reason } = outcome {
            tracing::warn!(%reason, "Browser checkpoint saved degraded; sensitive fields were not persisted");
        }
        // Keep leases until shutdown. A plugin teardown may still refuse exit.
        Ok(())
    }

    pub(crate) fn shutdown(&self, app: &AppHandle) {
        self.attach_app(app);
        self.retire_service()
    }

    pub(super) fn retire_service(&self) {
        let (already, driver, download, local, window_labels, tab_ids) = {
            let mut inner = self.lock();
            if inner.down {
                return;
            }
            inner.down = true;
            inner.exiting = true;
            let mut window_labels: Vec<String> = inner
                .session
                .groups
                .iter()
                .map(|group| group.window_label.clone())
                .collect();
            window_labels.sort();
            window_labels.dedup();
            let mut tab_ids: Vec<String> = Vec::new();
            for group in &inner.session.groups {
                for tab in &group.tabs {
                    tab_ids.push(tab.id.clone());
                }
            }
            inner.session.invalidate();
            inner.identity.clear_bindings();
            inner.session.groups.clear();
            inner.open_requests.clear();
            inner.session.open_queue.clear();
            inner.event_sender = None;
            (
                false,
                inner.driver.clone(),
                inner.download.clone(),
                inner.local.clone(),
                window_labels,
                tab_ids,
            )
        };
        let _ = already;
        if let Some(driver) = driver {
            // Stop all native egress before tearing windows/views down so no
            // background request survives into process exit.
            let _ = driver.block_network();
            for window in &window_labels {
                driver.destroy_window(window);
            }
            for tab_id in &tab_ids {
                driver.destroy_view(tab_id);
            }
        }
        if let Some(local) = local {
            let _ = local.invalidate_all();
        }
        if let Some(manager) = download {
            manager.shutdown();
        }
        {
            let mut inner = self.lock();
            inner.driver = None;
            inner.download = None;
            inner.local = None;
            inner.history = None;
            inner.session.groups.clear();
        }
    }
}

pub(crate) fn on_profile_restored(data: &std::path::Path) {
    let base = ProfilePaths::isolated(data);
    use crate::browser::identity::{directory::StoredDirectory, storage};
    let Ok(Some(directory)) = storage::read_directory_file::<StoredDirectory>(&base) else {
        return;
    };
    for item in directory.identities {
        let Ok(id) = storage::safe_identity_id(&item.id) else {
            continue;
        };
        let root = storage::identities_root(&base).join(id);
        if !crate::browser::paths::ensure_beneath(data, &root.join("private"), false)
            .unwrap_or(false)
        {
            continue;
        }
        let mut scoped = base.clone();
        scoped.browser_partition = Some(root);
        if !crate::browser::paths::browsing_db_path(&scoped).is_file() {
            continue;
        }
        let Ok(mut history) = HistoryStore::open_existing(&scoped) else {
            continue;
        };
        let _ = history.clear_working();
        let _ = history.clear_pending();
        let _ = history.set_site_clear_pending();
        let _ = history.clear_recently_closed();
    }
}
