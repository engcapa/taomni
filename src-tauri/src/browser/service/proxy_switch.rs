//! User-initiated browser proxy switch preflight, leave protection, live route
//! swap and rollback (S04/S02).
//!
//! Kept separate from `service_prefs.rs` (data clearing/preference flows) so the
//! switch state machine stays reviewable and within the source-size budget.

use super::{
    BrowserService, EmitJob, Inner, RouteState, block_unconfirmed_error, gate_tab_error,
    route_changed_error, route_changing_error,
};
use crate::browser::close_guard::{
    FrozenTab, freeze_tab, leave_covered, leave_state_str, probe_leave_for,
};
use crate::browser::model::*;
use crate::browser::preferences::{self, PreferencesWriteOutcome};
use crate::browser::view_transport::{LeaveProbe, LeaveProbeState, ViewTransport, inner_transport};
use rusqlite::Connection;
use std::sync::Arc;
use tauri::AppHandle;

/// Shell confirmation echoed on a proxy-switch retry (`preferences.write` /
/// `network.write`). Stateless: Core re-probes and revalidates the token on
/// every attempt so changed views/blockers require a fresh confirmation.
#[derive(Debug, Clone, Default)]
pub(crate) struct PreferencesConfirmation {
    pub confirmed_leave: Vec<String>,
    pub leave_token: Option<String>,
}

/// A custom proxy that is structurally allowed to be saved even though it
/// cannot be resolved yet (the editor can be finished later). Navigation with
/// it fails closed with `PROXY_FAILED`.
fn incomplete_custom(network: &BrowserNetworkPreferences) -> bool {
    network.mode == "custom"
        && (network.custom.host.trim().is_empty()
            || (network.custom.mode == "session" && network.custom.session_id.trim().is_empty()))
}

