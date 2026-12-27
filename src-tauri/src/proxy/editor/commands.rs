//! No operation accepts a storage row ID, vault reference or arbitrary probe
//! destination. Only the packaged, trusted main shell may edit or test.
use super::{
    runtime::{planned, state_db},
    writes::Writes,
    *,
};
use crate::{
    state::AppState,
    terminal::network::{NetworkSettings, establish_transport},
};
use tauri::{AppHandle, State, WebviewWindow};
fn owner<'a>(app: &AppHandle, w: &'a WebviewWindow) -> Result<&'a str, String> {
    if crate::windowing::origin::main_shell_allowed(app, w) {
        Ok(w.label())
    } else {
        Err("proxy-editor-owner".into())
    }
}
#[tauri::command]
pub async fn proxy_editor_options(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    area: Area,
    edit_id: String,
) -> Result<Vec<OptionRow>, String> {
    let who = owner(&app, &window)?;
    state_db(&state, |db| {
        let mut q=db.prepare("SELECT id,name,host,port FROM sessions WHERE session_type='Proxy' ORDER BY name,id LIMIT 513").map_err(|_|"proxy-options")?;
        let rows = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|_| "proxy-options")?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "proxy-options")?;
        state
            .core
            .browser
            .with_editor(who, db, area, true, |b, o, c, _| {
                b.options(&o, c, &edit_id, rows)
            })
    })
}
#[tauri::command]
pub async fn proxy_editor_stage(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    area: Area,
    edit_id: String,
    password: String,
) -> Result<String, String> {
    let who = owner(&app, &window)?;
    state_db(&state, |db| {
        state
            .core
            .browser
            .with_editor(who, db, area, true, |b, o, c, _| {
                b.stage(&o, c, &edit_id, password)
            })
    })
}
#[tauri::command]
pub async fn proxy_editor_discard(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    area: Area,
    edit_id: String,
    change: String,
) -> Result<(), String> {
    let who = owner(&app, &window)?;
    state_db(&state, |db| {
        state
            .core
            .browser
            .with_editor(who, db, area, true, |b, o, c, _| {
                b.discard(&o, c, &edit_id, &change)
            })
    })
}
#[tauri::command]
pub async fn proxy_editor_test(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    area: Area,
    edit: Edit,
) -> Result<String, String> {
    let who = owner(&app, &window)?;
    let p = state_db(&state, |db| {
        let mut p = planned(&state.core.browser, db, who, area, &edit)?;
        p.config.enabled = true;
        if let Some(secret) = p.secret {
            p.config.password_ref.clear();
            let mut proxy =
                super::super::resolve_strict_with_db(&p.config, Some(db), Some(&state.core.vault))
                    .map_err(|_| "proxy-unavailable")?
                    .ok_or("proxy-not-configured")?;
            // A staged manual entry cannot override a saved session's authentication.
            if p.config.mode == "manual" {
                proxy.password = (*secret.value).to_string()
            }
            Ok(proxy)
        } else {
            super::super::resolve_strict_with_db(&p.config, Some(db), Some(&state.core.vault))
                .map_err(|_| "proxy-unavailable".to_string())?
                .ok_or_else(|| "proxy-not-configured".to_owned())
        }
    })?;
    let ns = NetworkSettings {
        proxy_kind: p.kind,
        proxy_host: p.host,
        proxy_port: p.port,
        proxy_user: p.username,
        proxy_pass: p.password,
        ..Default::default()
    };
    let dest = if area == Area::Application {
        "www.google.com"
    } else {
        "www.bing.com"
    };
    let start = std::time::Instant::now();
    // Connectivity only to the pre-existing test site, never a renderer target.
    let stream = establish_transport(dest, 443, Some(&ns))
        .await
        .map_err(|_| "proxy-test-failed")?;
    drop(stream);
    Ok(format!("OK ({}ms)", start.elapsed().as_millis()))
}
#[tauri::command]
pub async fn proxy_editor_save_session(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    area: Area,
    edit: Edit,
) -> Result<String, String> {
    use crate::session::models::{AuthMethod, SessionConfig, SessionType};
    let who = owner(&app, &window)?;
    state_db(&state, |db| {
        state
            .core
            .browser
            .with_editor(who, db, area, true, |b, o, c, _| {
                let p = b.plan(&o, c, &edit)?;
                if p.config.mode != "manual" || p.config.host.is_empty() {
                    return Err("proxy-manual-required".into());
                }
                let v = &p.config;
                b.share_session(&o, c, &edit.edit_id, v, |id| {
                    let mut writes = Writes::prepare(&state.core.vault, p.secret.clone())?;
                    let now = crate::browser::store::now_ms() as i64 / 1000;
                    let record = SessionConfig {
                        id: id.into(),
                        name: format!("{} {}:{}", v.kind.to_uppercase(), v.host, v.port),
                        session_type: SessionType::Proxy,
                        group_path: None,
                        host: v.host.clone(),
                        port: v.port,
                        username: (!v.username.is_empty()).then(|| v.username.clone()),
                        auth_method: AuthMethod::Password,
                        options_json:
                            serde_json::json!({"proxyKind":v.kind,"passwordRef":v.password_ref})
                                .to_string(),
                        created_at: now,
                        updated_at: now,
                        last_connected_at: None,
                        sort_order: 0,
                    };
                    crate::session::db::save_session(db, &record)
                        .map_err(|_| "proxy-session-save")?;
                    writes.keep();
                    Ok(())
                })
            })
    })
}
