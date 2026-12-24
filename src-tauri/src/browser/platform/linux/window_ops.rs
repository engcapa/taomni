//! Window-level native operations: layout, tab visibility, focus, cross-window
//! live move (reparenting the WebKit widget) and view/window destruction.

use super::super::decide::WindowLayout;
use super::state::{self, with_state};
use super::{PlatformDriver, not_found, run_on_main};
use crate::browser::model::{BrowserError, BrowserRect};
use gtk::prelude::*;
use webkit2gtk::WebViewExt;

impl PlatformDriver {
    pub fn focus(&self, window_label: &str, tab_id: Option<&str>) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.app()?;
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let tab = tab_id.map(str::to_string);
        run_on_main(&app, move || -> Result<(), BrowserError> {
            with_state(inner.id, |state| -> Result<(), BrowserError> {
                let Some(window) = state.windows.get(&label) else {
                    return Err(not_found("window"));
                };
                match tab {
                    Some(tab) => {
                        let Some(entry) = state.views.get(&tab) else {
                            return Err(not_found("tab"));
                        };
                        if entry.window_label() != label {
                            return Err(BrowserError::stale_owner("tab-window"));
                        }
                        let remote = label == crate::browser::service::REMOTE_HOST_LABEL;
                        if remote
                            && (!entry.view.is_mapped()
                                || state::live_document_epoch(&entry.runtime, &entry.retired)
                                    .is_none())
                        {
                            return Err(BrowserError::stale_owner("remote-document"));
                        }
                        inner.set_active_tab(&tab);
                        if entry.view.is_visible() {
                            let widget: &gtk::Widget = entry.view.upcast_ref();
                            entry.view.grab_focus();
                            window.gtk_window.set_focus(Some(widget));
                        }
                        if remote
                            && (!entry.view.has_focus()
                                || state::live_document_epoch(&entry.runtime, &entry.retired)
                                    .is_none())
                        {
                            return Err(BrowserError::unavailable("remote-focus"));
                        }
                        Ok(())
                    }
                    None => {
                        match window.shell_view.as_ref() {
                            Some(shell) => {
                                let widget: &gtk::Widget = shell.upcast_ref();
                                shell.grab_focus();
                                window.gtk_window.set_focus(Some(widget));
                            }
                            None => {
                                window.gtk_window.set_focus(Option::<&gtk::Widget>::None);
                            }
                        }
                        Ok(())
                    }
                }
            })
        })?
    }

    pub fn set_window_layout(
        &self,
        window_label: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError> {
        let inner = self.inner.clone();
        if let Ok(mut layouts) = inner.layouts.lock() {
            layouts.insert(window_label.to_string(), WindowLayout { rect, visible });
        }
        let Some(app) = inner.app() else {
            // Layout can arrive before the window exists/attaches; stored for
            // the next `ensure_view` / `show_tab`.
            return Ok(());
        };
        let label = window_label.to_string();
        run_on_main(&app, move || {
            with_state(inner.id, |state| {
                state::apply_window_visibility(&inner, state, &label);
            });
        })
    }

    pub fn show_tab(&self, window_label: &str, tab_id: &str) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.app()?;
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let tab = tab_id.to_string();
        run_on_main(&app, move || -> Result<(), BrowserError> {
            with_state(inner.id, |state| -> Result<(), BrowserError> {
                if !state.windows.contains_key(&label) {
                    return Err(not_found("window"));
                }
                let Some(entry) = state.views.get(&tab) else {
                    return Err(not_found("tab"));
                };
                if entry.window_label() != label {
                    return Err(BrowserError::stale_owner("tab-window"));
                }
                if entry.runtime().document_guard.quarantined() {
                    return Err(not_found("tab"));
                }
                if let Some(window) = state.windows.get_mut(&label) {
                    window.suppressed = false;
                    window.active_tab = Some(tab.clone());
                }
                inner.set_active_tab(&tab);
                state::apply_window_visibility(&inner, state, &label);
                Ok(())
            })
        })?
    }

    pub fn hide_window_views(&self, window_label: &str) -> Result<(), BrowserError> {
        let Some(app) = self.inner.app() else {
            return Ok(());
        };
        let inner = self.inner.clone();
        let label = window_label.to_string();
        run_on_main(&app, move || {
            with_state(inner.id, |state| {
                let Some(window) = state.windows.get_mut(&label) else {
                    return;
                };
                window.suppressed = true;
                let tabs = window.tabs.clone();
                for tab in tabs {
                    if let Some(entry) = state.views.get(&tab) {
                        if entry.view.is_visible() {
                            entry.view.hide();
                        }
                    }
                }
            });
        })
    }

    pub fn move_views(
        &self,
        tab_ids: &[String],
        target_window: &str,
        rect: BrowserRect,
        visible: bool,
    ) -> Result<(), BrowserError> {
        self.ensure_available()?;
        let app = self.app()?;
        let inner = self.inner.clone();
        let tabs: Vec<String> = tab_ids.to_vec();
        let target = target_window.to_string();
        if let Ok(mut layouts) = inner.layouts.lock() {
            layouts.insert(
                target.clone(),
                WindowLayout {
                    rect: rect.clone(),
                    visible,
                },
            );
        }
        let main_app = app.clone();
        run_on_main(&app, move || -> Result<(), BrowserError> {
            // Ensure the target window overlay exists (when already on the
            // main thread this runs inline; otherwise the closure runs on it).
            state::ensure_window(&inner, &main_app, &target)?;
            with_state(inner.id, |state| -> Result<(), BrowserError> {
                // Validate every tab before mutating so a bad id leaves all
                // views in place.
                for tab in &tabs {
                    let Some(entry) = state.views.get(tab) else {
                        return Err(not_found("tab"));
                    };
                    if !state.windows.contains_key(&entry.window_label()) {
                        return Err(BrowserError::stale_owner("window"));
                    }
                }
                let Some(target_entry) = state.windows.get(&target) else {
                    return Err(not_found("window"));
                };
                let target_fixed = target_entry.fixed.clone();
                let target_layout = WindowLayout { rect, visible };
                let target_effective = super::super::decide::effective_layout(
                    Some(&target_layout),
                    target_entry.mapped && !target_entry.suppressed,
                    target_entry.iconified,
                );
                let target_offset = target_entry
                    .shell_view
                    .as_ref()
                    .and_then(|shell| shell.translate_coordinates(&target_entry.overlay, 0, 0))
                    .unwrap_or((0, 0));
                let mut source_windows: Vec<String> = Vec::new();
                for tab in &tabs {
                    let Some(entry) = state.views.get(tab) else {
                        continue;
                    };
                    let source = entry.window_label();
                    if source == target {
                        // Re-applying layout within the same window: just keep
                        // the view where it is; Core selects the tab next.
                        entry.view.hide();
                        continue;
                    }
                    if !source_windows.contains(&source) {
                        source_windows.push(source.clone());
                    }
                    if let Some(parent) = entry.view.parent() {
                        if let Some(fixed) = parent.downcast_ref::<gtk::Fixed>() {
                            fixed.remove(&entry.view);
                        }
                    }
                    let (x, y, width, height) = target_effective.unwrap_or((0, 0, 1, 1));
                    entry.view.set_size_request(width, height);
                    target_fixed.put(&entry.view, x + target_offset.0, y + target_offset.1);
                    entry.view.set_no_show_all(true);
                    entry.view.hide();
                    let mut runtime = entry.runtime_mut();
                    runtime.document_guard.transfer_download_owner(&target);
                    runtime.window_label = target.clone();
                }
                // Update tab ownership after validation/move.
                for tab in &tabs {
                    for window in state.windows.values_mut() {
                        if window.tabs.iter().any(|existing| existing == tab) {
                            window.tabs.retain(|existing| existing != tab);
                            if window.active_tab.as_deref() == Some(tab.as_str()) {
                                window.active_tab = None;
                            }
                        }
                    }
                    if let Some(window) = state.windows.get_mut(&target) {
                        if !window.tabs.contains(tab) {
                            window.tabs.push(tab.clone());
                        }
                    }
                }
                if let Some(window) = state.windows.get_mut(&target) {
                    window.suppressed = false;
                    window.active_tab = None;
                }
                if let Some(first) = tabs.first() {
                    inner.set_active_tab(first);
                }
                for source in source_windows {
                    state::apply_window_visibility(&inner, state, &source);
                }
                state::apply_window_visibility(&inner, state, &target);
                Ok(())
            })
        })?
    }

    pub fn destroy_view(&self, tab_id: &str) {
        let _ = self.destroy_view_checked(tab_id, None);
    }

    pub(crate) fn destroy_rejected_view(
        &self,
        tab_id: &str,
        token: u64,
    ) -> Result<bool, BrowserError> {
        self.destroy_view_checked(tab_id, Some(token))
    }

    fn destroy_view_checked(&self, tab_id: &str, token: Option<u64>) -> Result<bool, BrowserError> {
        let app = self.app()?;
        let inner = self.inner.clone();
        let tab = tab_id.to_string();
        run_on_main(&app, move || {
            let removed = with_state(inner.id, |state| -> Option<state::ViewEntry> {
                if let Some(token) = token {
                    if !state
                        .views
                        .get(&tab)?
                        .runtime()
                        .document_guard
                        .matches(token)
                    {
                        return None;
                    }
                }
                let entry = state.views.remove(&tab)?;
                // Retire before any synchronous native stop/destroy callback.
                entry.retire();
                entry.intentional.set(true);
                for window in state.windows.values_mut() {
                    window.tabs.retain(|existing| existing != &tab);
                    if window.active_tab.as_deref() == Some(tab.as_str()) {
                        window.active_tab = None;
                    }
                }
                if let Some(parent) = entry.view.parent() {
                    if let Some(fixed) = parent.downcast_ref::<gtk::Fixed>() {
                        fixed.remove(&entry.view);
                    }
                }
                if entry.view.is_visible() {
                    entry.view.hide();
                }
                entry.view.stop_loading();
                if let Ok(mut keys) = inner.view_keys.lock() {
                    keys.retain(|_, value| value != &tab);
                }
                Some(entry)
            });
            if removed.is_some() {
                inner.clear_active_tab(&tab);
                drop(removed);
                true
            } else {
                false
            }
        })
    }

    pub fn destroy_window(&self, window_label: &str) {
        let Some(app) = self.inner.app() else {
            return;
        };
        let inner = self.inner.clone();
        let label = window_label.to_string();
        let _ = run_on_main(&app, move || {
            let (window, views) = state::remove_window_entry(&inner, &label);
            let removed_tabs: Vec<String> = views
                .iter()
                .map(|entry| entry.runtime.borrow().window_label.clone())
                .collect();
            let _ = removed_tabs;
            for entry in &views {
                entry.intentional.set(true);
                if let Some(parent) = entry.view.parent() {
                    if let Some(fixed) = parent.downcast_ref::<gtk::Fixed>() {
                        fixed.remove(&entry.view);
                    }
                }
                entry.view.stop_loading();
            }
            if let Ok(mut layouts) = inner.layouts.lock() {
                layouts.remove(&label);
            }
            drop(views);
            drop(window);
        });
        if let Ok(mut slot) = self.inner.last_active_tab.lock() {
            // The removed window's active tab may have been the last active one;
            // a stale pointer is only used as a download attribution fallback.
            if slot.as_deref().is_some_and(|tab| {
                !self
                    .inner
                    .view_keys
                    .lock()
                    .map(|keys| keys.values().any(|value| value == tab))
                    .unwrap_or(false)
            }) {
                *slot = None;
            }
        }
    }
}
