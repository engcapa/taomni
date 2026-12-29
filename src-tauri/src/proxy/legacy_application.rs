//! Removable legacy consumer adapter. The application editor and storage are
//! owned by Core. Only live Browser owners may restrict an edit or demand a
//! leave review. Never initialize an identity to inspect a global setting.
use super::{
    AppProxyConfig,
    editor::{self, Book, Edit, Owner, View, application::Application},
};
use crate::{
    browser::model::{BrowserError, BrowserLeaveRequirement},
    state::AppState,
    windowing::origin::{local_origin_allowed, main_shell_allowed},
};
use rusqlite::Connection;
use tauri::{AppHandle, Manager, WebviewWindow};

pub(super) fn project(
    state: &AppState,
    app: &AppHandle,
    window: &WebviewWindow,
) -> Result<View, String> {
    let caller = window.label();
    if !crate::browser::commands::control_shell_label(caller)
        || app.get_webview_window(caller).is_none()
        || !local_origin_allowed(app, window)
    {
        return Err("proxy-editor-owner".into());
    }
    state.core.browser.sync_generation();
    editor::state_db(state, |db| {
        let rt = &state.core.browser;
        let _guard = rt.proxy_transition();
        let core = Application::from_state(state, db);
        let eligible = rt.application_editor_locked(caller, core.generation)?;
        if caller == "main" {
            core.project(caller, eligible)
        } else {
            core.readonly()
        }
    })
}

/// Credentials, session selection and the connectivity test use exactly the
/// same authority as a write, without taking a Browser editor capability.
pub(super) fn edit<T>(
    state: &AppState,
    db: &Connection,
    caller: &str,
    apply: impl FnOnce(&mut Book, Owner, &AppProxyConfig) -> Result<T, String>,
) -> Result<T, String> {
    let rt = &state.core.browser;
    rt.sync_generation();
    let _guard = rt.proxy_transition();
    let core = Application::from_state(state, db);
    if !rt.application_editor_locked(caller, core.generation)? {
        return Err("proxy-editor-owner".into());
    }
    core.edit(caller, apply)
}

pub(crate) fn preflight(
    state: &AppState,
    db: &Connection,
    caller: &str,
    next: Option<&Edit>,
    expected: Option<&Edit>,
) -> Result<Option<BrowserLeaveRequirement>, BrowserError> {
    let rt = &state.core.browser;
    rt.sync_generation();
    let _guard = rt.proxy_transition();
    let core = Application::from_state(state, db);
    if !rt
        .application_editor_locked(caller, core.generation)
        .map_err(BrowserError::policy_denied)?
    {
        return Err(BrowserError::policy_denied("proxy-editor-owner"));
    }
    let resolve = |edit: &Edit| {
        core.propose(caller, edit)
            .map(|p| p.next)
            .map_err(BrowserError::policy_denied)
    };
    let target = next.map(resolve).transpose()?;
    let original = expected.map(resolve).transpose()?;
    rt.proxy_preflight_locked(
        caller,
        db,
        target.as_ref(),
        original.as_ref(),
        &core.path,
        next.map(|edit| edit.edit_id.as_str()).unwrap_or_default(),
    )
}

pub(super) fn save(
    state: &AppState,
    app: &AppHandle,
    window: &WebviewWindow,
    edit: &Edit,
    approval_token: Option<&str>,
) -> Result<View, String> {
    if !main_shell_allowed(app, window) || app.get_webview_window("main").is_none() {
        return Err("proxy-editor-owner".into());
    }
    let rt = &state.core.browser;
    rt.sync_generation();
    editor::state_db(state, |db| {
        let guard = rt.proxy_transition();
        let core = Application::from_state(state, db);
        if !rt.application_editor_locked("main", core.generation)? {
            return Err("proxy-editor-owner".into());
        }
        let proposal = core.propose("main", edit)?;
        let committed = rt.with_proxy_review_locked(
            "main",
            db,
            &proposal.next,
            &core.path,
            &edit.edit_id,
            approval_token,
            || core.commit("main", edit, &proposal),
        )?;
        drop(guard);
        if committed.changed {
            rt.on_app_proxy_changed(db, &state.core.vault, app);
        }
        Ok(committed.view)
    })
}
