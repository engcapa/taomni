use super::paths::clipboard_paths_from_uri_text;
use super::platform;
use crate::state::AppState;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::State;
use tauri::ipc::{InvokeBody, Request};

#[path = "platform/file_clipboard.rs"]
pub(super) mod file_clipboard;

const MAX_CLIPBOARD_IMAGE_BYTES: usize = 64 * 1024 * 1024;

pub(crate) fn decode_clipboard_png(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    if bytes.is_empty() {
        return Err("clipboard image payload is empty".to_string());
    }
    if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err(format!(
            "clipboard image exceeds {} bytes limit",
            MAX_CLIPBOARD_IMAGE_BYTES
        ));
    }
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map(|img| img.into_rgba8())
        .map_err(|error| format!("decode clipboard png: {error}"))
}

pub(crate) fn write_image_png_bytes(
    clipboard: &Arc<Mutex<Option<arboard::Clipboard>>>,
    bytes: &[u8],
) -> Result<(), String> {
    let rgba = decode_clipboard_png(bytes)?;
    crate::screenshot::clipboard_copy::publish(clipboard, &rgba).map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn clipboard_write_image_png(
    request: Request<'_>,
    state: State<'_, AppState>,
) -> impl std::future::Future<Output = Result<(), String>> + Send + 'static {
    let payload = match request.body() {
        InvokeBody::Raw(bytes) => {
            if bytes.is_empty() {
                Err("clipboard image payload is empty".to_string())
            } else if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
                Err(format!(
                    "clipboard image exceeds {} bytes limit",
                    MAX_CLIPBOARD_IMAGE_BYTES
                ))
            } else {
                Ok(bytes.clone())
            }
        }
        InvokeBody::Json(_) => Err("clipboard_write_image_png expects raw bytes".to_string()),
    };
    let clipboard = Arc::clone(&state.core.clipboard);
    async move {
        let bytes = payload?;
        tauri::async_runtime::spawn_blocking(move || write_image_png_bytes(&clipboard, &bytes))
            .await
            .map_err(|error| format!("clipboard image worker failed: {error}"))?
    }
}

fn read_text_blocking(
    clipboard: &Arc<Mutex<Option<arboard::Clipboard>>>,
) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    if let Some(text) = platform::clipboard_read_text_fallback()? {
        return Ok(text);
    }

    let mut guard = clipboard
        .lock()
        .map_err(|e| format!("clipboard lock: {}", e))?;
    if guard.is_none() {
        *guard = arboard::Clipboard::new().ok();
    }
    let Some(clipboard) = guard.as_mut() else {
        return Err("clipboard unavailable".to_string());
    };
    clipboard
        .get_text()
        .map_err(|error| format!("clipboard read: {}", error))
}

fn write_text_blocking(
    clipboard: &Arc<Mutex<Option<arboard::Clipboard>>>,
    text: String,
) -> Result<(), String> {
    let mut guard = clipboard
        .lock()
        .map_err(|e| format!("clipboard lock: {}", e))?;
    if guard.is_none() {
        *guard = arboard::Clipboard::new().ok();
    }
    let Some(clipboard) = guard.as_mut() else {
        #[cfg(target_os = "linux")]
        if platform::clipboard_write_text_fallback(&text).is_ok() {
            return Ok(());
        }
        return Err("clipboard unavailable".to_string());
    };
    match clipboard.set_text(text.clone()) {
        Ok(()) => Ok(()),
        Err(error) => {
            #[cfg(target_os = "linux")]
            if platform::clipboard_write_text_fallback(&text).is_ok() {
                return Ok(());
            }
            Err(format!("clipboard write: {}", error))
        }
    }
}

#[tauri::command]
pub async fn clipboard_read_text(state: State<'_, AppState>) -> Result<String, String> {
    let clipboard = Arc::clone(&state.core.clipboard);
    tauri::async_runtime::spawn_blocking(move || read_text_blocking(&clipboard))
        .await
        .map_err(|error| format!("clipboard read worker failed: {error}"))?
}

