//! Reload action split from session_tabs to keep both modules under the
//! source-size limit; behavior is unchanged except recoverable quarantined/
//! missing-view fallback to the safe GET rebuild path.

use super::model::*;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{
    ActionCtx, ensure_not_vault_locked, ensure_unlocked, locate_owned_tab, not_found, require_route,
};
use super::session_tab_support::{load_tab_view, push_tab_state, sync_visible_tab};
use std::sync::Arc;
use tauri::AppHandle;

impl BrowserService {
    pub(crate) fn act_reload(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        ensure_not_vault_locked(inner)?;
        require_route(inner)?;
        let window = ctx.window.clone();
        let (
            kind,
            view_ready,
            committed,
            pending,
            crashed,
            committed_method,
            committed_known,
            pending_method,
            pending_known,
        ) = {
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            (
                tab.kind,
                tab.view_ready,
                tab.committed_url.clone(),
                tab.pending_url.clone(),
                tab.phase == TabPhase::Crashed,
                tab.committed_method.clone(),
                tab.committed_method_known,
                tab.nav_method.clone(),
                tab.nav_method_known,
            )
        };
        if kind != TabKind::Web {
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({ "reloading": false, "reason": "local" }),
            ));
        }
        let url = committed.clone().or(pending.clone());
        let mut reload_needs_rebuild = false;
        if view_ready && !crashed {
            if let Some(driver) = inner.driver.clone() {
                let reload_result = driver.reload(tab_id);
                match reload_result {
                    Ok(()) => {
                        return Ok(BrowserApplyResult::with_result(
                            inner.session.revision,
                            serde_json::json!({ "reloading": true }),
                        ));
                    }
                    Err(error) => {
                        // A quarantined/missing native view (for example after
                        // a late stale rejection cleanup timeout) is rebuilt
                        // below only when the safe GET replay check passes.
                        let recoverable = matches!(
                            error.detail_id.as_deref(),
                            Some("view-quarantined")
                                | Some("tab")
                                | Some("view-identity-saturated")
                        );
                        if !recoverable {
                            return Err(error);
                        }
                        reload_needs_rebuild = true;
                    }
                }
            } else {
                #[cfg(test)]
                let test_error = inner.test_reload_failure.take();
                #[cfg(not(test))]
                let test_error: Option<BrowserError> = None;
                if let Some(error) = test_error {
                    let recoverable = matches!(
                        error.detail_id.as_deref(),
                        Some("view-quarantined") | Some("tab") | Some("view-identity-saturated")
                    );
                    if !recoverable {
                        return Err(error);
                    }
                    reload_needs_rebuild = true;
                } else {
                    return Ok(BrowserApplyResult::with_result(
                        inner.session.revision,
                        serde_json::json!({ "reloading": true }),
                    ));
                }
            }
        }
        if reload_needs_rebuild {
            if let Some(tab) = inner.session.tab_mut(tab_id) {
                tab.view_ready = false;
            }
        }
        let Some(url) = url else {
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({ "reloading": false, "reason": "blank" }),
            ));
        };
        // A rebuild replay (failed/crashed page without a live view) is a fresh
        // GET. Only a target whose original method is known GET may be replayed;
        // POST/unknown targets must return to the origin instead of changing
        // request semantics (S04).
        let replayable = if committed.is_some() {
            committed_known && is_get_method(committed_method.as_deref())
        } else {
            pending_known && is_get_method(pending_method.as_deref())
        };
        if !replayable {
            return Err(BrowserError::new(ErrorCode::PolicyDenied, false).detail("replay-method"));
        }
        {
            let tab = inner
                .session
                .tab_mut(tab_id)
                .ok_or_else(|| not_found("tab"))?;
            tab.begin_navigation(Some("GET".to_string()));
            tab.pending_url = Some(url);
            tab.view_ready = false;
        }
        let ok = load_tab_view(inner, app, tab_id);
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, None);
        push_tab_state(self, inner, tab_id, &window, true);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "reloading": ok, "ok": ok }),
        ))
    }
}
