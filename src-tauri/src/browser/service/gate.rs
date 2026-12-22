//! Fail-closed browser network gate, monotonic route versioning and unified
//! admission.
//!
//! Every network state change follows the same flow: bump the monotonic gate
//! version, mark the route `Pending`/`Failed` (never admitting traffic), stop
//! or block native egress and pause downloads/local transports, then mark
//! `Ready` only after the driver confirms `set_proxy` for the same version.
//! Stale async callbacks are rejected and can never overwrite a newer failure,
//! lock or route.

use super::*;
use crate::browser::view_transport::{ViewTransport, inner_transport};

/// Vault lock admission error (also used as the route state while locked).
pub(crate) fn vault_locked_error() -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, true).detail("vault-locked")
}

/// Tab-visible error for a gate that is closing/switching routes. Tabs keep a
/// retry target (`pending_url`) and a retryable error either way.
pub(crate) fn gate_tab_error(error: &BrowserError) -> BrowserError {
    if matches!(error.code, ErrorCode::ProxyFailed | ErrorCode::PolicyDenied) {
        let mut mapped = error.clone();
        mapped.retryable = true;
        mapped
    } else {
        BrowserError::new(ErrorCode::ProxyFailed, true)
            .detail(error.detail_id.clone().unwrap_or_else(|| "route".into()))
    }
}

pub(crate) fn route_changing_error() -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-changing")
}

pub(crate) fn route_changed_error() -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-changed")
}

/// Notice shown when the native block could not confirm old egress stopped.
pub(crate) fn block_unconfirmed_error(error: &BrowserError) -> BrowserError {
    BrowserError::new(ErrorCode::ProxyFailed, true)
        .detail(error.detail_id.as_deref().unwrap_or("network-block"))
}

/// Every window currently owning browser tabs (used to cover pages on lock or
/// a policy change before the native views are torn down).
pub(crate) fn all_session_windows(inner: &Inner) -> Vec<String> {
    let mut windows: Vec<String> = inner
        .session
        .groups
        .iter()
        .map(|group| group.window_label.clone())
        .collect();
    windows.sort();
    windows.dedup();
    windows
}

/// Native work collected under the state lock and executed after releasing it
/// (or inline when the caller already owns a larger action critical section).
pub(crate) struct GatePlan {
    pub driver: Option<Arc<Driver>>,
    /// View operations go through the transport seam (native driver in
    /// production, observable mock in tests) so S04 rebuild/leave paths can be
    /// asserted without WebKit.
    pub transport: Option<Arc<dyn ViewTransport>>,
    pub download: Option<Arc<DownloadManager>>,
    pub local: Option<Arc<LocalService>>,
    pub destroy_tabs: Vec<String>,
    pub hide_windows: Vec<String>,
    pub block_driver: bool,
    pub pause_downloads: bool,
    pub revoke_local: bool,
}

impl BrowserService {
    /// Resolve a browser route for the given preferences using the supplied
    /// application proxy config path (production passes
    /// `proxy::default_app_proxy_path()`, tests override it).
    pub(crate) fn resolve_route_for_prefs(
        app_proxy_path: &std::path::Path,
        prefs: &BrowserPreferences,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) -> Result<ResolvedEgress, BrowserError> {
        let mode = EgressMode::parse(&prefs.network.mode)?;
        resolve_egress(
            mode,
            &prefs.network.custom,
            app_proxy_path,
            Some(db),
            Some(vault),
        )
    }

    /// Resolve the local-HTML egress route from preferences using the same
    /// app-proxy config path override as browser routes. Local HTML keeps its
    /// own proxy scope (`localHtml.network`), separate from the browser route.
    pub(crate) fn resolve_local_route(
        &self,
        inner: &Inner,
        prefs: &BrowserPreferences,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) -> Result<ResolvedEgress, BrowserError> {
        let mode = EgressMode::parse(&prefs.local_html.network.mode)?;
        let app_proxy_path = Self::app_proxy_path(inner);
        resolve_egress(
            mode,
            &prefs.local_html.network.custom,
            &app_proxy_path,
            Some(db),
            Some(vault),
        )
    }