#[tauri::command]
pub async fn clipboard_write_text(text: String, state: State<'_, AppState>) -> Result<(), String> {
    let clipboard = Arc::clone(&state.core.clipboard);
    tauri::async_runtime::spawn_blocking(move || write_text_blocking(&clipboard, text))
        .await
        .map_err(|error| format!("clipboard write worker failed: {error}"))?
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardCapabilities {
    pub platform: String,
    pub display_backend: String,
    pub webkit_api_expected: bool,
    pub native_backend: String,
    pub wl_paste: bool,
    pub wl_copy: bool,
    pub xclip: bool,
    pub xsel: bool,
    pub html_rtf_native: bool,
}

/// Read-only diagnostics for the Linux WebKitGTK clipboard path. Helper
/// presence is reported separately from the current selection owner, because
/// probing ownership would change or block on user clipboard state.
#[tauri::command]
pub fn clipboard_capabilities() -> ClipboardCapabilities {
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let x11 = std::env::var_os("DISPLAY").is_some();
        return ClipboardCapabilities {
            platform: "linux".into(),
            display_backend: if wayland && x11 {
                "wayland+x11".into()
            } else if wayland {
                "wayland".into()
            } else if x11 {
                "x11".into()
            } else {
                "headless".into()
            },
            webkit_api_expected: true,
            native_backend: "arboard".into(),
            wl_paste: which::which("wl-paste").is_ok(),
            wl_copy: which::which("wl-copy").is_ok(),
            xclip: which::which("xclip").is_ok(),
            xsel: which::which("xsel").is_ok(),
            html_rtf_native: false,
        };
    }

    #[cfg(target_os = "windows")]
    {
        ClipboardCapabilities {
            platform: "windows".into(),
            display_backend: "win32".into(),
            webkit_api_expected: true,
            native_backend: "arboard".into(),
            wl_paste: false,
            wl_copy: false,
            xclip: false,
            xsel: false,
            html_rtf_native: false,
        }
    }

    #[cfg(target_os = "macos")]
    {
        ClipboardCapabilities {
            platform: "macos".into(),
            display_backend: "appkit".into(),
            webkit_api_expected: true,
            native_backend: "arboard".into(),
            wl_paste: false,
            wl_copy: false,
            xclip: false,
            xsel: false,
            html_rtf_native: false,
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        ClipboardCapabilities {
            platform: "unknown".into(),
            display_backend: "unknown".into(),
            webkit_api_expected: false,
            native_backend: "unknown".into(),
            wl_paste: false,
            wl_copy: false,
            xclip: false,
            xsel: false,
            html_rtf_native: false,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardMultiFormat {
    pub text: String,
    pub html: Option<String>,
    pub rtf: Option<String>,
}

#[tauri::command]
pub fn clipboard_read_multi_format() -> Result<ClipboardMultiFormat, String> {
    #[cfg(target_os = "macos")]
    {
        platform::clipboard_read_multi_format()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("native multi-format clipboard is only available on macOS".to_string())
    }
}

#[tauri::command]
pub fn clipboard_write_multi_format(payload: ClipboardMultiFormat) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        platform::clipboard_write_multi_format(&payload)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = payload;
        Err("native multi-format clipboard is only available on macOS".to_string())
    }
}

/// Empty means a successful native read with no file-list format. Backend,
/// permission and malformed/stale file errors reject the IPC; the legacy
/// frontend readFiles wrapper may still turn those errors into an empty list.
#[tauri::command]
pub async fn clipboard_read_files(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    let _ = state;
    #[cfg(target_os = "linux")]
    let paths = platform::clipboard_read_files().await?;
    #[cfg(not(target_os = "linux"))]
    let paths = platform::clipboard_read_files()?;
    file_clipboard::validate_paths(&paths)?;
    Ok(paths)
}

#[tauri::command]
pub fn clipboard_parse_file_paths(text: String) -> Result<Vec<String>, String> {
    let files = clipboard_paths_from_uri_text(&text)
        .into_iter()
        .filter(|path| PathBuf::from(path.as_str()).exists())
        .collect();
    Ok(files)
}

/// Explorer's explicit cut operation adds each platform's native move hint.
/// The shared clipboard_write_files command intentionally retains copy semantics.
#[tauri::command]
pub async fn explorer_write_clipboard_files(paths: Vec<String>, cut: bool) -> Result<(), String> {
    file_clipboard::validate_paths(&paths)?;
    if paths.is_empty() {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        platform::clipboard_write_files_with_cut(&paths, cut).await
    }
    #[cfg(windows)]
    {
        platform::clipboard_write_files_with_cut(&paths, cut)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        // Finder has no standard file-cut clipboard type: its native Move action
        // is Option+Command+V on a normal copied file list. App-local cut state
        // supplies the move intent when pasting back into Explorer.
        let _ = cut;
        platform::clipboard_write_files(&paths)
    }
}

/// Prune only a still-current app-local cut offer. Expected source paths may
/// legitimately no longer exist after successful moves, so compare raw formats.
#[tauri::command]
pub async fn explorer_update_cut_clipboard(
    expected_paths: Vec<String>,
    remaining_paths: Vec<String>,
) -> Result<bool, String> {
    file_clipboard::validate_paths(&remaining_paths)?;
    #[cfg(target_os = "linux")]
    {
        platform::clipboard_update_cut_files(&expected_paths, &remaining_paths).await
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        platform::clipboard_update_cut_files(&expected_paths, &remaining_paths)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = expected_paths;
        Ok(false)
    }
}

#[tauri::command]
pub async fn clipboard_write_files(
    paths: Vec<String>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _ = state;
    file_clipboard::validate_paths(&paths)?;
    if paths.is_empty() {
        return Ok(());
    }
    // Only a real native file list is success. In particular, never call the
    // shared text writer here: path text cannot be pasted as files by Explorer.
    #[cfg(target_os = "linux")]
    {
        platform::clipboard_write_files(&paths).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        platform::clipboard_write_files(&paths)
    }
}
