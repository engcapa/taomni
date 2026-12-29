//! No operation accepts a storage row ID, vault reference or arbitrary probe
//! destination. Only the packaged, trusted main shell may edit or test.
use super::{writes::Writes, *};
use crate::{
    state::AppState,
    terminal::network::{NetworkSettings, establish_transport},
};
use tauri::{AppHandle, Manager, State, WebviewWindow};

fn access<T>(
    state: &AppState,
    db: &rusqlite::Connection,
    caller: &str,
    area: Area,
    apply: impl FnOnce(&mut Book, Owner, &AppProxyConfig) -> Result<T, String>,
) -> Result<T, String> {
    if area == Area::Application {
        super::super::legacy_application::edit(state, db, caller, apply)
    } else {
        state
            .core
            .browser
            .with_editor(caller, db, area, true, |book, owner, base, _| {
                apply(book, owner, base)
            })
    }
}

fn owner<'a>(app: &AppHandle, w: &'a WebviewWindow) -> Result<&'a str, String> {
    if app.get_webview_window(w.label()).is_some()
        && crate::windowing::origin::main_shell_allowed(app, w)
    {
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
        access(&state, db, who, area, |b, o, c| {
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
        access(&state, db, who, area, |b, o, c| {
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
        access(&state, db, who, area, |b, o, c| {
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
        let mut p = access(&state, db, who, area, |book, owner, base| {
            book.plan(&owner, base, &edit)
        })?;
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
    // A successful socket cannot validate a draft retired while the probe ran.
    let who = owner(&app, &window)?;
    state_db(&state, |db| {
        access(&state, db, who, area, |book, owner, base| {
            book.plan(&owner, base, &edit).map(|_| ())
        })
    })?;
    Ok(format!("OK ({}ms)", start.elapsed().as_millis()))
}
fn session_error(error: rusqlite::Error) -> &'static str {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    match error.sqlite_error_code() {
        Some(DatabaseBusy | DatabaseLocked) => "proxy-session-busy",
        _ => "proxy-session-save",
    }
}

#[cfg(test)]
#[test]
fn session_failure_distinguishes_retryable_contention_without_database_details() {
    use rusqlite::{Error, ffi};
    for code in [ffi::SQLITE_BUSY, ffi::SQLITE_LOCKED] {
        let failure = Error::SqliteFailure(ffi::Error::new(code), Some("fixture detail".into()));
        assert_eq!(session_error(failure), "proxy-session-busy");
    }
    let other = Error::SqliteFailure(
        ffi::Error::new(ffi::SQLITE_FULL),
        Some("fixture path".into()),
    );
    assert_eq!(session_error(other), "proxy-session-save");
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
    let _transition = state.core.vault_transition.lock().await;
    let who = owner(&app, &window)?;
    state_db(&state, |db| {
        access(&state, db, who, area, |b, o, c| {
            let p = b.plan(&o, c, &edit)?;
            if p.config.mode != "manual" || p.config.host.is_empty() {
                return Err("proxy-manual-required".into());
            }
            let v = &p.config;
            b.share_session(&o, c, &edit.edit_id, v, |id| {
                let mut writes = if area == Area::Application {
                    Writes::application(&state.core.vault, p.secret.clone())?
                } else {
                    Writes::prepare(&state.core.vault, p.secret.clone())?
                };
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64;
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
                crate::session::db::save_session(db, &record).map_err(session_error)?;
                writes.keep();
                Ok(())
            })
        })
    })
}
