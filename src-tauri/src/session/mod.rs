pub mod db;
pub mod import;
pub mod import_secrets;
pub mod models;
pub mod resume;

use crate::state::AppState;
use models::{BookmarkTarget, SessionConfig, SessionGroup};
use tauri::{AppHandle, Manager, State};

#[tauri::command]
pub async fn list_sessions(
    group: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<SessionConfig>, String> {
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    db::list_sessions(&db, group.as_deref()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_session(id: String, state: State<'_, AppState>) -> Result<SessionConfig, String> {
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    db::get_session(&db, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_session(
    config: SessionConfig,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if config.session_type == models::SessionType::Mail {
        return tokio::task::spawn_blocking(move || {
            crate::mail::storage::save_mail_session(&app.state::<AppState>(), &config)
        })
        .await
        .map_err(|e| format!("Save mail storage task failed: {e}"))?;
    }
    let _publication = crate::links::page::before_session_write(&state, &app, &config.id)?;
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    db::save_session(&db, &config).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_session(
    id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _publication = crate::links::page::before_session_write(&state, &app, &id)?;
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    db::delete_session(&db, &id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn mark_session_connected(
    id: String,
    bookmark: Option<BookmarkTarget>,
    state: State<'_, AppState>,
) -> Result<i64, String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs() as i64;
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    let updated =
        db::record_connection(&db, &id, ts, bookmark.as_ref()).map_err(|e| e.to_string())?;
    Ok(if updated { ts } else { 0 })
}

#[tauri::command]
pub async fn list_session_groups(state: State<'_, AppState>) -> Result<Vec<SessionGroup>, String> {
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    db::list_groups(&db).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_session_group(
    group: SessionGroup,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    db::save_group(&db, &group).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_session_group(id: String, state: State<'_, AppState>) -> Result<(), String> {
    let db = state.core.db.lock().map_err(|e| e.to_string())?;
    db::delete_group(&db, &id).map_err(|e| e.to_string())
}
