//! Local HTML tab actions: `local.open`, `local.reload`, `local.network`
//! (design §3, html-migration; contract §1/§10.3).

use super::local::LocalService;
use super::model::*;
use super::network::EgressMode;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{
    ActionCtx, ensure_not_vault_locked, ensure_unlocked, locate_owned_tab, not_found, stale,
};
use super::session_tabs::sync_visible_tab;
use rusqlite::Connection;
use std::sync::Arc;

fn local_network_mode(prefs: &BrowserPreferences) -> String {
    match EgressMode::parse(&prefs.local_html.network.mode) {
        Ok(mode) => mode.as_str().to_string(),
        Err(_) => "app".into(),
    }
}

impl BrowserService {
    fn local_tab_id_for_open(
        &self,
        inner: &mut Inner,
        ctx: &ActionCtx,
        grant_id: &str,
        requested: Option<&str>,
        local: &Arc<LocalService>,
    ) -> Result<(String, super::local::LocalGrantSummary), BrowserError> {
        // Validate the grant owner before looking at tabs; peek never consumes.
        let summary = local.peek_grant(grant_id, &ctx.window)?;
        if let Some(tab_id) = requested {
            let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            if tab.kind != TabKind::Local {
                return Err(
                    BrowserError::new(ErrorCode::Unsupported, false).detail("not-local-tab")
                );
            }
            ensure_unlocked(inner, tab_id)?;
            return Ok((tab_id.to_string(), summary));
        }
        // Match a local tab in the caller's group by canonical path.
        let window = ctx.window.clone();
        let _ = window;
        let group = inner
            .session
            .group(&ctx.group_id)
            .ok_or_else(|| stale("group"))?;
        let mut fallback: Option<String> = None;
        for tab in &group.tabs {
            let Some(local_state) = tab.local.as_ref() else {
                continue;
            };
            if local_state.canonical_path != summary.path || local_state.source != summary.source {
                continue;
            }
            let identity_ok = match (
                local_state.identity_key.as_deref(),
                Some(summary.identity_key.as_str()),
            ) {
                (Some(existing), Some(incoming)) => existing == incoming,
                _ => true,
            };
            if !identity_ok {
                continue;
            }
            if local_state.needs_open {
                ensure_unlocked(inner, &tab.id)?;
                return Ok((tab.id.clone(), summary));
            }
            if fallback.is_none() {
                fallback = Some(tab.id.clone());
            }
        }
        match fallback {
            Some(tab_id) => {
                ensure_unlocked(inner, &tab_id)?;
                Ok((tab_id, summary))
            }
            None => Err(not_found("local-tab")),
        }
    }

