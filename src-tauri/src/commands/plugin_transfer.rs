//! Binary IPC commands for lease-scoped module transfer files.
use crate::plugin::transfer::{self, StagedTransfer};
use crate::state::AppState;
use serde::Deserialize;
use tauri::State;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WriteChunkMeta {
    slug: String,
    token: Option<String>,
    offset: u64,
    max_bytes: Option<u64>,
}

#[tauri::command]
pub async fn plugin_transfer_stage_document(
    path: String,
    slug: String,
    version: String,
    max_bytes: Option<u64>,
    state: State<'_, AppState>,
) -> Result<StagedTransfer, String> {
    let registry = state.plugins.clone();
    let profile = state.core.paths.clone();
    tauri::async_runtime::spawn_blocking(move || {
        transfer::stage_approved_file(
            &registry,
            &[&profile.data, &profile.config, &profile.cache],
            &path,
            &slug,
            &version,
            max_bytes,
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn plugin_transfer_write_binary(
    request: tauri::ipc::Request<'_>,
    state: State<'_, AppState>,
) -> Result<StagedTransfer, String> {
    let header = request
        .headers()
        .get("x-plugin-transfer")
        .and_then(|value| value.to_str().ok())
        .ok_or("Missing transfer metadata")?;
    let meta: WriteChunkMeta = serde_json::from_str(
        &urlencoding::decode(header).map_err(|_| "Invalid transfer metadata")?,
    )
    .map_err(|_| "Invalid transfer metadata")?;
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Binary module transfer requires raw bytes".into());
    };
    let bytes = bytes.clone();
    let registry = state.plugins.clone();
    tauri::async_runtime::spawn_blocking(move || {
        transfer::write_chunk(
            &registry,
            &meta.slug,
            meta.token.as_deref(),
            meta.offset,
            &bytes,
            meta.max_bytes,
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn plugin_transfer_read_binary(
    slug: String,
    token: String,
    max_bytes: Option<u64>,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let registry = state.plugins.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = transfer::read_output(&registry, &slug, &token, max_bytes)?;
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn plugin_transfer_release(
    slug: String,
    token: String,
    _state: State<'_, AppState>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        transfer::release_token(&slug, &token);
    })
    .await
    .map_err(|error| error.to_string())
}
