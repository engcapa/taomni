use super::viewer::on_worker;
use crate::{
    state::AppState,
    viewer::document_commit::{self, BackupList, CommitReceipt, DocumentOpen},
};
use tauri::{
    State, Window,
    ipc::{Invoke, InvokeBody, Request, Response},
};
use uuid::Uuid;

#[tauri::command]
async fn viewer_document_open_edit(
    path: String,
    slug: String,
    version: String,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (edits, plugins) = (&state.core.document_edits, state.plugins.clone());
    let edits = edits.clone();
    let paths = state.core.paths.clone();
    let label = window.label().to_owned();
    on_worker(move || {
        let (info, bytes) = edits.open(
            &plugins,
            DocumentOpen {
                window: &label,
                path: &path,
                slug: &slug,
                version: &version,
                profile: &paths.data,
                protected: &[&paths.data, &paths.config, &paths.cache],
            },
        )?;
        Ok(Response::new(document_commit::pack_info(&info, &bytes)?))
    })
    .await
}

#[tauri::command]
async fn viewer_document_commit(
    request: Request<'_>,
    window: Window,
    state: State<'_, AppState>,
) -> Result<CommitReceipt, String> {
    let header = |name| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .ok_or("revoked: Missing document request identity")
    };
    let lease = header("x-document-lease")?
        .parse()
        .map_err(|_| "revoked: Invalid document lease")?;
    let request_id = header("x-document-request")?
        .parse()
        .map_err(|_| "revoked: Invalid document request")?;
    let revision = header("x-document-revision")?
        .parse()
        .map_err(|_| "conflict: Invalid document revision")?;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("io: Document commits require binary bytes".into());
    };
    if bytes.len() > (32 << 20) {
        return Err("too_large: Save candidates must fit in 32 MiB".into());
    }
    let bytes = bytes.clone();
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let label = window.label().to_owned();
    on_worker(move || edits.commit(&plugins, &label, lease, request_id, revision, bytes)).await
}

#[tauri::command]
fn viewer_document_close_edit(lease: Uuid, window: Window, state: State<'_, AppState>) {
    state.core.document_edits.close(window.label(), lease);
}

#[tauri::command]
async fn viewer_document_list_backups(
    lease: Uuid,
    window: Window,
    state: State<'_, AppState>,
) -> Result<BackupList, String> {
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let label = window.label().to_owned();
    on_worker(move || edits.list_backups(&plugins, &label, lease)).await
}

#[tauri::command]
async fn viewer_document_read_backup(
    lease: Uuid,
    backup: Uuid,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let label = window.label().to_owned();
    on_worker(move || {
        edits
            .read_backup(&plugins, &label, lease, backup)
            .map(Response::new)
    })
    .await
}

#[tauri::command]
async fn viewer_document_restore_backup(
    lease: Uuid,
    backup: Uuid,
    expected: String,
    request_id: Uuid,
    window: Window,
    state: State<'_, AppState>,
) -> Result<CommitReceipt, String> {
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let label = window.label().to_owned();
    on_worker(move || edits.restore(&plugins, &label, lease, backup, &expected, request_id)).await
}

pub(super) fn handles(command: &str) -> bool {
    matches!(
        command,
        "viewer_document_open_edit"
            | "viewer_document_commit"
            | "viewer_document_close_edit"
            | "viewer_document_list_backups"
            | "viewer_document_read_backup"
            | "viewer_document_restore_backup"
    )
}

pub(super) fn handle(invoke: Invoke<tauri::Wry>) -> bool {
    let handler: fn(Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::commands::viewer_document_edit::viewer_document_open_edit,
        crate::commands::viewer_document_edit::viewer_document_commit,
        crate::commands::viewer_document_edit::viewer_document_close_edit,
        crate::commands::viewer_document_edit::viewer_document_list_backups,
        crate::commands::viewer_document_edit::viewer_document_read_backup,
        crate::commands::viewer_document_edit::viewer_document_restore_backup,
    ];
    handler(invoke)
}