    /// Application proxy config path for this service (test override or the
    /// default user config path).
    pub(crate) fn app_proxy_path(inner: &Inner) -> PathBuf {
        inner
            .app_proxy_path
            .clone()
            .unwrap_or_else(crate::proxy::default_app_proxy_path)
    }

    /// Push a route to the native driver (or treat it as confirmed when no
    /// native driver exists yet in unit tests). Test-only fault injection is
    /// observed here so failure paths never touch real WebKit.
    pub(crate) fn apply_route_to_driver(
        &self,
        driver: Option<&Arc<Driver>>,
        route: &ResolvedEgress,
    ) -> Result<(), BrowserError> {
        #[cfg(test)]
        {
            let mut control = self.test.lock().unwrap_or_else(|e| e.into_inner());
            control.apply_calls.push(route.version.clone());
            if let Some(error) = control.proxy_apply_failures.pop_front() {
                return Err(error);
            }
        }
        match driver {
            Some(driver) => driver.set_proxy(route.clone()),
            None => Ok(()),
        }
    }

    /// Fail-closed native block used on gate close. Returns the driver error
    /// when the native block could not be confirmed; callers still keep the
    /// gate closed and destroy views.
    pub(crate) fn block_driver(&self, driver: Option<&Arc<Driver>>) -> Result<(), BrowserError> {
        #[cfg(test)]
        {
            let mut control = self.test.lock().unwrap_or_else(|e| e.into_inner());
            control.block_calls = control.block_calls.saturating_add(1);
            if let Some(error) = control.block_error.clone() {
                return Err(error);
            }
        }
        match driver {
            Some(driver) => driver.block_network(),
            None => Ok(()),
        }
    }

    /// Clear the native profile site store (WebKit cookies/storage/caches and
    /// the isolated site directory). Test-only fault injection is observed here.
    pub(crate) fn clear_driver_site_data(&self, driver: &Arc<Driver>) -> Result<(), BrowserError> {
        #[cfg(test)]
        {
            let mut control = self.test.lock().unwrap_or_else(|e| e.into_inner());
            control.clear_site_calls = control.clear_site_calls.saturating_add(1);
            if let Some(error) = control.clear_site_error.clone() {
                return Err(error);
            }
        }
        driver.clear_site_data()
    }

    /// Execute the native side of a closed gate (block network, tear down
    /// views, hide windows, revoke local transports, pause downloads). Does not
    /// take the state lock; callers release it first unless already inside a
    /// larger action critical section.
    ///
    /// Returns the native block result. A failed block never reopens the gate:
    /// views are still destroyed below, callers keep the route `Failed` and
    /// surface the block error so the user knows old egress could not be
    /// confirmed stopped (S04.2).
    pub(crate) fn apply_gate_plan(&self, plan: GatePlan) -> Result<(), BrowserError> {
        let driver = plan.driver.clone();
        let block_result = if plan.block_driver {
            match self.block_driver(driver.as_ref()) {
                Ok(()) => Ok(()),
                Err(error) => {
                    tracing::warn!(
                        detail = error.detail_id.as_deref().unwrap_or("route-block"),
                        "Browser network block could not be confirmed by the native driver"
                    );
                    Err(error)
                }
            }
        } else {
            Ok(())
        };
        if let Some(transport) = plan.transport.as_ref() {
            for tab in &plan.destroy_tabs {
                #[cfg(test)]
                {
                    let mut control = self.test.lock().unwrap_or_else(|e| e.into_inner());
                    control.destroy_calls.push(tab.clone());
                }
                transport.destroy_view(tab);
            }
            for window in &plan.hide_windows {
                let _ = transport.hide_window_views(window);
            }
        } else if let Some(driver) = driver.as_ref() {
            for tab in &plan.destroy_tabs {
                #[cfg(test)]
                {
                    let mut control = self.test.lock().unwrap_or_else(|e| e.into_inner());
                    control.destroy_calls.push(tab.clone());
                }
                driver.destroy_view(tab);
            }
            for window in &plan.hide_windows {
                let _ = driver.hide_window_views(window);
            }
        }
        if plan.revoke_local {
            if let Some(local) = &plan.local {
                let _ = local.invalidate_all();
            }
        }
        if plan.pause_downloads {
            if let Some(download) = &plan.download {
                let _ = download.on_network_changed();
            }
        }
        block_result
    }

