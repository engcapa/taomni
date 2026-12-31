//! Dedicated worker operations keep their existing main-window IPC names.
use super::{AppState, State, WebviewWindow};

#[tauri::command]
pub(crate) async fn orchestration_workbook_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::workbook::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::workbook::execute(owner, window, request)
        .await
        .map_err(|_| "orch.error.sessionReadUnavailable".into())
}

// Strict, disjoint envelopes. The owner operation neither accepts a
// Worker session command nor exposes a database projection.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum DatabaseEndpoint {
    #[cfg(unix)]
    Owner(crate::orchestration::sqlite_object_service::owner::Request),
    Session(crate::orchestration::worker_sessions::Request),
}

#[tauri::command]
pub(crate) async fn orchestration_database_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: DatabaseEndpoint,
) -> Result<serde_json::Value, String> {
    use crate::orchestration;
    let owner = state.core.orchestration.service().clone();
    match request {
        DatabaseEndpoint::Session(request) => {
            orchestration::worker_sessions::execute(owner, window.label(), request).await
        }
        #[cfg(unix)]
        DatabaseEndpoint::Owner(request) => {
            orchestration::sqlite_object_service::owner::execute(owner, window.label(), request)
                .await
        }
    }
    .map_err(|_| "orch.error.sessionReadUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_storage_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_storage(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.sessionReadUnavailable".into())
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum RemoteEndpoint {
    #[cfg(target_os = "linux")]
    Authentication(crate::orchestration::worker_sessions::authentication::Request),
    Session(crate::orchestration::worker_sessions::Request),
}

#[tauri::command]
pub(crate) async fn orchestration_remote_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: RemoteEndpoint,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::worker_sessions as sessions;
    let owner = state.core.orchestration.service().clone();
    match request {
        RemoteEndpoint::Session(request) => {
            sessions::execute_remote(owner, window.label(), request).await
        }
        #[cfg(target_os = "linux")]
        RemoteEndpoint::Authentication(request) => {
            sessions::authentication::execute(
                owner,
                window.label(),
                state.plugins.clone(),
                state.core.paths.data.clone(),
                request,
            )
            .await
        }
    }
    .map_err(|_| "orch.error.sessionReadUnavailable".into())
}

// The two requests have disjoint, closed envelopes. Only this desktop
// endpoint admits the owner mode. Worker wire requests remain unchanged.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum NoteEndpoint {
    #[cfg(target_os = "linux")]
    Owner(crate::orchestration::worker_sessions::note_owner::Request),
    Session(crate::orchestration::worker_sessions::Request),
}

#[tauri::command]
pub(crate) async fn orchestration_note_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: NoteEndpoint,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::worker_sessions as sessions;
    let owner = state.core.orchestration.service().clone();
    match request {
        NoteEndpoint::Session(request) => sessions::execute_notes(owner, window.label(), request)
            .await
            .map_err(|_| "orch.error.noteSessionUnavailable".into()),
        #[cfg(target_os = "linux")]
        NoteEndpoint::Owner(request) => {
            use tauri::Manager;
            let fail = || "orch.error.noteSessionUnavailable".to_owned();
            let exclusive = request.sole_editor();
            let epoch =
                sessions::note_owner::capture(&owner, window.label()).map_err(|_| fail())?;
            let core = state.core.clone();
            tokio::task::spawn_blocking(move || {
                // Do not wait behind editor saves or a Notes backup. The
                // owner flow writes through a separate bounded connection.
                let editor = core.notes_db.try_lock().map_err(|_| fail())?;
                request
                    .apply(&owner, epoch, &editor, || {
                        let windows = window.webview_windows();
                        if exclusive {
                            windows.len() == 1 && windows.contains_key("main")
                        } else {
                            !windows.keys().any(|label| label.starts_with("notes-"))
                        }
                    })
                    .map_err(|_| fail())
            })
            .await
            .map_err(|_| fail())?
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum WorkspaceEndpoint {
    #[cfg(unix)]
    Directory(crate::orchestration::file_stat::limit::Request),
    #[cfg(target_os = "linux")]
    Input(crate::orchestration::worktree_mgr::inputs::Request),
    Session(crate::orchestration::worker_sessions::Request),
}

#[tauri::command]
pub(crate) async fn orchestration_workspace_job(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: WorkspaceEndpoint,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    match request {
        #[cfg(unix)]
        WorkspaceEndpoint::Directory(request) => {
            crate::orchestration::file_stat::limit::execute(owner, window.label(), request).await
        }
        WorkspaceEndpoint::Session(request) => {
            crate::orchestration::worker_sessions::execute_workspace(owner, window.label(), request)
                .await
        }
        #[cfg(target_os = "linux")]
        WorkspaceEndpoint::Input(request) => {
            crate::orchestration::worktree_mgr::inputs::execute(owner, window.label(), request)
                .await
        }
    }
    .map_err(|_| "orch.error.workspaceJobUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_local_chat(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::worker_sessions::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::worker_sessions::execute_chat(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.localChatUnavailable".into())
}

// Saving a loopback shortcut never opens a page. A Worker session and
// the personal saved-profile capability have disjoint, closed requests.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum BrowserEndpoint {
    #[cfg(unix)]
    LibraryCopy(crate::orchestration::worker_sessions::dev_profiles::copy::Request),
    #[cfg(unix)]
    Profile(crate::orchestration::worker_sessions::dev_profiles::Request),
    Worker(crate::orchestration::worker_sessions::Request),
}

#[tauri::command]
pub(crate) async fn orchestration_browser_session(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: BrowserEndpoint,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::worker_sessions as sessions;
    let owner = state.core.orchestration.service().clone();
    match request {
        BrowserEndpoint::Worker(request) => sessions::execute_web(owner, window.label(), request)
            .await
            .map_err(|_| "orch.error.browserSessionUnavailable".into()),
        #[cfg(unix)]
        BrowserEndpoint::LibraryCopy(request) => {
            let error = || "orch.error.browserSessionUnavailable".to_owned();
            let call = sessions::dev_profiles::copy::capture_request(
                &owner,
                &window,
                state.core.vault.clone(),
                request,
            )
            .map_err(|_| error())?;
            let core = state.core.clone();
            tokio::task::spawn_blocking(move || {
                call.recheck_document().map_err(|_| error())?;
                let main = core.db.try_lock().map_err(|_| error())?;
                call.execute(&owner, &main).map_err(|_| error())
            })
            .await
            .map_err(|_| error())?
        }
        #[cfg(unix)]
        BrowserEndpoint::Profile(request) => {
            let error = || "orch.error.browserSessionUnavailable".to_owned();
            let epoch =
                sessions::dev_profiles::capture(&owner, window.label()).map_err(|_| error())?;
            let core = state.core.clone();
            tokio::task::spawn_blocking(move || {
                let main = core.db.try_lock().map_err(|_| error())?;
                request.apply(&owner, epoch, &main).map_err(|_| error())
            })
            .await
            .map_err(|_| error())?
        }
    }
}
