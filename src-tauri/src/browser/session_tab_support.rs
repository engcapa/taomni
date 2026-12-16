//! Shared helpers for tab/navigation actions: native view synchronization,
//! view creation/loading, recently-closed bookkeeping and pending loads.

use super::checkpoint::CheckpointTab;
use super::driver::ViewSpec;
use super::model::*;
use super::service::{BrowserService, Inner};
use super::session::*;
use std::sync::Arc;
use tauri::AppHandle;

/// Show the active tab's native view when the group layout is visible, or hide
/// all native views when the active tab is a local page / blank / deferred.
pub(crate) fn sync_visible_tab(
    inner: &Inner,
    window: &str,
    group_id: &str,
    active_id: Option<&str>,
) {
    let Some(driver) = inner.driver.as_ref() else {
        return;
    };
    let Some(group) = inner.session.group(group_id) else {
        return;
    };
    let visible = group
        .layout
        .as_ref()
        .is_some_and(|layout| layout.visible && !layout.rect.is_empty());
    if !visible {
        return;
    }
    let active = active_id
        .and_then(|id| group.tabs.iter().find(|tab| tab.id == id))
        .or_else(|| group.active_tab());
    let show = active.filter(|tab| {
        tab.kind == TabKind::Web
            && tab.view_ready
            && !matches!(tab.phase, TabPhase::Failed | TabPhase::Crashed)
    });
    match show {
        Some(tab) => {
            let _ = driver.show_tab(window, &tab.id);
        }
        None => {
            let _ = driver.hide_window_views(window);
        }
    }
}

/// Create the native view (if missing) and start loading the tab's pending or
/// committed URL. Returns `true` when the view is ready or no engine exists
/// (unit tests); on failure the tab is marked `failed` with the error.
pub(crate) fn load_tab_view(
    inner: &mut Inner,
    app: Option<&AppHandle>,
    tab_id: &str,
) -> bool {
    let Some(app) = app else {
        return true;
    };
    let Some(driver) = inner.driver.clone() else {
        return true;
    };
    let Some((group_index, tab_index)) = inner.session.locate_tab(tab_id) else {
        return false;
    };
    let group = &inner.session.groups[group_index];
    let tab = &group.tabs[tab_index];
    let url = tab
        .pending_url
        .clone()
        .or_else(|| tab.committed_url.clone())
        .unwrap_or_default();
    let spec = ViewSpec {
        tab_id: tab_id.to_string(),
        window_label: group.window_label.clone(),
        url,
        zoom: tab.zoom,
    };
    match driver.ensure_view(app, spec) {
        Ok(()) => {
            if let Some(tab) = inner.session.tab_mut(tab_id) {
                tab.view_ready = true;
            }
            true
        }
        Err(error) => {
            if let Some(tab) = inner.session.tab_mut(tab_id) {
                tab.phase = if error.code == ErrorCode::EngineCrashed {
                    TabPhase::Crashed
                } else {
                    TabPhase::Failed
                };
                tab.error = Some(error);
                tab.pending_url = None;
                tab.view_ready = false;
            }
            false
        }
    }
}

pub(crate) fn record_closed(inner: &mut Inner, tab: &TabState) {
    if tab.kind != TabKind::Web {
        return;
    }
    if let Some(CheckpointTab::Web { url, title, .. }) = checkpoint_tab(tab) {
        if let Some(history) = inner.history.as_mut() {
            let _ = history.record_closed(&url, &title, tab.pinned, tab.zoom, super::store::now_ms());
        }
    }
}

pub(crate) fn destroy_tab_resources(inner: &mut Inner, tab_id: &str, window: &str) {
    if let Some(driver) = inner.driver.clone() {
        driver.destroy_view(tab_id);
    }
    let is_local = inner
        .session
        .tab(tab_id)
        .is_some_and(|tab| tab.kind == TabKind::Local);
    if is_local {
        if let Some(local) = inner.local.clone() {
            let _ = local.close_tab(tab_id, window);
        }
    }
}

pub(crate) fn new_blank_tab(inner: &mut Inner, group_id: &str) -> Option<String> {
    let group = inner.session.group_mut(group_id)?;
    let mut tab = TabState::blank();
    tab.id = new_id("tab");
    let id = tab.id.clone();
    group.active_tab_id = Some(id.clone());
    group.tabs.push(tab);
    inner.session.touch_active(group_id, Some(id.clone()));
    Some(id)
}

pub(crate) fn push_tab_state(
    service: &Arc<BrowserService>,
    inner: &mut Inner,
    tab_id: &str,
    window: &str,
    persist: bool,
) {
    service.push_tab_event(inner, tab_id, window);
    if persist {
        service.persist_checkpoint(inner, window);
    }
}

pub(crate) fn finish_after_tab_change(
    service: &Arc<BrowserService>,
    inner: &mut Inner,
    window: &str,
) -> u64 {
    service.push_snapshot(inner, window);
    service.persist_checkpoint(inner, window);
    inner.session.revision
}

/// Process tabs created/deferred before their window mounted (request_open,
/// restored active page). Loads each pending web page once the engine/window is
/// available.
impl BrowserService {
    pub(crate) fn start_pending_loads(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        group_id: &str,
    ) {
        let Some(group) = inner.session.group(group_id) else {
            return;
        };
        let window = group.window_label.clone();
        let pending: Vec<String> = group
            .tabs
            .iter()
            .filter(|tab| {
                tab.kind == TabKind::Web
                    && !tab.view_ready
                    && tab.pending_url.is_some()
                    && tab.phase == TabPhase::Loading
            })
            .map(|tab| tab.id.clone())
            .collect();
        if pending.is_empty() {
            return;
        }
        let mut any_failed = false;
        for tab_id in pending {
            if !load_tab_view(inner, app, &tab_id) {
                any_failed = true;
            }
        }
        if any_failed {
            inner.session.bump();
            for id in inner
                .session
                .group(group_id)
                .map(|g| {
                    g.tabs
                        .iter()
                        .filter(|tab| tab.phase == TabPhase::Failed)
                        .map(|tab| tab.id.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
            {
                self.push_tab_event(inner, &id, &window);
            }
            self.push_snapshot(inner, &window);
        }
    }
}