    /// Begin a route apply attempt: bump the monotonic gate version and mark
    /// the route `Pending` so nothing is admitted until a commit for this exact
    /// version confirms the driver state.
    pub(crate) fn begin_route_apply_locked(&self, inner: &mut Inner) -> u64 {
        inner.network_version = inner.network_version.wrapping_add(1).max(1);
        inner.route = RouteState::Pending;
        inner.route_applied_version = 0;
        inner.network_version
    }

    /// Commit a route apply outcome for `version`. A stale version never
    /// overwrites a newer failure, lock or route; the current admission state
    /// is returned instead.
    pub(crate) fn commit_route_apply_locked(
        &self,
        inner: &mut Inner,
        version: u64,
        outcome: Result<ResolvedEgress, BrowserError>,
    ) -> Result<ResolvedEgress, BrowserError> {
        if inner.network_version != version {
            return inner.admit_network();
        }
        match outcome {
            Ok(route) => {
                inner.route = RouteState::Ready(route.clone());
                inner.route_applied_version = version;
                Ok(route)
            }
            Err(error) => {
                inner.route = RouteState::Failed(error.clone());
                inner.route_applied_version = 0;
                Err(error)
            }
        }
    }

    /// Re-align the native driver with the current committed state after a
    /// stale apply result: re-assert a newer Ready route or block when the
    /// gate is closed.
    pub(crate) fn reconcile_driver(&self, driver: Option<&Arc<Driver>>) {
        let ready = {
            let inner = self.lock();
            match &inner.route {
                RouteState::Ready(route)
                    if inner.route_applied_version == inner.network_version
                        && !inner.vault_locked =>
                {
                    Some(route.clone())
                }
                _ => None,
            }
        };
        match ready {
            Some(route) => {
                let _ = self.apply_route_to_driver(driver, &route);
            }
            None => {
                let _ = self.block_driver(driver);
            }
        }
    }

    /// Versioned route transition used by lazy resolution and vault unlock
    /// re-validation. Closes admissions (`Pending`), applies the resolved route
    /// to the driver, and commits only for the same gate version. A failure or
    /// stale success always leaves the native side fail-closed.
    pub(crate) fn transition_route(
        &self,
        driver: Option<Arc<Driver>>,
        resolution: Result<ResolvedEgress, BrowserError>,
    ) -> Result<ResolvedEgress, BrowserError> {
        let version = {
            let mut inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.exiting {
                return Err(BrowserError::unavailable("exiting"));
            }
            if inner.vault_locked {
                return Err(vault_locked_error());
            }
            self.begin_route_apply_locked(&mut inner)
        };
        let outcome = match resolution {
            Ok(route) => self
                .apply_route_to_driver(driver.as_ref(), &route)
                .map(|()| route),
            Err(error) => Err(error),
        };
        let failed = outcome.is_err();
        let (committed, stale) = {
            let mut inner = self.lock();
            if inner.network_version == version {
                let result = match outcome {
                    Ok(route) => {
                        inner.route = RouteState::Ready(route.clone());
                        inner.route_applied_version = version;
                        Ok(route)
                    }
                    Err(error) => {
                        inner.route = RouteState::Failed(error.clone());
                        inner.route_applied_version = 0;
                        Err(error)
                    }
                };
                (result, false)
            } else {
                (inner.admit_network(), true)
            }
        };
        if stale {
            self.reconcile_driver(driver.as_ref());
        } else if failed {
            let _ = self.block_driver(driver.as_ref());
        }
        committed
    }

