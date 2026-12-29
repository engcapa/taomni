//! Local viewer IPC stays on blocking workers; handlers never own UI state.
use crate::state::AppState;
use crate::viewer::{
    self, BytesData, FileStat, SavedImage, TempFile, TextChunk, TextData, WriteAck,
};
use tauri::{Manager, State, Window};

pub(super) async fn on_worker<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| format!("permission: Viewer worker failed: {error}"))?
}

#[tauri::command]
async fn viewer_local_html_cancel_grant(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    grant_id: String,
) -> Result<(), String> {
    let owner = window.label().to_owned();
    if !crate::windowing::origin::local_origin_allowed(&app, &window)
        || app.get_webview_window(&owner).is_none()
        || !crate::browser::service::is_trusted_shell_label(&owner)
        || grant_id.len() != 32
        || !grant_id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("permission: Invalid local preview request".into());
    }
    on_worker(move || {
        viewer::local_html::owner::cancel_pending(&grant_id, &owner);
        crate::browser::local::session::cancel_pending_grant(&grant_id, &owner);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn viewer_tiff_preview(path: String) -> Result<BytesData, String> {
    on_worker(move || viewer::tiff_preview::read(&path)).await
}

#[tauri::command]
async fn viewer_archive_list(path: String) -> Result<Vec<viewer::archive::Entry>, String> {
    on_worker(move || viewer::archive::list(&path)).await
}

#[tauri::command]
async fn viewer_archive_preview(
    path: String,
    entry: viewer::archive::Entry,
) -> Result<TempFile, String> {
    on_worker(move || viewer::archive::preview(&path, entry)).await
}

#[tauri::command]
async fn viewer_archive_extract(
    path: String,
    destination: String,
    entry: Option<viewer::archive::Entry>,
) -> Result<String, String> {
    on_worker(move || viewer::archive::extract(&path, &destination, entry)).await
}

#[tauri::command]
async fn viewer_archive_job_status(
    path: String,
    compression: Option<bool>,
    state: State<'_, AppState>,
) -> Result<Option<viewer::archive::jobs::Snapshot>, String> {
    let profile = state.core.paths.data.clone();
    on_worker(move || {
        viewer::archive::jobs::job_status(&profile, &path, compression.unwrap_or(false))
    })
    .await
}

#[tauri::command]
async fn viewer_archive_compress_start(
    owner: String,
    request: viewer::archive::writer::Request,
    state: State<'_, AppState>,
) -> Result<viewer::archive::jobs::Snapshot, String> {
    let profile = state.core.paths.clone();
    on_worker(move || {
        viewer::archive::jobs::start_compression(
            &profile.data,
            &[&profile.data, &profile.config, &profile.cache],
            owner,
            request,
        )
    })
    .await
}

#[tauri::command]
async fn viewer_archive_job_start(
    path: String,
    destination: String,
    entry: Option<viewer::archive::Entry>,
    total_bytes: Option<u64>,
    state: State<'_, AppState>,
) -> Result<viewer::archive::jobs::Snapshot, String> {
    let profile = state.core.paths.data.clone();
    on_worker(move || {
        viewer::archive::jobs::start(&profile, path, &destination, entry, total_bytes)
    })
    .await
}

#[tauri::command]
async fn viewer_archive_job_cancel(
    path: String,
    id: String,
    compression: Option<bool>,
    state: State<'_, AppState>,
) -> Result<viewer::archive::jobs::Snapshot, String> {
    let profile = state.core.paths.data.clone();
    on_worker(move || {
        viewer::archive::jobs::cancel_job(&profile, &path, &id, compression.unwrap_or(false))
    })
    .await
}

#[tauri::command]
async fn viewer_archive_job_resume(
    path: String,
    id: String,
    compression: Option<bool>,
    state: State<'_, AppState>,
) -> Result<viewer::archive::jobs::Snapshot, String> {
    let profile = state.core.paths.data.clone();
    on_worker(move || {
        viewer::archive::jobs::resume_job(&profile, path, &id, compression.unwrap_or(false))
    })
    .await
}

#[tauri::command]
async fn viewer_archive_job_discard(
    path: String,
    id: String,
    compression: Option<bool>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let profile = state.core.paths.data.clone();
    on_worker(move || {
        viewer::archive::jobs::discard_job(&profile, &path, &id, compression.unwrap_or(false))
    })
    .await
}

#[tauri::command]
async fn viewer_media_open(
    max_bytes: Option<u64>,
    path: String,
    slug: String,
    version: String,
    state: State<'_, AppState>,
) -> Result<viewer::media_stream::MediaStream, String> {
    let registry = state.plugins.clone();
    let profile = state.core.paths.clone();
    on_worker(move || {
        let path = viewer::document_access::approved_path(
            &registry,
            &[&profile.data, &profile.config, &profile.cache],
            &path,
            &slug,
            &version,
        )?;
        viewer::media_stream::open(
            &viewer::display_path(&path),
            viewer::document_open_limit(max_bytes)?,
        )
    })
    .await
}

#[tauri::command]
async fn viewer_document_read(
    path: String,
    slug: String,
    version: String,
    state: State<'_, AppState>,
) -> Result<BytesData, String> {
    let registry = state.plugins.clone();
    let profile = state.core.paths.clone();
    on_worker(move || {
        let path = viewer::document_access::approved_path(
            &registry,
            &[&profile.data, &profile.config, &profile.cache],
            &path,
            &slug,
            &version,
        )?;
        viewer::read_bytes(&viewer::display_path(&path), Some(32 * 1024 * 1024))
    })
    .await
}

#[tauri::command]
async fn viewer_document_read_binary(
    path: String,
    slug: String,
    version: String,
    max_bytes: Option<u64>,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let registry = state.plugins.clone();
    let profile = state.core.paths.clone();
    on_worker(move || {
        let path = viewer::document_access::approved_path(
            &registry,
            &[&profile.data, &profile.config, &profile.cache],
            &path,
            &slug,
            &version,
        )?;
        let data = viewer::read_with_limit(
            &viewer::display_path(&path),
            viewer::document_open_limit(max_bytes)?,
        )?;
        Ok(tauri::ipc::Response::new(
            viewer::document_commit::pack_info(&data.mime, &data.bytes)?,
        ))
    })
    .await
}

async fn viewer_document_save_copy_inner(
    path: String,
    slug: String,
    version: String,
    bytes: Vec<u8>,
    output_extension: Option<String>,
    pdf_export_name: Option<String>,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let registry = state.plugins.clone();
    let profile = state.core.paths.clone();
    on_worker(move || {
        let protected = [&*profile.data, &*profile.config, &*profile.cache];
        let source =
            viewer::document_access::approved_path(&registry, &protected, &path, &slug, &version)?;
        viewer::document_copy::validate(&source, &bytes)?;
        let Some(selected) = viewer::document_copy::select_destination(
            &window,
            &source,
            &slug,
            output_extension.as_deref(),
            pdf_export_name.as_deref(),
        )?
        else {
            return Ok(None);
        };
        let source =
            viewer::document_access::approved_path(&registry, &protected, &path, &slug, &version)?;
        viewer::document_copy::write(
            &source,
            &slug,
            &selected,
            &protected,
            &bytes,
            output_extension.as_deref(),
        )
        .map(Some)
    })
    .await
}

#[tauri::command]
async fn viewer_document_save_copy(
    path: String,
    slug: String,
    version: String,
    bytes: Vec<u8>,
    output_extension: Option<String>,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    viewer_document_save_copy_inner(
        path,
        slug,
        version,
        bytes,
        output_extension,
        None,
        window,
        state,
    )
    .await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CopyRequest {
    path: String,
    slug: String,
    version: String,
    output_extension: Option<String>,
    pdf_export_name: Option<String>,
}

#[tauri::command]
async fn viewer_document_save_copy_binary(
    request: tauri::ipc::Request<'_>,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let header = request
        .headers()
        .get("x-document-copy")
        .and_then(|value| value.to_str().ok())
        .ok_or("Missing copy metadata")?;
    let meta: CopyRequest =
        serde_json::from_str(&urlencoding::decode(header).map_err(|_| "Invalid copy metadata")?)
            .map_err(|_| "Invalid copy metadata")?;
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Document copies require binary bytes".into());
    };
    if bytes.len() as u64 > viewer::MAX_DOCUMENT_BYTES {
        return Err("too_large: Document copies must fit in 512 MiB".into());
    }
    viewer_document_save_copy_inner(
        meta.path,
        meta.slug,
        meta.version,
        bytes.clone(),
        meta.output_extension,
        meta.pdf_export_name,
        window,
        state,
    )
    .await
}

#[tauri::command]
async fn viewer_document_select_picture(
    path: String,
    version: String,
    window: Window,
    state: State<'_, AppState>,
) -> Result<Option<viewer::document_picture::DocumentPicture>, String> {
    let registry = state.plugins.clone();
    let profile = state.core.paths.clone();
    on_worker(move || {
        let roots = [&*profile.data, &*profile.config, &*profile.cache];
        let source = viewer::document_access::approved_path(
            &registry,
            &roots,
            &path,
            "taoffice-ppt",
            &version,
        )?;
        if viewer::is_owned_temp(&source) {
            return Err("permission: Temporary documents are read-only".into());
        }
        let Some(selected) = viewer::document_picture::choose(&window, &source)? else {
            return Ok(None);
        };
        viewer::document_access::approved_path(&registry, &roots, &path, "taoffice-ppt", &version)?;
        viewer::document_picture::read(&selected, &roots).map(Some)
    })
    .await
}

#[tauri::command]
async fn viewer_document_select_project_workbook(
    binary: Option<bool>,
    max_bytes: Option<u64>,
    path: String,
    version: String,
    window: Window,
    state: State<'_, AppState>,
) -> Result<tauri::ipc::Response, String> {
    let registry = state.plugins.clone();
    let profile = state.core.paths.clone();
    on_worker(move || {
        let roots = [&*profile.data, &*profile.config, &*profile.cache];
        let approved = || {
            viewer::document_access::approved_path(
                &registry,
                &roots,
                &path,
                "taoffice-project",
                &version,
            )
        };
        let source = approved()?;
        if viewer::is_owned_temp(&source) {
            return Err("permission: Temporary documents are read-only".into());
        }
        let workbook = viewer::document_workbook::choose(&window, &source)?
            .map(|selected| {
                approved()?;
                viewer::document_workbook::read(
                    &selected,
                    &roots,
                    viewer::document_open_limit(max_bytes)?,
                )
            })
            .transpose()?;
        if binary.unwrap_or(false) {
            let bytes = workbook
                .map(viewer::document_workbook::pack)
                .transpose()?
                .unwrap_or_default();
            Ok(tauri::ipc::Response::new(bytes))
        } else {
            let json = serde_json::to_string(&workbook).map_err(|error| error.to_string())?;
            Ok(tauri::ipc::Response::new(json))
        }
    })
    .await
}

#[tauri::command]
fn viewer_media_close(token: String) {
    viewer::media_stream::close(&token);
}

#[tauri::command]
async fn viewer_stat(path: String, root: Option<String>) -> Result<FileStat, String> {
    on_worker(move || viewer::stat_with_root(&path, root.as_deref())).await
}

#[tauri::command]
async fn viewer_read_text(
    path: String,
    max_bytes: Option<u64>,
    encoding: Option<String>,
) -> Result<TextData, String> {
    on_worker(move || viewer::read_text(&path, max_bytes, encoding.as_deref())).await
}

#[tauri::command]
async fn viewer_read_bytes(path: String, max_bytes: Option<u64>) -> Result<BytesData, String> {
    on_worker(move || viewer::read_bytes(&path, max_bytes)).await
}

#[tauri::command]
async fn viewer_import_pdf(path: String) -> Result<String, String> {
    on_worker(move || viewer::pdf_import::import_pdf_file(&path)).await
}

#[tauri::command]
async fn viewer_write_text(
    path: String,
    content: String,
    encoding: String,
    bom: bool,
    eol: String,
    expected_hash: String,
) -> Result<WriteAck, String> {
    on_worker(move || viewer::write_text(&path, &content, &encoding, bom, &eol, &expected_hash))
        .await
}

#[tauri::command]
async fn viewer_read_text_chunk(
    path: String,
    offset: u64,
    max_bytes: Option<u64>,
    encoding: Option<String>,
) -> Result<TextChunk, String> {
    on_worker(move || viewer::read_text_chunk(&path, offset, max_bytes, encoding.as_deref())).await
}

#[tauri::command]
async fn viewer_save_pasted_image(
    doc_path: String,
    dir: String,
    file_name: String,
    bytes: Vec<u8>,
) -> Result<SavedImage, String> {
    on_worker(move || viewer::save_pasted_image(&doc_path, &dir, &file_name, &bytes)).await
}

#[tauri::command]
async fn viewer_markdown_image(
    webview: tauri::Webview,
    url: String,
    proxy_mode: String,
    custom_proxy: Option<crate::proxy::AppProxyConfig>,
    ready: tauri::ipc::Channel<String>,
) -> Result<BytesData, String> {
    let request = viewer::markdown_images::ImageRequest::new(webview.label().into())?;
    ready
        .send(request.id())
        .map_err(|_| "Cannot start the Markdown image request")?;
    let _permit = request.acquire().await?;
    let app = webview.app_handle().clone();
    let proxy = on_worker(move || {
        viewer::resolve_preview_proxy(
            &app.state::<crate::state::AppState>(),
            &proxy_mode,
            custom_proxy,
        )
    })
    .await?;
    request.read(&url, proxy.as_ref()).await
}

#[tauri::command]
fn viewer_markdown_image_cancel(webview: tauri::Webview, id: String) {
    viewer::markdown_images::cancel(webview.label(), &id);
}

#[tauri::command]
async fn viewer_drawio_renderer_url() -> Result<Option<String>, String> {
    on_worker(|| Ok(viewer::drawio_renderer_url())).await
}

#[tauri::command]
async fn viewer_document_temp_binary(request: tauri::ipc::Request<'_>) -> Result<TempFile, String> {
    let name = request
        .headers()
        .get("x-document-name")
        .and_then(|v| v.to_str().ok())
        .ok_or("Missing document name")?;
    let name = urlencoding::decode(name)
        .map_err(|_| "Invalid document name")?
        .into_owned();
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Document temp requires binary bytes".into());
    };
    if bytes.len() as u64 > viewer::MAX_DOCUMENT_BYTES {
        return Err("too_large: Temp document exceeds 512 MiB".into());
    }
    let bytes = bytes.clone();
    on_worker(move || viewer::create_temp_with_limit(&name, &bytes, viewer::MAX_DOCUMENT_BYTES))
        .await
}

#[tauri::command]
async fn viewer_create_temp(
    file_name: String,
    bytes: Vec<u8>,
    purpose: Option<String>,
) -> Result<TempFile, String> {
    on_worker(move || match purpose.as_deref() {
        None => viewer::create_temp(&file_name, &bytes),
        Some("mail-attachment") if bytes.is_empty() => viewer::MailDelivery::reserve(&file_name),
        _ => Err("permission: Invalid temporary file reservation".into()),
    })
    .await
}

#[tauri::command]
async fn viewer_release_temp(path: String) -> Result<(), String> {
    on_worker(move || viewer::release_temp(&path)).await
}

impl tauri::Resource for viewer::TempViewer {}

/// A source editor can still display a temporary document after its preview
/// moves to a different WebView. The original resource table releases this
/// exact hold even if its renderer disappears without a final callback.
#[tauri::command]
async fn viewer_retain_temp_html(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    path: String,
) -> Result<tauri::ResourceId, String> {
    let path = std::path::Path::new(&path);
    if !crate::windowing::origin::local_origin_allowed(&app, &window)
        || app.get_webview_window(window.label()).is_none()
        || window.label().starts_with("plugin-")
        || !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
    {
        return Err("permission: Invalid temporary HTML viewer".into());
    }
    let hold = viewer::retain_temp_viewer(path)?;
    Ok(window.resources_table().add(hold))
}

#[tauri::command]
async fn viewer_temp_allocate(file_name: String) -> Result<TempFile, String> {
    on_worker(move || viewer::allocate_temp(&file_name)).await
}

#[tauri::command]
async fn viewer_temp_release(token: String) -> Result<(), String> {
    on_worker(move || viewer::release_temp_token(&token)).await
}

pub(super) fn handles(command: &str) -> bool {
    matches!(
        command,
        "viewer_stat"
            | "core_web_link"
            | "core_document_policy"
            | "viewer_local_html_cancel_grant"
            | "viewer_tiff_preview"
            | "viewer_archive_list"
            | "viewer_archive_preview"
            | "viewer_archive_extract"
            | "viewer_archive_job_status"
            | "viewer_archive_job_start"
            | "viewer_archive_compress_start"
            | "viewer_archive_job_cancel"
            | "viewer_archive_job_resume"
            | "viewer_archive_job_discard"
            | "viewer_media_open"
            | "viewer_document_read_binary"
            | "viewer_document_read"
            | "viewer_document_save_copy_binary"
            | "viewer_document_save_copy"
            | "viewer_document_select_picture"
            | "viewer_document_select_project_workbook"
            | "viewer_media_close"
            | "viewer_read_text"
            | "viewer_read_bytes"
            | "viewer_import_pdf"
            | "viewer_write_text"
            | "viewer_read_text_chunk"
            | "viewer_save_pasted_image"
            | "viewer_markdown_image"
            | "viewer_markdown_image_cancel"
            | "viewer_drawio_renderer_url"
            | "viewer_document_temp_binary"
            | "viewer_create_temp"
            | "viewer_release_temp"
            | "viewer_retain_temp_html"
            | "viewer_temp_allocate"
            | "viewer_temp_release"
    )
}

pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::commands::viewer::viewer_stat,
        crate::links::ipc::core_web_link,
        crate::viewer::local_html_policy::ipc::core_document_policy,
        crate::commands::viewer::viewer_local_html_cancel_grant,
        crate::commands::viewer::viewer_tiff_preview,
        crate::commands::viewer::viewer_archive_list,
        crate::commands::viewer::viewer_archive_preview,
        crate::commands::viewer::viewer_archive_extract,
        crate::commands::viewer::viewer_archive_job_status,
        crate::commands::viewer::viewer_archive_job_start,
        crate::commands::viewer::viewer_archive_compress_start,
        crate::commands::viewer::viewer_archive_job_cancel,
        crate::commands::viewer::viewer_archive_job_resume,
        crate::commands::viewer::viewer_archive_job_discard,
        crate::commands::viewer::viewer_media_open,
        crate::commands::viewer::viewer_document_read_binary,
        crate::commands::viewer::viewer_document_read,
        crate::commands::viewer::viewer_document_save_copy_binary,
        crate::commands::viewer::viewer_document_save_copy,
        crate::commands::viewer::viewer_document_select_picture,
        crate::commands::viewer::viewer_document_select_project_workbook,
        crate::commands::viewer::viewer_media_close,
        crate::commands::viewer::viewer_read_text,
        crate::commands::viewer::viewer_read_bytes,
        crate::commands::viewer::viewer_import_pdf,
        crate::commands::viewer::viewer_write_text,
        crate::commands::viewer::viewer_read_text_chunk,
        crate::commands::viewer::viewer_save_pasted_image,
        crate::commands::viewer::viewer_markdown_image,
        crate::commands::viewer::viewer_markdown_image_cancel,
        crate::commands::viewer::viewer_drawio_renderer_url,
        crate::commands::viewer::viewer_document_temp_binary,
        crate::commands::viewer::viewer_create_temp,
        crate::commands::viewer::viewer_release_temp,
        crate::commands::viewer::viewer_retain_temp_html,
        crate::commands::viewer::viewer_temp_allocate,
        crate::commands::viewer::viewer_temp_release,
    ];
    handler(invoke)
}
