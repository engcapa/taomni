//! Tab and navigation actions for `browser_apply` (design §3.2, §4.2).
//!
//! Every handler runs under the service state lock (see `session_ops.rs` for
//! why driver/local/download calls are safe there). Handlers validate before
//! mutating, bump the session revision once per visible change and queue
//! directed events; `apply_action` flushes the outbox afterwards.

use super::close_guard::close_busy;
use super::model::*;
use super::policy::validate_web_url;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{
    ActionCtx, ensure_not_vault_locked, ensure_unlocked, locate_owned_tab, not_found, policy,
    require_route, stale,
};
use super::session_tab_support::{
    destroy_tab_resources, finish_after_tab_change, new_blank_tab, push_tab_state, record_closed,
};
pub(crate) use super::session_tab_support::{load_tab_view, sync_visible_tab};
use std::sync::Arc;
use tauri::AppHandle;

impl BrowserService {
    pub(crate) fn act_layout(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        action: &LayoutAction,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (window, active) = {
            let group = inner
                .session
                .group_mut(&ctx.group_id)
                .ok_or_else(|| stale("group"))?;
            apply_layout(group, action)?;
            (group.window_label.clone(), group.active_tab_id.clone())
        };
        let layout = inner
            .session
            .group(&ctx.group_id)
            .and_then(|group| group.layout.clone());
        if let (Some(driver), Some(layout)) = (inner.driver.clone(), layout) {
            let _ = driver.set_window_layout(&window, layout.rect.clone(), layout.visible);
            if layout.visible && !layout.rect.is_empty() {
                sync_visible_tab(inner, &window, &ctx.group_id, active.as_deref());
            }
        }
        if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
            let layout = inner
                .session
                .group(&ctx.group_id)
                .and_then(|group| group.layout.clone());
            eprintln!(
                "[browser-debug] layout window={window} group={} visible={:?} rect={:?} targeting={}",
                ctx.group_id,
                layout.as_ref().map(|value| value.visible),
                layout.as_ref().map(|value| value.rect.clone()),
                inner.session.transfer_targeting(&window).is_some()
            );
        }
        if inner.session.transfer_targeting(&window).is_some() {
            self.maybe_commit_for_window(inner, app, &window);
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "applied": true }),
        ))
    }

    pub(crate) fn act_focus(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        target: &str,
        tab_id: Option<&str>,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let driver = inner.driver.clone();
        let window = ctx.window.clone();
        match target {
            "chrome" => {
                if let Some(driver) = driver {
                    let _ = driver.focus(&window, None);
                }
            }
            "page" => {
                let tab = match tab_id {
                    Some(id) => {
                        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, id)?;
                        Some(&inner.session.groups[group_index].tabs[tab_index])
                    }
                    None => inner
                        .session
                        .group(&ctx.group_id)
                        .and_then(|group| group.active_tab()),
                };
                let Some(tab) = tab else {
                    return Err(not_found("tab"));
                };
                if tab.kind != TabKind::Web || !tab.view_ready {
                    return Err(
                        BrowserError::new(ErrorCode::Unavailable, true).detail("tab-not-ready")
                    );
                }
                let id = tab.id.clone();
                if let Some(driver) = driver {
                    let _ = driver.focus(&window, Some(&id));
                }
            }
            _ => return Err(policy("focus-target")),
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "focused": true }),
        ))
    }

    pub(crate) fn act_find(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        tab_id: &str,
        text: &str,
        direction: Option<&str>,
        clear: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        let tab = &inner.session.groups[group_index].tabs[tab_index];
        if tab.kind != TabKind::Web {
            return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("find-local"));
        }
        let _ = tab;
        let forward = !matches!(direction, Some("previous"));
        let driver = inner.driver.clone();
        let revision = inner.session.revision;
        if let Some(driver) = driver {
            if clear || text.is_empty() {
                let _ = driver.clear_find(tab_id);
            } else {
                let text: String = text.chars().take(512).collect();
                let _ = driver.find(tab_id, &text, forward);
            }
        }
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "requested": true }),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_create(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        url: Option<&str>,
        active: Option<bool>,
        pinned: bool,
        background: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let window = ctx.window.clone();
        let url = match url {
            Some(raw) if !raw.trim().is_empty() => {
                let parsed = validate_web_url(raw)?;
                ensure_not_vault_locked(inner)?;
                require_route(inner)?;
                Some(parsed.to_string())
            }
            _ => None,
        };
        let make_active = active.unwrap_or(true) && !background;
        let mut tab = if let Some(url) = url.as_ref() {
            let mut tab = TabState::web(
                Some(url.clone()),
                String::new(),
                TabPhase::Loading,
                pinned,
                1.0,
            );
            tab.begin_navigation(Some("GET".to_string()));
            tab.pending_url = Some(url.clone());
            tab
        } else {
            let mut tab = TabState::blank();
            tab.pinned = pinned;
            tab
        };
        tab.id = new_id("tab");
        let tab_id = tab.id.clone();
        let group = inner
            .session
            .group_mut(&ctx.group_id)
            .ok_or_else(|| stale("group"))?;
        if make_active {
            group.active_tab_id = Some(tab_id.clone());
        }
        group.tabs.push(tab);
        if make_active {
            inner
                .session
                .touch_active(&ctx.group_id, Some(tab_id.clone()));
        }
        inner.session.bump();
        let mut load_failed = false;
        if url.is_some() && !load_tab_view(inner, app, &tab_id) {
            load_failed = true;
        }
        if make_active {
            sync_visible_tab(inner, &window, &ctx.group_id, Some(&tab_id));
        }
        push_tab_state(self, inner, &tab_id, &window, true);
        if make_active {
            self.push_snapshot(inner, &window);
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "tabId": tab_id, "active": make_active, "ok": !load_failed }),
        ))
    }

    pub(crate) fn act_select(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        let (kind, phase, pending) = {
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            (tab.kind, tab.phase, tab.pending_url.clone())
        };
        let needs_load = kind == TabKind::Web && phase == TabPhase::Deferred && pending.is_some();
        if needs_load {
            ensure_not_vault_locked(inner)?;
            require_route(inner)?;
        }
        let window = ctx.window.clone();
        {
            let group = inner
                .session
                .group_mut(&ctx.group_id)
                .ok_or_else(|| stale("group"))?;
            group.active_tab_id = Some(tab_id.to_string());
        }
        inner
            .session
            .touch_active(&ctx.group_id, Some(tab_id.to_string()));
        let mut load_failed = false;
        if needs_load {
            if let Some(tab) = inner.session.tab_mut(tab_id) {
                let url = tab.pending_url.clone();
                tab.begin_navigation(Some("GET".to_string()));
                tab.pending_url = url;
            }
            if !load_tab_view(inner, app, tab_id) {
                load_failed = true;
            }
        }
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, Some(tab_id));
        push_tab_state(self, inner, tab_id, &window, true);
        self.push_snapshot(inner, &window);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "tabId": tab_id, "ok": !load_failed }),
        ))
    }

    pub(crate) fn act_move(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        tab_id: &str,
        to_index: usize,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        let group = &mut inner.session.groups[group_index];
        let len = group.tabs.len();
        if len <= 1 {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::accepted(revision));
        }
        let target = to_index.min(len - 1);
        if target != tab_index {
            let tab = group.tabs.remove(tab_index);
            group.tabs.insert(target, tab);
        }
        inner.session.bump();
        let window = ctx.window.clone();
        let revision = finish_after_tab_change(self, inner, &window);
        Ok(BrowserApplyResult::accepted(revision))
    }

    pub(crate) fn act_pin(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        tab_id: &str,
        pinned: Option<bool>,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        {
            let tab = &mut inner.session.groups[group_index].tabs[tab_index];
            tab.pinned = pinned.unwrap_or(!tab.pinned);
            tab.mark_user_owned();
        }
        inner.session.bump();
        let window = ctx.window.clone();
        let revision = finish_after_tab_change(self, inner, &window);
        Ok(BrowserApplyResult::accepted(revision))
    }

    pub(crate) fn act_navigate(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_id: &str,
        raw_url: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        ensure_not_vault_locked(inner)?;
        let url = validate_web_url(raw_url)?.to_string();
        let route = require_route(inner)?;
        let _ = route;
        let window = ctx.window.clone();
        let (kind, new_view) = {
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            (tab.kind, !tab.view_ready)
        };
        if kind != TabKind::Web {
            return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("not-web-tab"));
        }
        {
            let tab = &mut inner.session.groups[group_index].tabs[tab_index];
            tab.mark_user_owned();
            tab.begin_navigation(Some("GET".to_string()));
            tab.pending_url = Some(url.clone());
        }
        let mut failed = false;
        if new_view {
            if !load_tab_view(inner, app, tab_id) {
                failed = true;
            }
        } else if let Some(driver) = inner.driver.clone() {
            if let Err(error) = driver.navigate(tab_id, &url) {
                if let Some(tab) = inner.session.tab_mut(tab_id) {
                    tab.phase = TabPhase::Failed;
                    tab.error = Some(error);
                    tab.pending_url = None;
                }
                failed = true;
            }
        }
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, None);
        push_tab_state(self, inner, tab_id, &window, true);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "tabId": tab_id, "ok": !failed }),
        ))
    }

    pub(crate) fn act_history_move(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        tab_id: &str,
        back: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        ensure_not_vault_locked(inner)?;
        require_route(inner)?;
        let (kind, view_ready, phase) = {
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            (tab.kind, tab.view_ready, tab.phase)
        };
        if kind != TabKind::Web {
            return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("not-web-tab"));
        }
        if phase == TabPhase::Crashed || (!view_ready && phase != TabPhase::Blank) {
            return Err(BrowserError::new(ErrorCode::Unavailable, true).detail("tab-not-ready"));
        }
        if let Some(driver) = inner.driver.clone() {
            let result = if back {
                driver.back(tab_id)
            } else {
                driver.forward(tab_id)
            };
            result?;
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "requested": true }),
        ))
    }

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
        if view_ready && !crashed {
            if let Some(driver) = inner.driver.clone() {
                if let Err(error) = driver.reload(tab_id) {
                    return Err(error);
                }
            }
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({ "reloading": true }),
            ));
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

    pub(crate) fn act_stop(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        let tab = &inner.session.groups[group_index].tabs[tab_index];
        let stopping = tab.kind == TabKind::Web && tab.view_ready && tab.phase == TabPhase::Loading;
        if stopping {
            if let Some(driver) = inner.driver.clone() {
                let _ = driver.stop(tab_id);
            }
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "stopping": stopping }),
        ))
    }

    pub(crate) fn act_zoom(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        tab_id: &str,
        delta: Option<i32>,
        reset: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        let new_zoom = {
            let tab = &inner.session.groups[group_index].tabs[tab_index];
            if reset {
                DEFAULT_ZOOM
            } else {
                let delta = delta.unwrap_or(0);
                let current_index = ZOOM_LEVELS
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        (*a - tab.zoom)
                            .abs()
                            .partial_cmp(&(*b - tab.zoom).abs())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(index, _)| index as i32)
                    .unwrap_or(4);
                let next = (current_index + delta).clamp(0, ZOOM_LEVELS.len() as i32 - 1);
                ZOOM_LEVELS[next as usize]
            }
        };
        let changed = {
            let tab = &mut inner.session.groups[group_index].tabs[tab_index];
            let changed = (tab.zoom - new_zoom).abs() > f64::EPSILON;
            tab.zoom = clamp_zoom(new_zoom);
            changed
        };
        if changed {
            if let Some(driver) = inner.driver.clone() {
                let _ = driver.set_zoom(tab_id, new_zoom);
            }
            inner.session.bump();
            let window = ctx.window.clone();
            push_tab_state(self, inner, tab_id, &window, true);
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "zoom": new_zoom }),
        ))
    }

    pub(crate) fn act_close(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let _ = app;
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        if close_busy(self, &ctx.window) {
            return Err(stale("close-busy"));
        }
        let window = ctx.window.clone();
        let tab_snapshot = inner.session.groups[group_index].tabs[tab_index].clone();
        record_closed(inner, &tab_snapshot);
        destroy_tab_resources(inner, tab_id, &window);
        let (active_after, group_len) = {
            let group = &mut inner.session.groups[group_index];
            let successor =
                successor_after_close(&group.tabs, tab_index, group.active_tab_id.as_deref());
            group.tabs.remove(tab_index);
            if group.tabs.is_empty() {
                group.active_tab_id = None;
                (None, 0)
            } else {
                group.active_tab_id = successor.clone();
                (successor, group.tabs.len())
            }
        };
        let _ = group_len;
        let active = match active_after {
            Some(id) => Some(id),
            None => new_blank_tab(inner, &ctx.group_id),
        };
        if let Some(active) = active.as_ref() {
            inner
                .session
                .touch_active(&ctx.group_id, Some(active.clone()));
        }
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, active.as_deref());
        let revision = finish_after_tab_change(self, inner, &window);
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "closed": tab_id, "activeTabId": active }),
        ))
    }

    pub(crate) fn act_close_others(
        self: &Arc<Self>,
        inner: &mut Inner,
        _app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        if close_busy(self, &ctx.window) {
            return Err(stale("close-busy"));
        }
        let window = ctx.window.clone();
        let tabs = inner.session.groups[group_index].tabs.clone();
        for (index, tab) in tabs.iter().enumerate() {
            if index == tab_index {
                continue;
            }
            ensure_unlocked(inner, &tab.id)?;
            record_closed(inner, tab);
            destroy_tab_resources(inner, &tab.id, &window);
        }
        {
            let group = &mut inner.session.groups[group_index];
            let keep = group.tabs.remove(tab_index);
            group.tabs = vec![keep];
            group.active_tab_id = Some(tab_id.to_string());
        }
        inner
            .session
            .touch_active(&ctx.group_id, Some(tab_id.to_string()));
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, Some(tab_id));
        let revision = finish_after_tab_change(self, inner, &window);
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "closedOthers": true }),
        ))
    }

    pub(crate) fn act_close_right(
        self: &Arc<Self>,
        inner: &mut Inner,
        _app: Option<&AppHandle>,
        ctx: &ActionCtx,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        if close_busy(self, &ctx.window) {
            return Err(stale("close-busy"));
        }
        let window = ctx.window.clone();
        let tabs = inner.session.groups[group_index].tabs.clone();
        for tab in tabs.iter().skip(tab_index + 1) {
            ensure_unlocked(inner, &tab.id)?;
            record_closed(inner, tab);
            destroy_tab_resources(inner, &tab.id, &window);
        }
        let active_after = {
            let group = &mut inner.session.groups[group_index];
            group.tabs.truncate(tab_index + 1);
            let active_valid = group
                .active_tab_id
                .as_ref()
                .is_some_and(|id| group.tabs.iter().any(|tab| &tab.id == id));
            if !active_valid {
                group.active_tab_id = Some(tab_id.to_string());
            }
            group.active_tab_id.clone()
        };
        if let Some(active) = active_after.as_ref() {
            inner
                .session
                .touch_active(&ctx.group_id, Some(active.clone()));
        }
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, active_after.as_deref());
        let revision = finish_after_tab_change(self, inner, &window);
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "closedRight": true }),
        ))
    }

    pub(crate) fn act_close_all(
        self: &Arc<Self>,
        inner: &mut Inner,
        _app: Option<&AppHandle>,
        ctx: &ActionCtx,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let window = ctx.window.clone();
        let group = inner
            .session
            .group(&ctx.group_id)
            .ok_or_else(|| stale("group"))?;
        let tabs = group.tabs.clone();
        for tab in &tabs {
            ensure_unlocked(inner, &tab.id)?;
        }
        if close_busy(self, &ctx.window) {
            return Err(stale("close-busy"));
        }
        for tab in &tabs {
            record_closed(inner, tab);
            destroy_tab_resources(inner, &tab.id, &window);
        }
        {
            let group = inner
                .session
                .group_mut(&ctx.group_id)
                .ok_or_else(|| stale("group"))?;
            group.tabs.clear();
            group.active_tab_id = None;
        }
        let active = new_blank_tab(inner, &ctx.group_id);
        inner.session.bump();
        sync_visible_tab(inner, &window, &ctx.group_id, active.as_deref());
        let revision = finish_after_tab_change(self, inner, &window);
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "closedAll": true, "activeTabId": active }),
        ))
    }

    pub(crate) fn act_reopen(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
    ) -> Result<BrowserApplyResult, BrowserError> {
        ensure_not_vault_locked(inner)?;
        require_route(inner)?;
        let closed = match inner.history.as_mut() {
            Some(history) => history.pop_recent_closed()?,
            None => None,
        };
        let Some(closed) = closed else {
            let revision = inner.session.revision;
            return Ok(BrowserApplyResult::with_result(
                revision,
                serde_json::json!({ "reopened": false }),
            ));
        };
        let window = ctx.window.clone();
        let mut tab = TabState::web(
            Some(closed.url.clone()),
            closed.title.clone(),
            TabPhase::Loading,
            closed.pinned,
            clamp_zoom(closed.zoom),
        );
        tab.id = new_id("tab");
        tab.begin_navigation(Some("GET".to_string()));
        tab.pending_url = Some(closed.url.clone());
        let tab_id = tab.id.clone();
        {
            let group = inner
                .session
                .group_mut(&ctx.group_id)
                .ok_or_else(|| stale("group"))?;
            // Reopen replaces only an unused Core auto-placeholder; user-created
            // blanks, pinned/edited blanks and moved-in pages are preserved.
            group
                .tabs
                .retain(|existing| !existing.is_unused_placeholder());
            group.active_tab_id = Some(tab_id.clone());
            group.tabs.push(tab);
        }
        inner
            .session
            .touch_active(&ctx.group_id, Some(tab_id.clone()));
        inner.session.bump();
        let ok = load_tab_view(inner, app, &tab_id);
        sync_visible_tab(inner, &window, &ctx.group_id, Some(&tab_id));
        push_tab_state(self, inner, &tab_id, &window, true);
        self.push_snapshot(inner, &window);
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "reopened": true, "tabId": tab_id, "ok": ok }),
        ))
    }
}