    /// Ensure the route is resolved and confirmed by the driver. Returns the
    /// active route or the recorded failure; a route that previously failed is
    /// only retried through an explicit policy change/unlock/retry hook, never
    /// silently from a background path.
    pub(crate) fn prepare_route(
        &self,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) -> Result<ResolvedEgress, BrowserError> {
        let (driver, app_proxy_path) = {
            let inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.exiting {
                return Err(BrowserError::unavailable("exiting"));
            }
            if inner.vault_locked {
                return Err(vault_locked_error());
            }
            match &inner.route {
                RouteState::Ready(route)
                    if inner.route_applied_version == inner.network_version =>
                {
                    return Ok(route.clone());
                }
                RouteState::Ready(_) => {}
                RouteState::Failed(error) => return Err(error.clone()),
                RouteState::Pending => {
                    return Err(
                        BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-pending")
                    );
                }
                RouteState::Unresolved => {}
            }
            (driver_slot(&inner), Self::app_proxy_path(&inner))
        };
        let resolution = match self.settings(db, preferences::read_preferences) {
            Ok(prefs) => Self::resolve_route_for_prefs(&app_proxy_path, &prefs, db, vault),
            Err(error) => Err(error),
        };
        self.transition_route(driver, resolution)
    }

    /// Close the gate for a decided policy/lock failure under the state lock:
    /// bump the monotonic gate version, store the blocked route state, fail
    /// every non-blank web tab with a retry target preserved, and return
    /// `(version, plan)` for the native work to run after releasing the lock.
    pub(crate) fn close_gate_locked(
        self: &Arc<Self>,
        inner: &mut Inner,
        state: RouteState,
        tab_error: &BrowserError,
        pause_downloads: bool,
        revoke_local: bool,
    ) -> (u64, GatePlan) {
        inner.network_version = inner.network_version.wrapping_add(1).max(1);
        let version = inner.network_version;
        inner.route = state;
        inner.route_applied_version = 0;
        let (destroy_tabs, windows) = inner.mark_web_tabs_failed_for_gate(tab_error);
        let affected_local = if revoke_local {
            inner.mark_local_previews_revoked()
        } else {
            Vec::new()
        };
        if !destroy_tabs.is_empty() || !affected_local.is_empty() {
            inner.session.bump();
        }
        for tab in &destroy_tabs {
            self.push_tab_event(inner, tab, "");
        }
        for window in &windows {
            self.push_snapshot(inner, window);
        }
        for window in &affected_local {
            self.push_snapshot(inner, window);
        }
        if !windows.is_empty() || !affected_local.is_empty() {
            self.persist_checkpoint(inner, MAIN_WINDOW);
        }
        let plan = GatePlan {
            driver: inner.driver.clone(),
            transport: Some(inner_transport(self, inner)),
            download: inner.download.clone(),
            local: inner.local.clone(),
            destroy_tabs,
            hide_windows: Vec::new(),
            block_driver: true,
            pause_downloads,
            revoke_local,
        };
        (version, plan)
    }

    /// Push a notice to every window holding a lease, falling back to the main
    /// window when the main window is not leased (never-opened case).
    pub(crate) fn push_notice_to_leases(&self, inner: &mut Inner, notice: NoticeDelta) {
        let mut windows: Vec<String> = inner
            .session
            .leases
            .iter()
            .map(|lease| lease.window_label.clone())
            .collect();
        windows.sort();
        windows.dedup();
        for window in &windows {
            self.push_notice_delta(inner, window, notice.clone());
        }
        if !windows.iter().any(|window| window == MAIN_WINDOW) {
            self.push_notice_delta(inner, MAIN_WINDOW, notice);
        }
    }
}

fn driver_slot(inner: &Inner) -> Option<Arc<Driver>> {
    inner.driver.clone()
}

