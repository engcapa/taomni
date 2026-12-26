//! Preference/network persistence flows and browser data clearing.
//!
//! Every write re-validates in Core, resolves the new egress route before
//! persisting (complete routes must resolve; incomplete custom proxies may be
//! saved but fail closed at navigation time), then updates the native driver
//! and download manager and emits directed notifications.

use super::model::*;
use super::network::ResolvedEgress;
use super::paths;
use super::preferences::{self, ClearOptions};
pub(crate) use super::service::PreferencesConfirmation;
use super::service::{BrowserService, Inner, RouteState};
use super::session::MAIN_WINDOW;
use crate::proxy::editor::{Area, runtime::readonly_network};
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
        RouteState::Pending => (
            serde_json::Value::Null,
            Some(BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-pending")),
        ),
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

    pub(crate) fn ensure_accepting_locked(inner: &Inner) -> Result<(), BrowserError> {
        if inner.down {
            return Err(BrowserError::unavailable("shutting-down"));
        }
        if inner.exiting {
            return Err(BrowserError::unavailable("exiting"));
        }
        Ok(())
    }
}

impl BrowserService {
    /// Core preference write flow used by the `browser_preferences_write` command.
    pub(crate) fn write_preferences_flow(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        expected_revision: u64,
        preferences: &BrowserPreferences,
    ) -> Result<BrowserPreferencesWriteResult, BrowserError> {
        self.write_preferences_flow_confirmed(
            app,
            db,
            vault,
            expected_revision,
            preferences,
            &PreferencesConfirmation::default(),
        )
    }

    /// Preference write flow with optional shell leave confirmation echoed from
    /// a prior `leaveRequired` response.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_preferences_flow_confirmed(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        expected_revision: u64,
        preferences: &BrowserPreferences,
        confirmation: &PreferencesConfirmation,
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
                confirmation,
            )
        };
        self.flush();
        result
    }

    /// `browser_apply network.read` result while holding the state lock.
    pub(crate) fn network_read_locked(
        &self,
        inner: &Inner,
        db: &Connection,
    ) -> Result<serde_json::Value, BrowserError> {
        let prefs = self.settings(db, preferences::read_preferences)?;
        let (route_value, route_error) = route_or_error(&inner.route);
        Ok(serde_json::json!({
            "network": readonly_network(&prefs.network,Area::Web),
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
        self.network_read_locked(&inner, db)
    }

    /// Locked core of `network.write`.
    pub(crate) fn network_write_locked(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        network: BrowserNetworkPreferences,
        confirmation: &PreferencesConfirmation,
    ) -> Result<serde_json::Value, BrowserError> {
        let current = self.settings(db, preferences::read_preferences)?;
        if current.network == network {
            let (route_value, route_error) = route_or_error(&inner.route);
            return Ok(serde_json::json!({
                "accepted": true,
                "unchanged": true,
                "revision": current.revision,
                "network": readonly_network(&current.network,Area::Web),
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
            confirmation,
        )?;
        let (route_value, route_error) = route_or_error(&inner.route);
        if let Some(leave_required) = result.leave_required.clone() {
            return Ok(serde_json::json!({
                "accepted": false,
                "conflict": false,
                "leaveRequired": leave_required,
                "revision": current.revision,
                "network": readonly_network(&current.network,Area::Web),
                "route": route_value,
                "routeError": route_error,
            }));
        }
        if !result.accepted {
            return Err(
                BrowserError::new(ErrorCode::StaleOwner, true).detail("preferences-revision")
            );
        }
        let saved = result.preferences.unwrap_or(next);
        Ok(serde_json::json!({
            "accepted": true,
            "unchanged": false,
            "revision": saved.revision,
            "sessionRevision": inner.session.revision,
            "network": readonly_network(&saved.network,Area::Web),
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
        self.network_write_flow_confirmed(
            app,
            db,
            vault,
            network,
            &PreferencesConfirmation::default(),
        )
    }

    pub(crate) fn network_write_flow_confirmed(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        network: BrowserNetworkPreferences,
        confirmation: &PreferencesConfirmation,
    ) -> Result<serde_json::Value, BrowserError> {
        if let Some(app) = app {
            self.attach_app(app);
        }
        let result = {
            let mut inner = self.lock();
            Self::network_write_locked(self, &mut inner, app, db, vault, network, confirmation)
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
        // The native driver owns both the WebKit-managed store (cookies,
        // local storage, caches) and the isolated site directory. It clears
        // through the live manager and only removes the directory once the
        // profile context is idle, so a live manager's backing file is never
        // deleted underneath it (R04). Without a native driver (unit tests /
        // engine not attached) remove the stale directory directly.
        let result = match driver {
            Some(driver) => self.clear_driver_site_data(&driver),
            None if self.app_handle().is_some() => {
                Err(BrowserError::unavailable("engine-unavailable"))
            }
            None => remove_site_dirs(&self.paths),
        };
        match result {
            Ok(()) => {
                self.mark_site_clear_pending(inner, false);
                Ok(())
            }
            Err(error) => {
                tracing::warn!(
                    detail = error.detail_id.as_deref().unwrap_or("site-data"),
                    "Browser site data clear failed; retained retry marker"
                );
                Err(error)
            }
        }
    }

    /// Retry a previously failed site-data clear (startup/open path).
    pub(crate) fn retry_pending_site_clear(
        self: &Arc<Self>,
        app: &AppHandle,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) {
        self.retry_pending_site_clear_with(Some(app), db, vault);
    }

    /// Testable retry of a failed site-data clear (no `AppHandle` required).
    pub(crate) fn retry_pending_site_clear_with(
        self: &Arc<Self>,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) {
        if !self.lock().site_clear_pending {
            return;
        }
        let mut inner = self.lock();
        if let Err(error) = self.clear_site_data_locked(&mut inner, app, db, vault) {
            self.push_notice(
                &mut inner,
                MAIN_WINDOW,
                None,
                "site-data-partial",
                error.detail_id.as_deref(),
                Some("open-settings"),
                None,
            );
        }
        drop(inner);
        self.flush();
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
                    inner.history_cleared(0, u64::MAX);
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
                Err(error) => {
                    self.push_notice(
                        inner,
                        caller_window,
                        None,
                        "site-data-partial",
                        error.detail_id.as_deref(),
                        Some("open-settings"),
                        None,
                    );
                    failed.push(ClearFailure {
                        scope: "siteData".into(),
                        error,
                    });
                }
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
pub(crate) fn egress_mode_of(
    network: &BrowserNetworkPreferences,
) -> Option<crate::browser::network::EgressMode> {
    crate::browser::network::EgressMode::parse(&network.mode).ok()
}
