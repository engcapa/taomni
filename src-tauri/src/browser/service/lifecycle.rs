//! Vault lock, proxy change, exit and backup-restore lifecycle hooks.

use super::*;
use tauri::Manager;

impl BrowserService {
    // ── Vault / proxy / lifecycle hooks ────────────────────────────────────

    pub(crate) fn on_vault_locked(&self) {
        let (windows, local, download, route_has_proxy) = {
            let mut inner = self.lock();
            inner.vault_locked = true;
            let windows: Vec<String> = inner
                .session
                .groups
                .iter()
                .map(|group| group.window_label.clone())
                .collect();
            let route_has_proxy = match &inner.route {
                RouteState::Ready(route) => route.proxy.is_some(),
                RouteState::Failed(_) => true,
                RouteState::Unresolved => false,
            };
            (
                windows,
                inner.local.clone(),
                inner.download.clone(),
                route_has_proxy,
            )
        };
        if let Some(app) = self.app_handle() {
            if let Some(driver) = self.lock().driver.clone() {
                for window in &windows {
                    let _ = driver.hide_window_views(window);
                }
            }
            let _ = app;
        }
        // Local previews are bound to grants that may carry proxy credentials;
        // drop every preview and let the user re-open after unlock.
        let invalidated = local.map(|service| service.invalidate_all()).unwrap_or(0);
        if let Some(manager) = download {
            if route_has_proxy {
                let _ = manager.on_network_changed();
            }
        }
        if invalidated > 0 {
            let mut inner = self.lock();
            let mut affected: Vec<String> = Vec::new();
            for group in &mut inner.session.groups {
                for tab in &mut group.tabs {
                    if let Some(local) = tab.local.as_mut() {
                        if local.preview.take().is_some() || !local.needs_open {
                            local.needs_open = true;
                            local.allow_network = false;
                            local.proxy_mode = None;
                            tab.phase = TabPhase::Deferred;
                            affected.push(group.window_label.clone());
                        }
                    }
                }
            }
            affected.sort();
            affected.dedup();
            if !affected.is_empty() {
                inner.session.bump();
                for window in affected {
                    self.push_snapshot(&mut inner, &window);
                }
                self.persist_checkpoint(&mut inner, MAIN_WINDOW);
            }
        }
        self.flush();
    }

    /// Clear the lock state and refresh the route; tries to restore the hidden
    /// views using the latest layouts once the user retries.
    pub(crate) fn on_vault_unlocked(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: &AppHandle,
    ) {
        self.attach_app(app);
        {
            let mut inner = self.lock();
            if !inner.vault_locked {
                return;
            }
            inner.vault_locked = false;
            inner.route = RouteState::Unresolved;
        }
        let _ = self.prepare_route(db, vault);
        self.restore_views_after_unlock();
        self.flush();
    }

    fn restore_views_after_unlock(&self) {
        let (driver, targets) = {
            let inner = self.lock();
            let Some(driver) = inner.driver.clone() else {
                return;
            };
            let mut targets: Vec<(String, BrowserRect, String)> = Vec::new();
            for group in &inner.session.groups {
                let Some(layout) = group.layout.as_ref() else {
                    continue;
                };
                if !layout.visible || layout.rect.is_empty() {
                    continue;
                }
                if inner.session.active_lease_for(&group.window_label).is_none()
                    && group.kind == GroupKind::Detached
                {
                    continue;
                }
                if let Some(active) = group.active_tab() {
                    if active.kind == TabKind::Web && active.view_ready && active.phase != TabPhase::Crashed
                    {
                        targets.push((group.window_label.clone(), layout.rect.clone(), active.id.clone()));
                    }
                }
            }
            (driver, targets)
        };
        for (window, rect, tab_id) in targets {
            let _ = driver.set_window_layout(&window, rect, true);
            let _ = driver.show_tab(&window, &tab_id);
        }
    }

    pub(crate) fn on_app_proxy_changed(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
        app: &AppHandle,
    ) {
        self.attach_app(app);
        if self.lock().down {
            return;
        }
        let prefs = match preferences::read_preferences(db) {
            Ok(prefs) => prefs,
            Err(error) => {
                let mut inner = self.lock();
                inner.route = RouteState::Failed(error);
                self.flush();
                return;
            }
        };
        if prefs.network.mode != "app" {
            return;
        }
        if self.lock().route == RouteState::Unresolved && self.lock().driver.is_none() {
            // Route is resolved lazily on first engine open.
            return;
        }
        let resolved = Self::resolve_route_for_prefs(&prefs, db, vault);
        let driver = self.lock().driver.clone();
        let download = self.lock().download.clone();
        let mut notices: Vec<(String, NoticeDelta)> = Vec::new();
        {
            let mut inner = self.lock();
            match resolved {
                Ok(route) => {
                    if let Some(driver) = driver.as_ref() {
                        match driver.set_proxy(route.clone()) {
                            Ok(()) => inner.route = RouteState::Ready(route),
                            Err(error) => {
                                notices.push((
                                    MAIN_WINDOW.into(),
                                    NoticeDelta {
                                        tab_id: None,
                                        code: "PROXY_FAILED".into(),
                                        detail_id: error.detail_id.clone(),
                                        action: Some("retry".into()),
                                        url: None,
                                    },
                                ));
                                inner.route = RouteState::Failed(error);
                            }
                        }
                    } else {
                        inner.route = RouteState::Ready(route);
                    }
                }
                Err(error) => {
                    notices.push((
                        MAIN_WINDOW.into(),
                        NoticeDelta {
                            tab_id: None,
                            code: "PROXY_FAILED".into(),
                            detail_id: error.detail_id.clone(),
                            action: Some("retry".into()),
                            url: None,
                        },
                    ));
                    inner.route = RouteState::Failed(error);
                }
            }
            let windows: Vec<String> = inner
                .session
                .leases
                .iter()
                .map(|lease| lease.window_label.clone())
                .collect();
            for (_, notice) in &notices {
                for window in &windows {
                    self.push_notice_delta(&mut inner, window, notice.clone());
                }
                if !windows.contains(&MAIN_WINDOW.to_string()) {
                    self.push_notice_delta(&mut inner, MAIN_WINDOW, notice.clone());
                }
            }
        }
        if let Some(manager) = download {
            let _ = manager.on_network_changed();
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

    pub(crate) fn prepare_for_exit(&self, app: &AppHandle) -> Result<(), String> {
        self.attach_app(app);
        let already = {
            let inner = self.lock();
            if inner.down {
                return Ok(());
            }
            inner.exiting
        };
        if already {
            return Ok(());
        }
        {
            let mut inner = self.lock();
            inner.exiting = true;
        }
        let result = self.prepare_exit_inner();
        if result.is_err() {
            let mut inner = self.lock();
            inner.exiting = false;
        }
        result
    }

    fn prepare_exit_inner(&self) -> Result<(), String> {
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
        // 3. Revoke leases/transfer locks; views are destroyed in shutdown.
        {
            let mut inner = self.lock();
            inner.session.invalidate();
        }
        Ok(())
    }

    pub(crate) fn shutdown(&self, app: &AppHandle) {
        self.attach_app(app);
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
            inner.session.groups.clear();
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
    if !data.join("browser").join("private").is_dir() {
        return;
    }
    let paths = ProfilePaths::isolated(data);
    let Ok(mut history) = HistoryStore::open(&paths) else {
        return;
    };
    let _ = history.clear_working();
    let _ = history.clear_pending();
    let _ = history.set_site_clear_pending();
    let _ = history.clear_recently_closed();
}