impl Inner {
    /// Authoritative fail-closed network admission used by navigation,
    /// pending/restored/scheduled loads, downloads and local HTML network.
    ///
    /// - Vault locked -> `POLICY_DENIED` retryable `vault-locked`
    /// - `Ready` only when its driver-confirmed network version is current
    /// - `Pending` -> `PROXY_FAILED` retryable `route-pending`
    /// - `Failed` -> recorded route error
    /// - `Unresolved` -> `PROXY_FAILED` retryable `route-unset`
    pub(crate) fn admit_network(&self) -> Result<ResolvedEgress, BrowserError> {
        if self.vault_locked {
            return Err(vault_locked_error());
        }
        match &self.route {
            RouteState::Ready(route) if self.route_applied_version == self.network_version => {
                Ok(route.clone())
            }
            RouteState::Ready(_) => {
                Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-stale"))
            }
            RouteState::Pending => {
                Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-pending"))
            }
            RouteState::Failed(error) => Err(error.clone()),
            RouteState::Unresolved => {
                Err(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-unset"))
            }
        }
    }

    /// True when a native page load may be scheduled right now: driver
    /// attached, not exiting/down, vault unlocked, and the gate admits the
    /// current route. Callers still check the Tauri app handle.
    pub(crate) fn engine_ready(&self) -> bool {
        !self.down
            && !self.exiting
            && !self.vault_locked
            && self.driver.is_some()
            && self.admit_network().is_ok()
    }

    /// True when at least one local HTML preview currently has network access
    /// (so a global app-proxy change must revoke its transport).
    pub(crate) fn has_active_local_network(&self) -> bool {
        self.session.groups.iter().any(|group| {
            group.tabs.iter().any(|tab| {
                tab.kind == TabKind::Local
                    && tab
                        .local
                        .as_ref()
                        .is_some_and(|local| local.allow_network && local.preview.is_some())
            })
        })
    }

    /// Mark every non-blank web tab failed on a closed gate while preserving a
    /// retry target (`pending_url` = in-flight target or last committed URL)
    /// and dropping `view_ready` so the native view is torn down. Deferred
    /// restored tabs keep their phase and pending target and are never loaded
    /// early (S04). Returns the tab ids whose views must be destroyed and the
    /// affected window labels.
    pub(crate) fn mark_web_tabs_failed_for_gate(
        &mut self,
        error: &BrowserError,
    ) -> (Vec<String>, Vec<String>) {
        let mut tabs = Vec::new();
        let mut windows = Vec::new();
        for group in &mut self.session.groups {
            let mut group_changed = false;
            for tab in &mut group.tabs {
                if tab.kind != TabKind::Web
                    || matches!(tab.phase, TabPhase::Blank | TabPhase::Deferred)
                {
                    continue;
                }
                let target = match tab.pending_url.clone() {
                    Some(pending) => Some(pending),
                    None => tab.committed_url.clone().map(|committed| {
                        // The retry target becomes the committed URL; carry its
                        // original method so replay gating stays accurate.
                        tab.nav_method = tab.committed_method.clone();
                        tab.nav_method_known = tab.committed_method_known;
                        committed
                    }),
                };
                if target.is_none() && !tab.view_ready {
                    continue;
                }
                if let Some(url) = target {
                    tab.pending_url = Some(url);
                }
                tab.phase = TabPhase::Failed;
                tab.error = Some(error.clone());
                tab.view_ready = false;
                tabs.push(tab.id.clone());
                group_changed = true;
            }
            if group_changed {
                windows.push(group.window_label.clone());
            }
        }
        windows.sort();
        windows.dedup();
        (tabs, windows)
    }

    /// Update the error shown on web tabs previously failed by a gate close
    /// (e.g. provisional `route-changing` -> actual proxy error, or
    /// `route-changed` after a confirmed switch). Local tabs and non-failed
    /// tabs are untouched. Returns `(tab_id, window_label)` pairs to emit.
    pub(crate) fn refresh_gate_failed_tab_errors(
        &mut self,
        error: &BrowserError,
    ) -> Vec<(String, String)> {
        let mut changed = Vec::new();
        for group in &mut self.session.groups {
            for tab in &mut group.tabs {
                if tab.kind != TabKind::Web || tab.phase != TabPhase::Failed {
                    continue;
                }
                let same = tab.error.as_ref().is_some_and(|existing| {
                    existing.code == error.code && existing.detail_id == error.detail_id
                });
                if same {
                    continue;
                }
                tab.error = Some(error.clone());
                changed.push((tab.id.clone(), group.window_label.clone()));
            }
        }
        changed
    }

    /// Revoke every local preview because its grant/transport may carry proxy
    /// credentials or old egress; tabs become deferred with `needs_open` so
    /// the user reopens the file explicitly (no unsaved shell document is
    /// touched; this matches the vault-lock behavior). Returns affected
    /// window labels (for snapshots).
    pub(crate) fn mark_local_previews_revoked(&mut self) -> Vec<String> {
        let mut affected: Vec<String> = Vec::new();
        for group in &mut self.session.groups {
            for tab in &mut group.tabs {
                if tab.kind != TabKind::Local {
                    continue;
                }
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
        affected
    }
}