impl BrowserService {
    /// Shared deterministic preflight/token calculation for applications
    /// proxy changes. Binds the current persisted and planned app-proxy config,
    /// browser preference revision, session/lease/group/tab generation and the
    /// leave probe result. Always returns a token when the browser follows the
    /// app proxy, even with zero affected live pages, so a page appearing
    /// between preflight and save still invalidates approval.
    pub(super) fn app_proxy_preflight_requirement(
        self: &Arc<Self>,
        inner: &Inner,
        db: &Connection,
        planned: Option<&crate::proxy::AppProxyConfig>,
        config_path: Option<&std::path::Path>,
    ) -> Result<Option<BrowserLeaveRequirement>, BrowserError> {
        let prefs = self.settings(db, preferences::read_preferences)?;
        let path = config_path
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| Self::app_proxy_path(inner));
        let current_config = crate::proxy::AppProxyConfig::load_strict(&path.to_path_buf())
            .map_err(|_| BrowserError::storage("proxy-config-read"))?;
        let transport = inner_transport(self, inner);
        let frozen = if prefs.network.mode == "app" {
            Self::rebuild_frozen_tabs(inner, transport.as_ref())
        } else {
            Vec::new()
        };
        let probe = probe_leave_for(transport.as_ref(), &frozen);
        let rebuild_views: Vec<String> = frozen.iter().map(|tab| tab.tab_id.clone()).collect();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut feed = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= *byte as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        feed(b"browser-app-proxy-preflight-v2");
        feed(
            serde_json::to_string(&current_config)
                .unwrap_or_default()
                .as_bytes(),
        );
        if let Some(planned) = planned {
            feed(
                serde_json::to_string(planned)
                    .unwrap_or_default()
                    .as_bytes(),
            );
        }
        feed(prefs.network.mode.as_bytes());
        feed(&prefs.revision.to_le_bytes());
        feed(&inner.session.epoch.to_le_bytes());
        feed(&inner.session.revision.to_le_bytes());
        let mut leases: Vec<&crate::browser::session::LeaseState> =
            inner.session.leases.iter().collect();
        leases.sort_by(|a, b| a.window_label.cmp(&b.window_label));
        for lease in leases {
            feed(lease.window_label.as_bytes());
            feed(lease.group_id.as_bytes());
            feed(lease.lease_id.as_bytes());
            feed(&lease.epoch.to_le_bytes());
        }
        let mut groups: Vec<&crate::browser::session::GroupState> =
            inner.session.groups.iter().collect();
        groups.sort_by(|a, b| a.window_label.cmp(&b.window_label));
        for group in groups {
            feed(group.id.as_bytes());
            feed(group.window_label.as_bytes());
            for tab in &group.tabs {
                feed(tab.id.as_bytes());
                feed(&tab.nav_id.to_le_bytes());
                feed(format!("{:?}", tab.kind).as_bytes());
                feed(format!("{:?}", tab.phase).as_bytes());
                if let Some(local) = tab.local.as_ref() {
                    feed(local.path.as_bytes());
                    feed(&local.document_generation.to_le_bytes());
                }
            }
        }
        for tab in &frozen {
            feed(tab.tab_id.as_bytes());
            feed(&tab.nav_id.to_le_bytes());
            feed(format!("{:?}", tab.phase).as_bytes());
            feed(tab.leave_source.as_bytes());
        }
        feed(leave_state_str(probe.state).as_bytes());
        for item in &probe.items {
            feed(item.tab_id.as_bytes());
            feed(item.source.as_bytes());
        }
        Ok(Some(BrowserLeaveRequirement {
            token: format!("{hash:016x}"),
            state: leave_state_str(probe.state).to_string(),
            items: probe
                .items
                .iter()
                .map(|item| BrowserLeaveItem {
                    tab_id: item.tab_id.clone(),
                    source: item.source.clone(),
                })
                .collect(),
            platform_leave_supported: probe.supported,
            rebuild_views,
        }))
    }

    /// Preflight for a user-initiated application proxy change.
    pub(crate) fn app_proxy_change_preflight(
        self: &Arc<Self>,
        db: &Connection,
        planned: Option<&crate::proxy::AppProxyConfig>,
        expected: Option<&crate::proxy::AppProxyConfig>,
    ) -> Result<Option<BrowserLeaveRequirement>, BrowserError> {
        let inner = self.lock();
        if let Some(expected) = expected {
            let current = crate::proxy::AppProxyConfig::load_strict(&Self::app_proxy_path(&inner))
                .map_err(|_| BrowserError::storage("proxy-config-read"))?;
            if &current != expected {
                return Err(BrowserError::stale_owner("proxy-preflight-stale"));
            }
        }
        self.app_proxy_preflight_requirement(&inner, db, planned, None)
    }

    /// Atomically validate the approved preflight token and persist the app
    /// proxy config while holding the browser state lock, so no page/lease or
    /// browser preference mutation can slip between validation and the write.
    pub(crate) fn save_app_proxy_config_approved(
        self: &Arc<Self>,
        db: &Connection,
        config: &crate::proxy::AppProxyConfig,
        path: &std::path::Path,
        token: Option<&str>,
    ) -> Result<bool, String> {
        let inner = self.lock();
        let path = path.to_path_buf();
        if &crate::proxy::AppProxyConfig::load_strict(&path)? == config {
            return Ok(false);
        }
        let token = token.ok_or("proxy-preflight-stale")?;
        let requirement = self
            .app_proxy_preflight_requirement(&inner, db, Some(config), Some(&path))
            .map_err(|_| "proxy-preflight-stale".to_string())?;
        let Some(requirement) = requirement else {
            return Err("proxy-preflight-stale".into());
        };
        if requirement.token != token {
            return Err("proxy-preflight-stale".into());
        }
        config.save(&path).map_err(|e| e.to_string())?;
        Ok(true)
    }

    fn notice_proxy_failed(error: &BrowserError) -> NoticeDelta {
        NoticeDelta {
            tab_id: None,
            code: "PROXY_FAILED".into(),
            detail_id: error.detail_id.clone(),
            action: Some("retry".into()),
            url: None,
        }
    }

    /// Restore the last confirmed route after a failed/uncommitted browser
    /// preference write. Runs under the state lock (caller already owns the
    /// action critical section). If the old route was Ready the driver is
    /// re-applied and the gate reopens; otherwise the gate stays blocked.
    fn restore_old_route_locked(&self, inner: &mut Inner, old_route: &RouteState, old_ready: bool) {
        inner.network_version = inner.network_version.wrapping_add(1).max(1);
        let version = inner.network_version;
        let driver = inner.driver.clone();
        let restored_error = match old_route {
            RouteState::Ready(route) if old_ready => {
                match self.apply_route_to_driver(driver.as_ref(), route) {
                    Ok(()) => {
                        inner.route = RouteState::Ready(route.clone());
                        inner.route_applied_version = version;
                        let changed = inner.refresh_gate_failed_tab_errors(&route_changed_error());
                        for (tab, window) in changed {
                            self.push_tab_event(inner, &tab, &window);
                        }
                        inner.session.bump();
                        self.push_snapshots_for_leases(inner);
                        None
                    }
                    Err(error) => {
                        let _ = self.block_driver(driver.as_ref());
                        Some(gate_tab_error(&error))
                    }
                }
            }
            RouteState::Failed(error) => {
                let _ = self.block_driver(driver.as_ref());
                Some(gate_tab_error(error))
            }
            _ => {
                let _ = self.block_driver(driver.as_ref());
                Some(gate_tab_error(
                    &BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-unset"),
                ))
            }
        };
        if let Some(tab_error) = restored_error {
            let route_error = match old_route {
                RouteState::Failed(error) => error.clone(),
                _ => tab_error.clone(),
            };
            inner.route = RouteState::Failed(route_error);
            inner.route_applied_version = 0;
            let changed = inner.refresh_gate_failed_tab_errors(&tab_error);
            for (tab, window) in changed {
                self.push_tab_event(inner, &tab, &window);
            }
            inner.session.bump();
            self.push_snapshots_for_leases(inner);
        }
    }

    fn conflict_result(current: BrowserPreferences) -> BrowserPreferencesWriteResult {
        BrowserPreferencesWriteResult {
            accepted: false,
            conflict: true,
            revision: current.revision,
            preferences: Some(current),
            leave_required: None,
        }
    }

    /// Emit the shared accepted-write side effects: revoke active local
    /// previews whose `app`-mode egress changed, bump the revision, push
    /// snapshots and queue the preferences revision event.
    fn finish_preferences_accepted(
        self: &Arc<Self>,
        inner: &mut Inner,
        saved: BrowserPreferences,
        local_changed: bool,
    ) {
        // Local HTML egress is a separate scope: revoke only active local
        // network previews holding the old local route; browser route, tabs
        // and downloads are untouched.
        if local_changed && inner.has_active_local_network() {
            let local = inner.local.clone();
            let affected = inner.mark_local_previews_revoked();
            if !affected.is_empty() {
                inner.session.bump();
                for window in &affected {
                    self.push_snapshot(inner, window);
                }
                if let Some(local) = local {
                    let _ = local.invalidate_all();
                }
            }
        }
        inner.session.bump();
        self.push_snapshots_for_leases(inner);
        inner.outbox.push(EmitJob::Preferences {
            revision: saved.revision,
        });
    }

    fn push_route_errors(self: &Arc<Self>, inner: &mut Inner, error: &BrowserError) {
        let changed = inner.refresh_gate_failed_tab_errors(error);
        if !changed.is_empty() {
            inner.session.bump();
            for (tab, window) in &changed {
                self.push_tab_event(inner, tab, window);
            }
        }
    }

    /// Freeze the live loaded views a browser proxy rebuild would destroy.
    /// Blank/deferred/failed/crashed tabs have no native view content to lose.
    pub(super) fn rebuild_frozen_tabs(
        inner: &Inner,
        transport: &dyn ViewTransport,
    ) -> Vec<FrozenTab> {
        let candidates: Vec<&crate::browser::session::TabState> = inner
            .session
            .groups
            .iter()
            .flat_map(|group| group.tabs.iter())
            .filter(|tab| {
                tab.kind == TabKind::Web
                    && matches!(
                        tab.phase,
                        TabPhase::Loading | TabPhase::Ready | TabPhase::Stopped
                    )
                    && (tab.view_ready || tab.pending_url.is_some() || tab.committed_url.is_some())
            })
            .collect();
        let candidate_ids: Vec<String> = candidates.iter().map(|tab| tab.id.clone()).collect();
        let live_ids: Vec<String> = match transport.held_views(&candidate_ids) {
            Some(ids) => ids,
            None => candidates
                .iter()
                .filter(|tab| tab.view_ready)
                .map(|tab| tab.id.clone())
                .collect(),
        };
        let mut frozen = Vec::new();
        for group in &inner.session.groups {
            for tab in &group.tabs {
                if live_ids.iter().any(|id| id == &tab.id) {
                    frozen.push(freeze_tab(tab));
                }
            }
        }
        frozen
    }

    /// Deterministic token binding a leave confirmation to the exact preference
    /// revision, target route, live views/nav generations and probe result.
    fn leave_token(
        expected_revision: u64,
        new_route: &RouteState,
        frozen: &[FrozenTab],
        probe: &LeaveProbe,
    ) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut feed = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= *byte as u64;
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        feed(b"browser-proxy-switch-v1");
        feed(&expected_revision.to_le_bytes());
        match new_route {
            RouteState::Ready(route) => {
                feed(b"ready");
                feed(route.version.as_bytes());
                feed(route.mode.as_str().as_bytes());
                feed(route.label.as_bytes());
            }
            RouteState::Failed(error) => {
                feed(b"failed");
                feed(error.detail_id.as_deref().unwrap_or("").as_bytes());
                feed(format!("{:?}", error.code).as_bytes());
            }
            RouteState::Pending => feed(b"pending"),
            RouteState::Unresolved => feed(b"unresolved"),
        }
        for tab in frozen {
            feed(tab.tab_id.as_bytes());
            feed(&tab.nav_id.to_le_bytes());
            feed(format!("{:?}", tab.phase).as_bytes());
        }
        feed(leave_state_str(probe.state).as_bytes());
        feed(if probe.supported { b"1" } else { b"0" });
        for item in &probe.items {
            feed(item.tab_id.as_bytes());
            feed(item.source.as_bytes());
        }
        format!("{hash:016x}")
    }

    fn leave_requirement(
        token: String,
        probe: &LeaveProbe,
        rebuild_views: Vec<String>,
    ) -> BrowserLeaveRequirement {
        BrowserLeaveRequirement {
            token,
            state: leave_state_str(probe.state).to_string(),
            items: probe
                .items
                .iter()
                .map(|item| BrowserLeaveItem {
                    tab_id: item.tab_id.clone(),
                    source: item.source.clone(),
                })
                .collect(),
            platform_leave_supported: probe.supported,
            rebuild_views,
        }
    }

    /// Locked core of the preference write; the caller holds the state lock.
    /// `browser_apply preferences.write` calls this directly so validation,
    /// route resolution, the CAS write and the revision bump are one critical
    /// section.
    ///
    /// R03/S04 policy:
    /// - An uncommitted browser-specific edit that fails validation, route
    ///   resolution or CAS keeps the last confirmed config and old route
    ///   untouched before any egress/view work.
    /// - A user-initiated dedicated browser proxy change is validated and
    ///   resolved first. If the driver can switch live, views are preserved and
    ///   only the driver route is swapped; failure/persist rollback restores
    ///   the old route without destroying views.
    /// - If the platform requires a view rebuild (`route-restart-required`) or
    ///   the new route is an incomplete custom proxy that must fail closed, the
    ///   live views that would be destroyed are identified and probed FIRST;
    ///   blocked/unknown leave protection returns `leaveRequired` with a bound
    ///   token and mutates nothing. Only a confirmed (or safely allowed) switch
    ///   blocks old egress and destroys exactly those views.
    /// - An allowed incomplete custom proxy persists before its destructive
    ///   block so a failed save never loses page content, then leaves the route
    ///   Failed and the gate blocked (never direct).
    /// - Local HTML network changes stay in their own proxy scope and are not
    ///   applied to browser/download routes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_preferences_locked(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        expected_revision: u64,
        preferences: &BrowserPreferences,
        confirmation: &PreferencesConfirmation,
    ) -> Result<BrowserPreferencesWriteResult, BrowserError> {
        let _ = app;
        Self::ensure_accepting_locked(inner)?;
        preferences::validate_preferences(preferences)?;
        let current = self.settings(db, preferences::read_preferences)?;
        // Stale revision: an uncommitted edit is rejected before touching the
        // confirmed route/old egress.
        if expected_revision != current.revision {
            return Ok(Self::conflict_result(current));
        }
        let browser_changed = current.network != preferences.network;
        let local_changed = current.local_html.network != preferences.local_html.network;
        // A browser egress change while the vault is locked cannot be applied
        // or confirmed; reject it rather than reopening native egress. Unlock
        // re-resolves the persisted policy explicitly.
        if browser_changed && inner.vault_locked {
            return Err(crate::browser::service::vault_locked_error());
        }
        let app_proxy_path = Self::app_proxy_path(inner);

        // Resolve the new browser route before mutating anything. A complete
        // route that cannot resolve keeps the last confirmed preferences and
        // route; an incomplete custom proxy may be saved and fails closed.
        let mut new_route: Option<RouteState> = None;
        if browser_changed {
            match Self::resolve_route_for_prefs(&app_proxy_path, preferences, db, vault) {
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
        let old_route = inner.route.clone();
        let old_ready = matches!(&old_route, RouteState::Ready(_))
            && inner.route_applied_version == inner.network_version;
        let route_changes = match &new_route {
            Some(RouteState::Ready(new_route)) => {
                !(old_ready
                    && matches!(&old_route, RouteState::Ready(old) if old.version == new_route.version))
            }
            Some(_) => true,
            None => false,
        };

        // No browser egress change (or same confirmed route): persist only.
        if !browser_changed || !route_changes {
            let outcome = self.settings(db, |cfg| {
                preferences::write_preferences(cfg, expected_revision, preferences)
            })?;
            return match outcome {
                PreferencesWriteOutcome::Conflict(current) => Ok(Self::conflict_result(current)),
                PreferencesWriteOutcome::Accepted(saved) => {
                    self.finish_preferences_accepted(inner, saved.clone(), local_changed);
                    Ok(BrowserPreferencesWriteResult {
                        accepted: true,
                        conflict: false,
                        revision: saved.revision,
                        preferences: Some(saved),
                        leave_required: None,
                    })
                }
            };
        }

        let new_state = new_route.clone().expect("route state");

        // A complete route first attempts a live driver switch: platforms that
        // can swap the proxy without rebuild keep every page/form/scroll intact.
        if let RouteState::Ready(route) = &new_state {
            match self.apply_route_to_driver(inner.driver.clone().as_ref(), route) {
                Ok(()) => {
                    inner.network_version = inner.network_version.wrapping_add(1).max(1);
                    let version = inner.network_version;
                    inner.route = RouteState::Ready(route.clone());
                    inner.route_applied_version = version;
                    let outcome = match self.settings(db, |cfg| {
                        preferences::write_preferences(cfg, expected_revision, preferences)
                    }) {
                        Ok(outcome) => outcome,
                        Err(error) => {
                            self.restore_old_route_locked(inner, &old_route, old_ready);
                            return Err(error);
                        }
                    };
                    return match outcome {
                        PreferencesWriteOutcome::Conflict(current) => {
                            self.restore_old_route_locked(inner, &old_route, old_ready);
                            Ok(Self::conflict_result(current))
                        }
                        PreferencesWriteOutcome::Accepted(saved) => {
                            // Tabs failed by the previous (unready) route can now
                            // retry; never auto-replay them.
                            if !old_ready {
                                self.push_route_errors(inner, &route_changed_error());
                            }
                            if let Some(download) = inner.download.clone() {
                                let _ = download.on_network_changed();
                            }
                            self.finish_preferences_accepted(inner, saved.clone(), local_changed);
                            Ok(BrowserPreferencesWriteResult {
                                accepted: true,
                                conflict: false,
                                revision: saved.revision,
                                preferences: Some(saved),
                                leave_required: None,
                            })
                        }
                    };
                }
                Err(error) => {
                    if error.detail_id.as_deref() != Some("route-restart-required") {
                        // Driver refused without rebuilding: restore the old
                        // route/state; no view was destroyed and stored prefs
                        // stay unchanged.
                        self.restore_old_route_locked(inner, &old_route, old_ready);
                        self.push_notice_to_leases(inner, Self::notice_proxy_failed(&error));
                        return Err(error);
                    }
                    // Platform requires a view rebuild; fall through to the
                    // leave/impact preflight before blocking or destroying.
                }
            }
        }

        // Rebuild path: identify and protect the live views that must be
        // destroyed before any route change or native block.
        let transport = inner_transport(self, inner);
        let frozen = Self::rebuild_frozen_tabs(inner, transport.as_ref());
        let probe = probe_leave_for(transport.as_ref(), &frozen);
        let rebuild_views: Vec<String> = frozen.iter().map(|tab| tab.tab_id.clone()).collect();
        if probe.state != LeaveProbeState::Allowed {
            let token = Self::leave_token(expected_revision, &new_state, &frozen, &probe);
            let covered = confirmation.leave_token.as_deref() == Some(token.as_str())
                && leave_covered(&probe, &confirmation.confirmed_leave);
            if !covered {
                return Ok(BrowserPreferencesWriteResult {
                    accepted: false,
                    conflict: false,
                    revision: current.revision,
                    preferences: Some(current),
                    leave_required: Some(Self::leave_requirement(token, &probe, rebuild_views)),
                });
            }
        }

        match &new_state {
            RouteState::Failed(error) => {
                // Incomplete custom proxy: persist first so a failed save never
                // destroys live views. The route then fails closed.
                let outcome = self.settings(db, |cfg| {
                    preferences::write_preferences(cfg, expected_revision, preferences)
                })?;
                let saved = match outcome {
                    PreferencesWriteOutcome::Conflict(current) => {
                        return Ok(Self::conflict_result(current));
                    }
                    PreferencesWriteOutcome::Accepted(saved) => saved,
                };
                let tab_error = gate_tab_error(error);
                let (_version, mut plan) = self.close_gate_locked(
                    inner,
                    RouteState::Failed(error.clone()),
                    &tab_error,
                    true,
                    false,
                );
                plan.block_driver = true;
                if let Err(block_error) = self.apply_gate_plan(plan) {
                    // Old egress could not be confirmed stopped: keep the gate
                    // failed with the block error and report it. Views were
                    // destroyed by the plan; preferences remain the saved
                    // (already failing-closed) config.
                    let block_error = block_unconfirmed_error(&block_error);
                    inner.route = RouteState::Failed(block_error.clone());
                    inner.route_applied_version = 0;
                    let tab_error = gate_tab_error(&block_error);
                    self.push_route_errors(inner, &tab_error);
                    self.push_notice_to_leases(inner, Self::notice_proxy_failed(&block_error));
                    self.finish_preferences_accepted(inner, saved.clone(), local_changed);
                    return Ok(BrowserPreferencesWriteResult {
                        accepted: true,
                        conflict: false,
                        revision: saved.revision,
                        preferences: Some(saved),
                        leave_required: None,
                    });
                }
                inner.route = RouteState::Failed(error.clone());
                inner.route_applied_version = 0;
                self.push_notice_to_leases(inner, Self::notice_proxy_failed(error));
                self.finish_preferences_accepted(inner, saved.clone(), local_changed);
                Ok(BrowserPreferencesWriteResult {
                    accepted: true,
                    conflict: false,
                    revision: saved.revision,
                    preferences: Some(saved),
                    leave_required: None,
                })
            }
            RouteState::Ready(route) => {
                // Confirmed rebuild: close old egress, block, destroy the
                // confirmed views, then apply the new route.
                let provisional = gate_tab_error(&route_changing_error());
                let (version, mut plan) =
                    self.close_gate_locked(inner, RouteState::Pending, &provisional, true, false);
                plan.block_driver = true;
                if let Err(block_error) = self.apply_gate_plan(plan) {
                    let block_error = block_unconfirmed_error(&block_error);
                    inner.route = RouteState::Failed(block_error.clone());
                    inner.route_applied_version = 0;
                    let tab_error = gate_tab_error(&block_error);
                    self.push_route_errors(inner, &tab_error);
                    self.push_notice_to_leases(inner, Self::notice_proxy_failed(&block_error));
                    inner.session.bump();
                    self.push_snapshots_for_leases(inner);
                    return Err(block_error);
                }
                if let Err(error) = self.apply_route_to_driver(inner.driver.clone().as_ref(), route)
                {
                    // Views were rebuilt after confirmation; restore the old
                    // route/state and report the accurate rollback state.
                    self.restore_old_route_locked(inner, &old_route, old_ready);
                    let tab_error = gate_tab_error(&error);
                    self.push_route_errors(inner, &tab_error);
                    self.push_notice_to_leases(inner, Self::notice_proxy_failed(&error));
                    return Err(error);
                }
                let outcome = match self.settings(db, |cfg| {
                    preferences::write_preferences(cfg, expected_revision, preferences)
                }) {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        self.restore_old_route_locked(inner, &old_route, old_ready);
                        return Err(error);
                    }
                };
                match outcome {
                    PreferencesWriteOutcome::Conflict(current) => {
                        self.restore_old_route_locked(inner, &old_route, old_ready);
                        Ok(Self::conflict_result(current))
                    }
                    PreferencesWriteOutcome::Accepted(saved) => {
                        inner.route = RouteState::Ready(route.clone());
                        inner.route_applied_version = version;
                        self.push_route_errors(inner, &route_changed_error());
                        if let Some(download) = inner.download.clone() {
                            let _ = download.on_network_changed();
                        }
                        self.finish_preferences_accepted(inner, saved.clone(), local_changed);
                        Ok(BrowserPreferencesWriteResult {
                            accepted: true,
                            conflict: false,
                            revision: saved.revision,
                            preferences: Some(saved),
                            leave_required: None,
                        })
                    }
                }
            }
            _ => unreachable!("route change must resolve to Ready or Failed"),
        }
    }
}
