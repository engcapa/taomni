//! Transitional bridge: keep existing owner veto and atomic review of every
//! live legacy view until TASK-01G retires the old runtime. The Core application
//! transaction owns credential rollback; no raw edit can skip this review.
use super::{application_change, default_app_proxy_path, editor};
use crate::state::AppState;
use tauri::{AppHandle, WebviewWindow};

pub(super) fn project(
    state: &AppState,
    app: &AppHandle,
    window: &WebviewWindow,
) -> Result<editor::View, String> {
    if !crate::browser::commands::control_shell_label(window.label())
        || !crate::windowing::origin::local_origin_allowed(app, window)
    {
        return Err("proxy-editor-owner".into());
    }
    state.core.browser.sync_generation();
    editor::runtime::state_db(state, |db| {
        editor::runtime::project(
            &state.core.browser,
            db,
            window.label(),
            editor::Area::Application,
        )
    })
}

pub(super) fn save(
    state: &AppState,
    app: &AppHandle,
    config: &editor::Edit,
    approval_token: Option<&str>,
) -> Result<editor::View, String> {
    state.core.browser.sync_generation();
    editor::runtime::state_db(state, |db| {
        let rt = &state.core.browser;
        let area = editor::Area::Application;
        // One transition covers editor validation, materialization, recheck,
        // approved persistence and rollback. Never unlock between them.
        let guard = rt.proxy_transition();
        let planned =
            rt.with_editor_locked("main", db, area, true, |b, o, c, _| b.plan(&o, c, config))?;
        let changed = application_change::commit_planned(&state.core.vault, planned, |approved| {
            rt.save_proxy_locked(
                "main",
                db,
                approved,
                &default_app_proxy_path(),
                approval_token,
            )
        })?;
        drop(guard);
        if changed {
            rt.on_app_proxy_changed(db, &state.core.vault, app)
        }
        editor::runtime::project(rt, db, "main", area)
    })
}
