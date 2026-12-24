//! Shared helpers for tab/navigation actions: native view synchronization,
//! view creation/loading, recently-closed bookkeeping and pending loads.

use super::checkpoint::CheckpointTab;
use super::driver::ViewSpec;
use super::model::*;
use super::service::{BrowserService, Inner};
use super::session::*;
use std::sync::Arc;
use tauri::AppHandle;

/// Origin metadata for one Core-initiated load attempt. Tests use it to
/// attribute driver-boundary observations to the R06 request/mount path.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone)]
pub(crate) struct LoadTrace {
    pub request_id: String,
    pub operation_id: String,
    pub source_window: String,
    pub origin: &'static str,
}

impl Default for LoadTrace {
    fn default() -> Self {
        Self {
            request_id: String::new(),
            operation_id: String::new(),
            source_window: String::new(),
            origin: "direct",
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct TestLoadRecord {
    pub tab_id: String,
    pub url: String,
    pub nav_id: u64,
    pub request_id: String,
    pub operation_id: String,
    pub source_window: String,
    pub origin: &'static str,
}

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
    let _ = apply_native_target(driver, window, native_target(group, active_id));
}

/// Ordinary native completion, failure and termination do not select a tab.
/// Keep their per-tab state updates, but do not replace or hide another
/// selected page as a side effect of a background callback.
pub(super) fn sync_document_event_tab(
    service: &Arc<BrowserService>,
    inner: &Inner,
    window: &str,
    group_id: &str,
    event_tab: &str,
) {
    let Some(group) = inner.session.group(group_id) else {
        return;
    };
    super::document_presentation::refresh_for_selected(
        &group.window_label,
        group.active_tab().map(|tab| tab.id.as_str()),
        window,
        event_tab,
        || {
            let transport = super::view_transport::inner_transport(service, inner);
            super::view_transport::sync_visible(transport.as_ref(), inner, window, group_id, None);
        },
    );
}

pub(super) fn native_target<'a>(group: &'a GroupState, active_id: Option<&str>) -> Option<&'a str> {
    active_id
        .and_then(|id| group.tabs.iter().find(|tab| tab.id == id))
        .or_else(|| group.active_tab())
        .filter(|tab| {
            tab.kind == TabKind::Web
                && tab.view_ready
                && !matches!(tab.phase, TabPhase::Failed | TabPhase::Crashed)
        })
        .map(|tab| tab.id.as_str())
}

pub(super) fn apply_native_target(
    driver: &super::driver::Driver,
    window: &str,
    target: Option<&str>,
) -> Result<(), BrowserError> {
    match target {
        Some(tab_id) => driver.show_tab(window, tab_id),
        None => driver.hide_window_views(window),
    }
}

/// Create the native view (if missing) and start loading the tab's pending or
/// committed URL. Returns `true` when the view is ready or no engine exists
/// (unit tests); on failure the tab is marked `failed` with the error.
pub(crate) fn load_tab_view(inner: &mut Inner, app: Option<&AppHandle>, tab_id: &str) -> bool {
    load_tab_view_traced(inner, app, tab_id, LoadTrace::default())
}

/// Same as [`load_tab_view`], with origin metadata recorded by the test
/// observer at the driver boundary. Failure keeps the pending target so Retry
/// and the error view can re-request it instead of claiming the page loaded.
pub(crate) fn load_tab_view_traced(
    inner: &mut Inner,
    app: Option<&AppHandle>,
    tab_id: &str,
    trace: LoadTrace,
) -> bool {
    let Some((group_index, tab_index)) = inner.session.locate_tab(tab_id) else {
        return false;
    };
    let (url, view_epoch) = {
        let tab = &mut inner.session.groups[group_index].tabs[tab_index];
        let url = tab
            .pending_url
            .clone()
            .or_else(|| tab.committed_url.clone())
            .unwrap_or_default();
        (url, tab.request_view_epoch())
    };
    #[cfg(test)]
    let nav_id = inner.session.groups[group_index].tabs[tab_index].nav_id;
    #[cfg(not(test))]
    let _ = &trace;
    // Fail closed before the engine boundary: a locked vault or closed route
    // gate marks the tab Failed with its error, keeps `pendingUrl` as the retry
    // target and never reaches `driver.ensure_view`.
    if let Err(error) = super::session_ops::require_route(inner) {
        return mark_load_failed(inner, tab_id, error);
    }
    #[cfg(test)]
    inner.session.load_schedule.test_loads.push(TestLoadRecord {
        tab_id: tab_id.to_string(),
        url: url.clone(),
        nav_id,
        request_id: trace.request_id.clone(),
        operation_id: trace.operation_id.clone(),
        source_window: trace.source_window.clone(),
        origin: trace.origin,
    });
    #[cfg(test)]
    if let Some(error) = inner.session.load_schedule.test_fail_next.take() {
        return mark_load_failed(inner, tab_id, error);
    }
    #[cfg(test)]
    if inner.session.load_schedule.test_ensure_success {
        if let Some(tab) = inner.session.tab_mut(tab_id) {
            tab.view_ready = true;
        }
        return true;
    }
    let Some(app) = app else {
        return true;
    };
    let Some(driver) = inner.driver.clone() else {
        return true;
    };
    let (window_label, zoom) = {
        let tab = &inner.session.groups[group_index].tabs[tab_index];
        (
            inner.session.groups[group_index].window_label.clone(),
            tab.zoom,
        )
    };
    let spec = ViewSpec {
        tab_id: tab_id.to_string(),
        window_label,
        url,
        zoom,
        view_epoch,
    };
    match driver.ensure_view(app, spec) {
        Ok(()) => {
            if let Some(tab) = inner.session.tab_mut(tab_id) {
                tab.view_ready = true;
            }
            true
        }
        Err(error) => mark_load_failed(inner, tab_id, error),
    }
}

fn mark_load_failed(inner: &mut Inner, tab_id: &str, error: BrowserError) -> bool {
    if let Some(tab) = inner.session.tab_mut(tab_id) {
        tab.phase = if error.code == ErrorCode::EngineCrashed {
            TabPhase::Crashed
        } else {
            TabPhase::Failed
        };
        tab.error = Some(error);
        tab.view_ready = false;
        // Keep pending_url as the retry target; never mark the page loaded.
    }
    false
}

pub(crate) fn record_closed(inner: &mut Inner, tab: &TabState) {
    if tab.kind != TabKind::Web {
        return;
    }
    if let Some(CheckpointTab::Web { url, title, .. }) = checkpoint_tab(tab) {
        if let Some(history) = inner.history.as_mut() {
            let _ =
                history.record_closed(&url, &title, tab.pinned, tab.zoom, super::store::now_ms());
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
    let mut tab = TabState::placeholder();
    tab.id = new_id("tab");
    if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
        eprintln!(
            "[browser-debug] placeholder reason=close-replacement group={group_id} tab={}",
            tab.id
        );
    }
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
/// available through the shared R06 scheduler/claim path.
impl BrowserService {
    pub(crate) fn start_pending_loads(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        group_id: &str,
    ) {
        super::session_load::start_pending_loads_for_group(self, inner, app, group_id);
    }
}
