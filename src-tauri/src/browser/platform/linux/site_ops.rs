//! Site-data clearing and the main-thread body of `ensure_view` / find clear.

use super::super::decide::{clamp_zoom, effective_layout};
use super::super::site::SitePaths;
use super::state::{self, PendingNav, with_state};
use super::view;
use super::{PlatformDriver, PlatformInner, SITE_CLEAR_TIMEOUT, not_found, run_on_main};
use crate::browser::driver::ViewSpec;
use crate::browser::model::BrowserError;
use gtk::prelude::*;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::AppHandle;
use webkit2gtk::WebViewExt;

impl PlatformDriver {
    pub fn clear_site_data(&self) -> Result<(), BrowserError> {
        let inner = self.inner.clone();
        let sites: SitePaths = state::site_paths(&inner);
        let Some(app) = inner.app() else {
            // No view has ever been created in this process; remove a stale
            // isolated directory from an earlier run.
            return sites.remove();
        };
        let start_inner = inner.clone();
        let started = run_on_main(&app, move || state::start_site_clear_on_main(&start_inner))
            .map_err(|_| BrowserError::unavailable("main-thread"))?;
        let Some(rx) = started else {
            // No WebKit context yet: nothing in memory, just remove the folder.
            return sites.remove();
        };
        let cleared = if gtk::is_initialized_main_thread() {
            // Direct main-thread caller (tests): pump the default main context
            // while waiting for WebKit's async clear callback.
            let deadline = Instant::now() + SITE_CLEAR_TIMEOUT;
            loop {
                match rx.try_recv() {
                    Ok(ok) => break ok,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break false,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                if Instant::now() >= deadline {
                    break false;
                }
                let _ = gtk::glib::MainContext::default().iteration(false);
                std::thread::sleep(Duration::from_millis(5));
            }
        } else {
            rx.recv_timeout(SITE_CLEAR_TIMEOUT).unwrap_or(false)
        };
        if !cleared {
            // The retry marker remains set by Core; never delete a live
            // manager's store after a failed WebKit clear.
            return Err(BrowserError::storage("site-clear"));
        }
        let idle_inner = inner.clone();
        let dropped = run_on_main(&app, move || state::drop_context_if_idle(&idle_inner))
            .map_err(|_| BrowserError::unavailable("main-thread"))?;
        if dropped {
            // The context (and its CookieManager backing SQLite file) is gone;
            // safe to remove the isolated profile directory now.
            sites.remove()?;
        }
        // With views still mounted the WebKit-managed store is cleared through
        // the live manager, but its backing file is intentionally not unlinked:
        // deleting it underneath WebKit could let old in-memory state be
        // flushed back and resurrect a login. A later clear (or restart) starts
        // from the cleared store.
        Ok(())
    }
}

impl state::ViewRuntime {
    /// The same native binding owns downloads and local proxy challenges.
    /// Once invalidated, a view cannot be rebound to another route in place:
    /// delayed work from the old page would inherit the new authority.
    pub(super) fn reusable_on_route(&self, driver: u64, tab: &str, route: Option<&str>) -> bool {
        !self.document_guard.quarantined()
            && route.is_some_and(|key| {
                self.document_guard
                    .download_binding()
                    .is_some_and(|binding| {
                        binding.view_id() == self.view_id
                            && binding.matches(driver, tab, &self.window_label, key)
                    })
            })
    }
}

/// `load_uri` happens after the state borrow is released.
pub(super) fn ensure_view_main(
    inner: Arc<PlatformInner>,
    app: AppHandle,
    spec: ViewSpec,
) -> Result<(), BrowserError> {
    state::ensure_window(&inner, &app, &spec.window_label)?;
    state::ensure_context(&inner)?;
    inner.admit_sandbox()?;
    // Re-check the gate on the main thread: a concurrent `block_network` may
    // have closed the route between the driver's entry check and this closure.
    let blocked = with_state(inner.id, |state| state.network_blocked);
    if blocked {
        return Err(super::proxy_failed("route-blocked"));
    }
    let tab_id = spec.tab_id.clone();
    let window_label = spec.window_label.clone();
    let url = spec.url.clone();
    let load = with_state(
        inner.id,
        |state| -> Result<Option<(webkit2gtk::WebView, String)>, BrowserError> {
            // Existing view: rebuild when crashed, otherwise idempotently update
            // zoom and navigate only if a different URL was requested.
            if let Some(existing) = state.views.get(&tab_id) {
                let crashed = existing.runtime().crashed;
                let route = state.context.as_ref().map(|ctx| ctx.route_key.as_str());
                let reusable = existing
                    .runtime()
                    .reusable_on_route(inner.id, &tab_id, route);
                let current_epoch = existing.runtime().view_epoch;
                if spec.view_epoch < current_epoch {
                    return Err(BrowserError::stale_owner("view-epoch"));
                }
                let epoch_changed = current_epoch != spec.view_epoch;
                if existing.window_label() != window_label {
                    return Err(BrowserError::stale_owner("tab-window"));
                }
                if !crashed && reusable {
                    let zoom = clamp_zoom(spec.zoom)?;
                    existing.view.set_zoom_level(zoom);
                    {
                        let mut runtime = existing.runtime_mut();
                        runtime.zoom = zoom;
                        if epoch_changed {
                            runtime.view_epoch = spec.view_epoch;
                            runtime.active_epoch = None;
                            runtime.history.clear_selection();
                            runtime.pending_nav = None;
                            runtime.failed_load = false;
                        }
                    }
                    if !url.trim().is_empty() {
                        let same = !epoch_changed && {
                            let runtime = existing.runtime();
                            runtime.uri == url
                                || runtime
                                    .pending_nav
                                    .as_ref()
                                    .is_some_and(|pending| pending.uri == url)
                        };
                        if !same {
                            existing.runtime_mut().history.clear_selection();
                            existing.runtime_mut().document_guard.prepare_web();
                            existing
                                .runtime_mut()
                                .document_guard
                                .development_origin
                                .issue(&url);
                            existing.runtime_mut().pending_nav = Some(PendingNav {
                                uri: url.clone(),
                                method: Some("GET".into()),
                                user_gesture: false,
                                is_redirect: false,
                            });
                            existing.runtime_mut().failed_load = false;
                            return Ok(Some((existing.view.clone(), url.clone())));
                        }
                    }
                    return Ok(None);
                }
            }
            // Remove a crashed/quarantined (or stale) view before rebuilding.
            // Retire it before any synchronous teardown signal can fire.
            if let Some(stale) = state.views.remove(&tab_id) {
                stale.retire();
                stale.intentional.set(true);
                if let Some(parent) = stale.view.parent() {
                    if let Some(fixed) = parent.downcast_ref::<gtk::Fixed>() {
                        fixed.remove(&stale.view);
                    }
                }
                stale.view.stop_loading();
                if let Ok(mut keys) = inner.view_keys.lock() {
                    keys.retain(|_, value| value != &tab_id);
                }
            }
            let context = state
                .context
                .as_ref()
                .ok_or_else(|| BrowserError::unavailable("context"))?;
            let entry =
                view::build_view(&inner, &context.context, &spec, context.route_key.clone())?;
            let view = entry.view.clone();
            state.views.insert(tab_id.clone(), entry);
            if let Some(window) = state.windows.get_mut(&window_label) {
                if !window.tabs.contains(&tab_id) {
                    window.tabs.push(tab_id.clone());
                }
            } else {
                if let Some(entry) = state.views.remove(&tab_id) {
                    entry.retire();
                    entry.intentional.set(true);
                }
                return Err(not_found("window"));
            }
            // New views are parented to the window's GtkFixed while hidden and
            // shown only by `show_tab`. Position them at the current layout (or a
            // 1x1 offscreen default) so a later `show_tab` only needs `move_`.
            if let Some(window) = state.windows.get(&window_label) {
                let offset = window
                    .shell_view
                    .as_ref()
                    .and_then(|shell| shell.translate_coordinates(&window.overlay, 0, 0))
                    .unwrap_or((0, 0));
                let layout = inner
                    .layouts
                    .lock()
                    .ok()
                    .and_then(|layouts| layouts.get(&window_label).cloned());
                let (x, y, width, height) =
                    effective_layout(layout.as_ref(), window.mapped, window.iconified)
                        .unwrap_or((0, 0, 1, 1));
                view.set_size_request(width, height);
                window.fixed.put(&view, x + offset.0, y + offset.1);
                view.hide();
            }
            inner.set_active_tab(&tab_id);
            if !url.trim().is_empty() {
                if let Some(entry) = state.views.get(&tab_id) {
                    entry
                        .runtime_mut()
                        .document_guard
                        .development_origin
                        .issue(&url);
                    entry.runtime_mut().pending_nav = Some(PendingNav {
                        uri: url.clone(),
                        method: Some("GET".into()),
                        user_gesture: false,
                        is_redirect: false,
                    });
                }
                return Ok(Some((view, url)));
            }
            Ok(None)
        },
    )?;
    if let Some((view, url)) = load {
        view.load_uri(&url);
    }
    Ok(())
}

pub(super) fn clear_find_main(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
) -> Result<(), BrowserError> {
    let target = with_state(
        inner.id,
        |state| -> Result<
            Option<(
                webkit2gtk::WebView,
                std::rc::Rc<std::cell::RefCell<state::ViewRuntime>>,
            )>,
            BrowserError,
        > {
            let Some(entry) = state.views.get(tab_id) else {
                return Err(not_found("tab"));
            };
            Ok(Some((entry.view.clone(), entry.runtime.clone())))
        },
    )?;
    if let Some((view, runtime)) = target {
        view::clear_find(&view, &runtime, inner, tab_id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::state::ViewRuntime;

    #[test]
    fn route_change_requires_fresh_view_without_reviving_the_previous_binding() {
        let mut view = ViewRuntime::new("main", 1.0, 3);
        view.document_guard
            .bind_download(7, view.view_id, "tab", "main", "proxy:one".into());
        let original = view.document_guard.download_binding().unwrap();
        assert!(view.reusable_on_route(7, "tab", Some("proxy:one")));
        assert!(!view.reusable_on_route(7, "tab", Some("proxy:two")));
        assert!(!view.reusable_on_route(7, "other", Some("proxy:one")));
        assert!(!view.reusable_on_route(7, "tab", None));
        view.document_guard.invalidate_download();
        assert!(!view.reusable_on_route(7, "tab", Some("proxy:one")));
        let mut fresh = ViewRuntime::new("main", 1.0, 4);
        fresh
            .document_guard
            .bind_download(7, fresh.view_id, "tab", "main", "proxy:two".into());
        assert!(fresh.reusable_on_route(7, "tab", Some("proxy:two")));
        assert!(!original.is_live());
    }
}