    pub(crate) fn act_local_open(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&tauri::AppHandle>,
        db: &Connection,
        ctx: &ActionCtx,
        local: Option<&Arc<LocalService>>,
        prefs: Option<&BrowserPreferences>,
        action: &LocalOpenAction,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = (app, db);
        let Some(local) = local else {
            return Err(BrowserError::unavailable("local-unavailable"));
        };
        let Some(prefs) = prefs else {
            return Err(BrowserError::storage("preferences-read"));
        };
        let grant_id = action.grant_id.trim();
        if grant_id.is_empty() {
            return Err(BrowserError::invalid_url("grant"));
        }
        // Resolve the target tab before consuming the grant; wrong window or
        // missing tab leaves the grant unconsumed.
        let (tab_id, summary) =
            self.local_tab_id_for_open(inner, ctx, grant_id, action.tab_id.as_deref(), local)?;
        let allow_scripts = prefs.local_html.scripts;
        let proxy_mode = local_network_mode(prefs);
        let grant = local.consume_grant(grant_id, &ctx.window)?;
        let opened = local.open(
            &tab_id,
            &ctx.window,
            grant,
            false,
            allow_scripts,
            &proxy_mode,
            None,
        )?;
        let window = ctx.window.clone();
        {
            let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, &tab_id)?;
            let tab = &mut inner.session.groups[group_index].tabs[tab_index];
            if tab.local.is_none() {
                tab.local = Some(LocalTabState::restored(
                    summary.path.clone(),
                    &summary.name,
                    summary.read_only_reason.clone(),
                    summary.source.clone(),
                    allow_scripts,
                ));
            }
            if let Some(local_state) = tab.local.as_mut() {
                local_state.apply_opened(
                    &opened,
                    Some(summary.path.clone()),
                    Some(summary.identity_key.clone()),
                );
            }
            tab.kind = TabKind::Local;
            tab.phase = TabPhase::Ready;
            tab.error = None;
            tab.pending_url = None;
            tab.nav_id = tab.nav_id.saturating_add(1);
            if tab.title.trim().is_empty() {
                tab.title = opened.name.clone();
            }
        }
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, None);
        self.push_tab_event(inner, &tab_id, &window);
        self.push_snapshot(inner, &window);
        self.persist_checkpoint(inner, &window);
        let local_snapshot = inner
            .session
            .tab(&tab_id)
            .and_then(|tab| tab.local.as_ref())
            .map(LocalTabState::to_snapshot);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "tabId": tab_id,
                "local": local_snapshot,
                "opened": opened,
            }),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_local_reload(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&tauri::AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        ctx: &ActionCtx,
        local: Option<&Arc<LocalService>>,
        prefs: Option<&BrowserPreferences>,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = app;
        let Some(local) = local else {
            return Err(BrowserError::unavailable("local-unavailable"));
        };
        let Some(prefs) = prefs else {
            return Err(BrowserError::storage("preferences-read"));
        };
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        let window = ctx.window.clone();
        let allow_network = {
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            let state = tab.local.as_ref().ok_or_else(|| not_found("local-tab"))?;
            if state.needs_open || state.preview.is_none() {
                return Err(
                    BrowserError::new(ErrorCode::Unavailable, true).detail("local-not-open")
                );
            }
            state.allow_network
        };
        let (proxy_mode, proxy) = if allow_network {
            // Vault lock revokes local transports; re-enabling network requires
            // an explicit retry after unlock (R03), never a silent direct path.
            ensure_not_vault_locked(inner)?;
            match self.resolve_local_route(inner, prefs, db, vault) {
                Ok(route) => (route.mode.as_str().to_string(), route.proxy.clone()),
                Err(error) => {
                    self.push_notice(
                        inner,
                        &window,
                        Some(tab_id),
                        "PROXY_FAILED",
                        error.detail_id.as_deref(),
                        Some("retry"),
                        None,
                    );
                    return Err(error);
                }
            }
        } else {
            (local_network_mode(prefs), None)
        };
        let allow_scripts = prefs.local_html.scripts;
        let opened = local.reload(
            tab_id,
            &ctx.window,
            allow_network,
            allow_scripts,
            &proxy_mode,
            proxy,
        )?;
        {
            let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
            let tab = &mut inner.session.groups[group_index].tabs[tab_index];
            if let Some(state) = tab.local.as_mut() {
                state.apply_opened(&opened, None, None);
            }
            tab.phase = TabPhase::Ready;
            tab.error = None;
            tab.nav_id = tab.nav_id.saturating_add(1);
        }
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, None);
        self.push_tab_event(inner, tab_id, &window);
        self.push_snapshot(inner, &window);
        self.persist_checkpoint(inner, &window);
        let local_snapshot = inner
            .session
            .tab(tab_id)
            .and_then(|tab| tab.local.as_ref())
            .map(LocalTabState::to_snapshot);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "tabId": tab_id,
                "local": local_snapshot,
                "opened": opened,
            }),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_local_network(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&tauri::AppHandle>,
        db: &Connection,
        vault: &crate::vault::Vault,
        ctx: &ActionCtx,
        local: Option<&Arc<LocalService>>,
        prefs: Option<&BrowserPreferences>,
        tab_id: &str,
        allow: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = app;
        let Some(local) = local else {
            return Err(BrowserError::unavailable("local-unavailable"));
        };
        let Some(prefs) = prefs else {
            return Err(BrowserError::storage("preferences-read"));
        };
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        let window = ctx.window.clone();
        let allow_scripts = {
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            let state = tab.local.as_ref().ok_or_else(|| not_found("local-tab"))?;
            if state.needs_open || state.preview.is_none() {
                return Err(
                    BrowserError::new(ErrorCode::Unavailable, true).detail("local-not-open")
                );
            }
            state.allow_scripts
        };
        let (proxy_mode, proxy) = if allow {
            ensure_not_vault_locked(inner)?;
            match self.resolve_local_route(inner, prefs, db, vault) {
                Ok(route) => (route.mode.as_str().to_string(), route.proxy.clone()),
                Err(error) => {
                    self.push_notice(
                        inner,
                        &window,
                        Some(tab_id),
                        "PROXY_FAILED",
                        error.detail_id.as_deref(),
                        Some("retry"),
                        None,
                    );
                    return Err(error);
                }
            }
        } else {
            (local_network_mode(prefs), None)
        };
        let opened = local.set_network(tab_id, &ctx.window, allow, &proxy_mode, proxy)?;
        {
            let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
            let tab = &mut inner.session.groups[group_index].tabs[tab_index];
            if let Some(state) = tab.local.as_mut() {
                state.apply_opened(&opened, None, None);
                state.allow_scripts = allow_scripts;
            }
            tab.phase = TabPhase::Ready;
            tab.error = None;
            tab.nav_id = tab.nav_id.saturating_add(1);
        }
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, None);
        self.push_tab_event(inner, tab_id, &window);
        self.push_snapshot(inner, &window);
        self.persist_checkpoint(inner, &window);
        let local_snapshot = inner
            .session
            .tab(tab_id)
            .and_then(|tab| tab.local.as_ref())
            .map(LocalTabState::to_snapshot);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({
                "tabId": tab_id,
                "local": local_snapshot,
                "opened": opened,
            }),
        ))
    }
}
