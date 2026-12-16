//! Preference/network persistence flows and browser data clearing.
//!
//! Every write re-validates in Core, resolves the new egress route before
//! persisting (complete routes must resolve; incomplete custom proxies may be
//! saved but fail closed at navigation time), then updates the native driver
//! and download manager and emits directed notifications.

use super::model::*;
use super::network::{EgressMode, ResolvedEgress};
use super::paths;
use super::preferences::{self, ClearOptions, PreferencesWriteOutcome};
use super::service::{BrowserService, EmitJob, Inner, RouteState};
use crate::runtime::paths::ProfilePaths;
use rusqlite::Connection;
use std::sync::Arc;
use tauri::AppHandle;

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClearFailure {
    pub scope: String,
    pub error: BrowserError,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClearResult {
    pub cleared: Vec<String>,
    pub failed: Vec<ClearFailure>,
}

/// A custom proxy that is structurally allowed to be saved even though it
/// cannot be resolved yet (the editor can be finished later). Navigation with
/// it fails closed with `PROXY_FAILED`.
fn incomplete_custom(network: &BrowserNetworkPreferences) -> bool {
    network.mode == "custom"
        && (network.custom.host.trim().is_empty()
            || (network.custom.mode == "session" && network.custom.session_id.trim().is_empty()))
}

fn route_json(route: &ResolvedEgress) -> serde_json::Value {
    serde_json::json!({
        "mode": route.mode.as_str(),
        "label": route.label,
        "version": route.version,
        "direct": route.is_direct(),
    })
}

fn route_or_error(route: &RouteState) -> (serde_json::Value, Option<BrowserError>) {
    match route {
        RouteState::Ready(resolved) => (route_json(resolved), None),
        RouteState::Failed(error) => (serde_json::Value::Null, Some(error.clone())),
        RouteState::Unresolved => (
            serde_json::Value::Null,
            Some(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-unset")),
        ),
    }
}

impl BrowserService {
    fn ensure_accepting(&self) -> Result<(), BrowserError> {
        let inner = self.lock();
        Self::ensure_accepting_locked(&inner)
    }

    fn ensure_accepting_locked(inner: &Inner) -> Result<(), BrowserError> {
        if inner.down {
            return Err(BrowserError::unavailable("shutting-down"));
        }
        if inner.exiting {
            return Err(BrowserError::unavailable("exiting"));
        }
        Ok(())
    }

    /// Locked core of the preference write; the caller holds the state lock.
    /// `browser_apply preferences.write` calls this directly so validation,
    /// route resolution, the CAS write and the revision bump are one critical
    /// section.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_preferences_locked(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        expected_revision: u64,
        preferences: &BrowserPreferences,
    ) -> Result<BrowserPreferencesWriteResult, BrowserError> {
        let _ = app;
        Self::ensure_accepting_locked(inner)?;
        preferences::validate_preferences(preferences)?;
        let current = preferences::read_preferences(db)?;
        let browser_changed = current.network != preferences.network;
        let local_changed = current.local_html.network != preferences.local_html.network;
        let egress_changed = browser_changed || local_changed;

        // Resolve the new browser route before saving. A complete route that
        // cannot resolve keeps the last confirmed preferences and fails closed.
        let mut new_route: Option<RouteState> = None;
        if browser_changed {
            match Self::resolve_route_for_prefs(preferences, db, vault) {
                Ok(route) => new_route = Some(RouteState::Ready(route)),
                Err(error) => {
                    if incomplete_custom(&preferences.network) {
                        new_route = Some(RouteState::Failed(error));
                    } else {
                        return Err(error);
                    }
                }
            }
        }

        let driver = inner.driver.clone();
        let download = inner.download.clone();
        let old_route = inner.route.clone();
        // Push the new route to the native engine before committing the row.
        if let Some(state) = new_route.as_ref() {
            if let (Some(driver), RouteState::Ready(route)) = (driver.as_ref(), state) {
                if let Err(error) = driver.set_proxy(route.clone()) {
                    if let RouteState::Ready(old) = old_route {
                        let _ = driver.set_proxy(old);
                    }
                    return Err(error);
                }
            }
        }
        let restore_old = |driver: &Option<Arc<super::driver::Driver>>| {
            if let (Some(driver), RouteState::Ready(old)) = (driver.as_ref(), old_route) {
                let _ = driver.set_proxy(old);
            }
        };
        let outcome = match preferences::write_preferences(db, expected_revision, preferences) {
            Ok(outcome) => outcome,
            Err(error) => {
                restore_old(&driver);
                return Err(error);
            }
        };
        match outcome {
            PreferencesWriteOutcome::Conflict(current) => {
                restore_old(&driver);
                Ok(BrowserPreferencesWriteResult {
                    accepted: false,
                    conflict: true,
                    revision: current.revision,
                    preferences: Some(current),
                })
            }
            PreferencesWriteOutcome::Accepted(saved) => {
                if let Some(state) = new_route {
                    inner.route = state;
                }
                inner.session.bump();
                self.push_snapshots_for_leases(inner);
                if egress_changed {
                    if let Some(manager) = download {
                        let _ = manager.on_network_changed();
                    }
                }
                inner.outbox.push(EmitJob::Preferences {
                    revision: saved.revision,
                });
                Ok(BrowserPreferencesWriteResult {
                    accepted: true,
                    conflict: false,
                    revision: saved.revision,
                    preferences: Some(saved),
                })
            }
        }
    }

    /// Core preference write flow used by the `browser_preferences_write` command.
    pub(crate) fn write_preferences_flow(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        expected_revision: u64,
        preferences: &BrowserPreferences,
    ) -> Result<BrowserPreferencesWriteResult, BrowserError> {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let result = {
            let mut inner = self.lock();
            Self::write_preferences_locked(
                self,
                &mut inner,
                app,
                db,
                vault,
                expected_revision,
                preferences,
            )
        };
        self.flush();
        result
    }

    /// `browser_apply network.read` result while holding the state lock.
    pub(crate) fn network_read_locked(
        inner: &Inner,
        db: &Connection,
    ) -> Result<serde_json::Value, BrowserError> {
        let prefs = preferences::read_preferences(db)?;
        let (route_value, route_error) = route_or_error(&inner.route);
        Ok(serde_json::json!({
            "network": prefs.network,
            "revision": prefs.revision,
            "route": route_value,
            "routeError": route_error,
        }))
    }

    /// `browser_apply network.read` helper (locks the state itself).
    pub(crate) fn network_read_result(
        &self,
        db: &Connection,
    ) -> Result<serde_json::Value, BrowserError> {
        let inner = self.lock();
        Self::network_read_locked(&inner, db)
    }

    /// Locked core of `network.write`.
    pub(crate) fn network_write_locked(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        network: BrowserNetworkPreferences,
    ) -> Result<serde_json::Value, BrowserError> {
        let current = preferences::read_preferences(db)?;
        if current.network == network {
            let (route_value, route_error) = route_or_error(&inner.route);
            return Ok(serde_json::json!({
                "accepted": true,
                "unchanged": true,
                "revision": current.revision,
                "network": current.network,
                "route": route_value,
                "routeError": route_error,
            }));
        }
        let mut next = current.clone();
        next.network = network.clone();
        let result = Self::write_preferences_locked(
            self,
            inner,
            app,
            db,
            vault,
            current.revision,
            &next,
        )?;
        if !result.accepted {
            return Err(BrowserError::new(ErrorCode::StaleOwner, true)
                .detail("preferences-revision"));
        }
        let (route_value, route_error) = route_or_error(&inner.route);
        let saved = result.preferences.unwrap_or(next);
        Ok(serde_json::json!({
            "accepted": true,
            "unchanged": false,
            "revision": saved.revision,
            "sessionRevision": inner.session.revision,
            "network": saved.network,
            "route": route_value,
            "routeError": route_error,
        }))
    }

    /// `browser_apply network.write` flow (locks the state itself).
    pub(crate) fn network_write_flow(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        network: BrowserNetworkPreferences,
    ) -> Result<serde_json::Value, BrowserError> {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let result = {
            let mut inner = self.lock();
            Self::network_write_locked(self, &mut inner, app, db, vault, network)
        };
        self.flush();
        result
    }

    /// Mark site data for a retryable clear. Must be called under the state
    /// lock; the retry marker is written before any destructive work.
    fn mark_site_clear_pending(&self, inner: &mut Inner, pending: bool) {
        inner.site_clear_pending = pending;
        if let Some(history) = inner.history.as_mut() {
            if pending {
                let _ = history.set_site_clear_pending();
            } else {
                let _ = history.clear_site_clear_pending();
            }
        }
    }

    /// Clear the browser site-data store (native engine store + on-disk site
    /// directory) while holding the state lock. `app` is only used to detect
    /// production mode (engine required) versus engine-less unit tests.
    pub(crate) fn clear_site_data_locked(
        &self,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        _db: &Connection,
        _vault: &crate::vault::Vault,
    ) -> Result<(), BrowserError> {
        let _ = app;
        self.mark_site_clear_pending(inner, true);
        let driver = inner.driver.clone();
        let engine_result = match driver {
            Some(driver) => driver.clear_site_data(),
            None if self.app_handle().is_some() => {
                Err(BrowserError::unavailable("engine-unavailable"))
            }
            None => Ok(()),
        };
        let dir_result = remove_site_dirs(&self.paths);
        let error = match (engine_result, dir_result) {
            (Ok(()), Ok(())) => {
                self.mark_site_clear_pending(inner, false);
                return Ok(());
            }
            (Err(engine), Ok(())) => engine,
            (Ok(()), Err(dir)) => dir,
            (Err(engine), Err(_)) => engine,
        };
        tracing::warn!(
            detail = error.detail_id.as_deref().unwrap_or("site-data"),
            "Browser site data clear failed; retained retry marker"
        );
        Err(error)
    }

    /// Retry a previously failed site-data clear (startup/open path).
    pub(crate) fn retry_pending_site_clear(
        self: &Arc<Self>,
        app: &AppHandle,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) {
        if !self.lock().site_clear_pending {
            return;
        }
        let mut inner = self.lock();
        let _ = self.clear_site_data_locked(&mut inner, Some(app), db, vault);
    }

    /// Clear engine for `browser_apply history.clear` and `browser_data_clear`.
    /// Runs while the state lock is held so each scope is a consistent step.
    pub(crate) fn clear_data_locked(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        options: ClearOptions,
        caller_window: &str,
    ) -> ClearResult {
        let mut cleared: Vec<String> = Vec::new();
        let mut failed: Vec<ClearFailure> = Vec::new();
        let mut any_success = false;

        if options.clear_history {
            let result = match inner.history.as_mut() {
                Some(history) => history.clear_history(),
                None => Err(BrowserError::storage("history-unavailable")),
            };
            match result {
                Ok(_) => {
                    cleared.push("history".into());
                    any_success = true;
                }
                Err(error) => failed.push(ClearFailure {
                    scope: "history".into(),
                    error,
                }),
            }
        }
        if options.clear_restore {
            let pending_result = match inner.history.as_mut() {
                Some(history) => history.clear_pending(),
                None => Err(BrowserError::storage("history-unavailable")),
            };
            match pending_result {
                Ok(()) => {
                    inner.pending = None;
                    inner.prompt_dismissed = false;
                    cleared.push("restore".into());
                    any_success = true;
                }
                Err(error) => failed.push(ClearFailure {
                    scope: "restore".into(),
                    error,
                }),
            }
        }
        if options.clear_download_records {
            match inner.download.as_ref() {
                Some(manager) => match manager.clear_records() {
                    Ok(_) => {
                        cleared.push("downloadRecords".into());
                        any_success = true;
                    }
                    Err(error) => failed.push(ClearFailure {
                        scope: "downloadRecords".into(),
                        error,
                    }),
                },
                None => failed.push(ClearFailure {
                    scope: "downloadRecords".into(),
                    error: BrowserError::unavailable("downloads-unavailable"),
                }),
            }
        }
        if options.clear_site_data {
            match self.clear_site_data_locked(inner, app, db, vault) {
                Ok(()) => {
                    cleared.push("siteData".into());
                    any_success = true;
                }
                Err(error) => failed.push(ClearFailure {
                    scope: "siteData".into(),
                    error,
                }),
            }
        }
        if any_success {
            inner.session.bump();
            self.push_snapshots_for_leases(inner);
            self.persist_checkpoint(inner, caller_window);
        }
        ClearResult { cleared, failed }
    }

    /// `browser_data_clear` command / shared clear flow.
    pub(crate) fn clear_data_flow(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        options: ClearOptions,
        caller_window: &str,
    ) -> Result<ClearResult, BrowserError> {
        if let Some(app) = app {
            self.attach_app(app);
        }
        self.ensure_accepting()?;
        self.ensure_started()?;
        if options.clear_download_records {
            let _ = self.ensure_download();
        }
        if options.clear_site_data {
            if let Some(app) = app {
                self.ensure_engine(app, db, vault)?;
            }
        }
        let result = {
            let mut inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.exiting {
                return Err(BrowserError::unavailable("exiting"));
            }
            self.clear_data_locked(&mut inner, app, db, vault, options, caller_window)
        };
        self.flush();
        Ok(result)
    }
}

fn remove_site_dirs(paths: &ProfilePaths) -> Result<(), BrowserError> {
    let root = paths::sites_root(paths);
    match std::fs::symlink_metadata(&root) {
        Ok(metadata) => {
            if crate::plugin::data_contract::is_link(&metadata) || !metadata.is_dir() {
                return Err(BrowserError::storage("site-data"));
            }
            std::fs::remove_dir_all(&root).map_err(|_| BrowserError::storage("site-data"))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(BrowserError::storage("site-data")),
    }
    Ok(())
}

/// True when the selected egress matches the given mode; used by tests.
#[cfg(test)]
pub(crate) fn egress_mode_of(network: &BrowserNetworkPreferences) -> Option<EgressMode> {
    EgressMode::parse(&network.mode).ok()
}
