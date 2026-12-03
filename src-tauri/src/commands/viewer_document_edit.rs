use super::viewer::on_worker;
use crate::{
    state::AppState,
    viewer::{
        document_commit::{self, BackupList, CommitReceipt, DocumentOpen, DraftWrite},
        document_draft_store::{DraftEntry, DraftVersion},
    },
};
use tauri::{
    State, Window,
    ipc::{Invoke, InvokeBody, Request, Response},
};
use uuid::Uuid;

fn document_header<'a>(request: &'a Request<'_>, name: &str) -> Result<&'a str, String> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| "revoked: Missing document request identity".into())
}

#[tauri::command]
async fn viewer_document_open_edit(
    path: String,
    max_bytes: Option<u64>,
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
                open_limit: crate::viewer::document_open_limit(max_bytes)?,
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
    let lease = document_header(&request, "x-document-lease")?
        .parse()
        .map_err(|_| "revoked: Invalid document lease")?;
    let request_id = document_header(&request, "x-document-request")?
        .parse()
        .map_err(|_| "revoked: Invalid document request")?;
    let revision = document_header(&request, "x-document-revision")?
        .parse()
        .map_err(|_| "conflict: Invalid document revision")?;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("io: Document commits require binary bytes".into());
    };
    if bytes.len() as u64 > crate::viewer::MAX_DOCUMENT_BYTES {
        return Err("too_large: Save candidates must fit in 512 MiB".into());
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

#[tauri::command]
async fn viewer_document_persist_draft(
    request: Request<'_>,
    window: Window,
    state: State<'_, AppState>,
) -> Result<DraftVersion, String> {
    let lease = document_header(&request, "x-document-lease")?
        .parse()
        .map_err(|_| "revoked: Invalid document lease")?;
    let revision = document_header(&request, "x-document-revision")?
        .parse()
        .map_err(|_| "conflict: Invalid document revision")?;
    let operations = document_header(&request, "x-document-operations")?
        .parse()
        .map_err(|_| "conflict: Invalid draft operation count")?;
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("io: Draft checkpoints require binary bytes".into());
    };
    if bytes.len() as u64 > crate::viewer::MAX_DOCUMENT_BYTES {
        return Err("too_large: Draft checkpoints must fit in 512 MiB before compression".into());
    }
    let write = DraftWrite {
        lease,
        revision,
        operations,
        bytes: bytes.clone(),
        unencrypted_pdf: request
            .headers()
            .get("x-document-protection")
            .is_some_and(|value| value == "unencrypted-pdf"),
    };
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let vault = state.core.vault.clone();
    let label = window.label().to_owned();
    on_worker(move || edits.persist_draft(&plugins, &vault, &label, write)).await
}

#[tauri::command]
async fn viewer_document_list_drafts(
    lease: Uuid,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Vec<DraftEntry>, String> {
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let label = window.label().to_owned();
    on_worker(move || edits.list_drafts(&plugins, &label, lease)).await
}

#[tauri::command]
async fn viewer_document_read_draft(
    lease: Uuid,
    id: Uuid,
    revision: u64,
    resume: bool,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let vault = state.core.vault.clone();
    let label = window.label().to_owned();
    on_worker(move || {
        let (info, bytes) =
            edits.read_draft(&plugins, &vault, &label, lease, id, revision, resume)?;
        Ok(Response::new(document_commit::pack_info(&info, &bytes)?))
    })
    .await
}

#[tauri::command]
async fn viewer_document_discard_draft(
    lease: Uuid,
    id: Uuid,
    revision: u64,
    window: Window,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let edits = state.core.document_edits.clone();
    let plugins = state.plugins.clone();
    let label = window.label().to_owned();
    on_worker(move || edits.discard_draft(&plugins, &label, lease, id, revision)).await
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
            | "viewer_document_persist_draft"
            | "viewer_document_list_drafts"
            | "viewer_document_read_draft"
            | "viewer_document_discard_draft"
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
        crate::commands::viewer_document_edit::viewer_document_persist_draft,
        crate::commands::viewer_document_edit::viewer_document_list_drafts,
        crate::commands::viewer_document_edit::viewer_document_read_draft,
        crate::commands::viewer_document_edit::viewer_document_discard_draft,
    ];
    handler(invoke)
}
