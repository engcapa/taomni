//! Fail closed: preserve native work, never mount side-effecting business pages
//! on a replacement renderer until their particular recovery is proven safe.
mod diagnostics;
pub mod frontend_diagnostics;
mod lifecycle;

use lifecycle::{Lifecycle, Phase, Token};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

const MAX_TABS: usize = 128;
const MAX_DESCRIPTION: usize = 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TabDescription {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub saved_session_id: Option<String>,
    pub terminal_session_id: Option<String>,
}

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Description {
    pub tabs: Vec<TabDescription>,
    pub active_tab_id: Option<String>,
}

#[derive(Default)]
struct WindowRecovery {
    lifecycle: Lifecycle,
    description: Option<Description>,
    revision: u64,
    dialog: Option<Token>,
    browser_exited: bool,
    description_bytes: usize,
    capture_control: bool,
}

impl WindowRecovery {
    fn begin_dialog(&mut self) -> Option<Token> {
        if self.dialog.is_some() || self.lifecycle.phase == Phase::Closing {
            return None;
        }
        let token = self.lifecycle.token();
        self.dialog = Some(token);
        Some(token)
    }

    fn finish_dialog(&mut self, token: Token) -> bool {
        if self.dialog != Some(token) {
            return false;
        }
        self.dialog = None;
        self.lifecycle.matches(token) && self.lifecycle.phase != Phase::Closing
    }
}

pub(crate) fn closing_all(app: &AppHandle) {
    if let Ok(mut windows) = app.state::<Recovery>().windows.lock() {
        for entry in windows.values_mut() {
            entry.lifecycle.closing();
        }
    }
}

fn finish_dialog(app: &AppHandle, label: &str, token: Token) -> bool {
    app.state::<Recovery>()
        .windows
        .lock()
        .ok()
        .is_some_and(|mut windows| {
            windows
                .get_mut(label)
                .is_some_and(|entry| entry.finish_dialog(token))
        })
}

pub struct Recovery {
    instance: String,
    windows: Mutex<HashMap<String, WindowRecovery>>,
}

pub(crate) fn output_generation(app: &AppHandle, label: &str) -> Option<u64> {
    app.state::<Recovery>()
        .windows
        .lock()
        .ok()
        .and_then(|windows| windows.get(label).map(|w| w.lifecycle.generation))
}

pub(crate) fn renderer_is_current(app: &AppHandle, label: &str, generation: Option<u64>) -> bool {
    app.state::<Recovery>()
        .windows
        .lock()
        .ok()
        .is_some_and(|windows| {
            windows
                .get(label)
                .is_some_and(|entry| entry.lifecycle.permits_output(generation))
        })
}

/// Hold this lock until channel registration finishes. Termination takes the
/// same lock before revoking outputs, so late create/attach cannot resurrect a
/// dead channel. A stale creation still keeps its native process alive.
pub(crate) fn register_output(
    app: &AppHandle,
    label: &str,
    generation: Option<u64>,
    register: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let state = app.state::<Recovery>();
    let windows = state.windows.lock().map_err(|_| "Recovery lock failed")?;
    let Some(entry) = windows.get(label) else {
        return Ok(());
    };
    if !entry.lifecycle.permits_output(generation) {
        return Ok(());
    }
    register()
}

impl Default for Recovery {
    fn default() -> Self {
        Self {
            instance: uuid::Uuid::new_v4().to_string(),
            windows: Mutex::new(HashMap::new()),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    version: u8,
    instance_id: String,
    generation: u64,
    revision: u64,
    recovering: bool,
    description: Option<Description>,
    limitation: &'static str,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn validate_description(description: &Description) -> Result<(), String> {
    if description.tabs.len() > MAX_TABS
        || serde_json::to_vec(description)
            .map_err(|_| "Invalid recovery description")?
            .len()
            > MAX_DESCRIPTION
        || description.tabs.iter().any(|t| {
            t.id.len() > 256
                || t.title.len() > 512
                || t.kind.len() > 64
                || t.saved_session_id.as_ref().is_some_and(|s| s.len() > 256)
                || t.terminal_session_id
                    .as_ref()
                    .is_some_and(|s| s.len() > 256)
        })
    {
        return Err("Recovery description exceeds budget".into());
    }
    let mut ids = std::collections::HashSet::new();
    if description
        .tabs
        .iter()
        .any(|t| t.id.is_empty() || !ids.insert(&t.id))
        || description
            .active_tab_id
            .as_ref()
            .is_some_and(|id| !ids.contains(id))
    {
        return Err("Invalid recovery tab identity".into());
    }
    Ok(())
}

#[tauri::command]
pub fn recovery_get(
    window: WebviewWindow,
    state: tauri::State<'_, Recovery>,
) -> Result<Bootstrap, String> {
    let windows = state.windows.lock().map_err(|_| "Recovery lock failed")?;
    let default = WindowRecovery::default();
    let entry = windows.get(window.label()).unwrap_or(&default);
    Ok(Bootstrap {
        version: 1,
        instance_id: state.instance.clone(),
        generation: entry.lifecycle.generation,
        revision: entry.revision,
        recovering: entry.lifecycle.phase != Phase::Healthy,
        description: entry.description.clone(),
        limitation: "terminal-state-unverified",
    })
}

#[tauri::command]
pub fn recovery_update(
    window: WebviewWindow,
    state: tauri::State<'_, Recovery>,
    instance_id: String,
    revision: u64,
    description: Description,
) -> Result<(), String> {
    validate_description(&description)?;
    if state.instance != instance_id {
        return Err("Recovery instance mismatch".into());
    }
    let mut windows = state.windows.lock().map_err(|_| "Recovery lock failed")?;
    let bytes = serde_json::to_vec(&description)
        .map_err(|_| "Invalid recovery description")?
        .len();
    let others: usize = windows
        .iter()
        .filter(|(label, _)| label.as_str() != window.label())
        .map(|(_, entry)| entry.description_bytes)
        .sum();
    if others.saturating_add(bytes) > MAX_DESCRIPTION {
        return Err("Global recovery description budget exceeded".into());
    }
    let Some(entry) = windows.get_mut(window.label()) else {
        return Ok(());
    };
    if entry.lifecycle.phase != Phase::Healthy || revision <= entry.revision {
        return Err("Stale recovery description".into());
    }
    entry.description = Some(description);
    entry.description_bytes = bytes;
    entry.revision = revision;
    Ok(())
}

#[tauri::command]
pub fn recovery_ready(
    window: WebviewWindow,
    state: tauri::State<'_, Recovery>,
    instance_id: String,
    generation: u64,
) -> Result<(), String> {
    if state.instance != instance_id {
        return Err("Recovery instance mismatch".into());
    }
    let mut windows = state.windows.lock().map_err(|_| "Recovery lock failed")?;
    let entry = windows
        .get_mut(window.label())
        .ok_or("Unknown recovery window")?;
    if !entry.lifecycle.ready(generation) {
        return Err("Stale recovery handshake".into());
    }
    drop(windows);
    record(window.app_handle(), window.label(), "ready", "limited-ui");
    Ok(())
}

// Dedicated low-frequency, bounded release log. Never pass engine error text,
// terminal content, tab titles, credentials or command arguments to this writer.
fn record(app: &AppHandle, label: &str, event: &str, reason: &str) {
    record_with_metrics(app, label, event, reason, None);
}

fn record_with_metrics(
    app: &AppHandle,
    label: &str,
    event: &str,
    reason: &str,
    metrics: Option<&str>,
) {
    use std::io::Write;
    static LOCK: Mutex<()> = Mutex::new(());
    let Ok(_guard) = LOCK.lock() else {
        return;
    };
    let Ok(dir) = app.path().app_log_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("webview-recovery.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() >= 2 * 1024 * 1024) {
        let _ = std::fs::remove_file(dir.join("webview-recovery.2.log"));
        let _ = std::fs::rename(
            dir.join("webview-recovery.1.log"),
            dir.join("webview-recovery.2.log"),
        );
        let _ = std::fs::rename(&path, dir.join("webview-recovery.1.log"));
    }
    // Labels can contain session IDs; log a hash instead, not their contents.
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    label.hash(&mut hash);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let suffix = metrics.map(|m| format!(" {m}")).unwrap_or_default();
        let _ = writeln!(
            file,
            "{} version={} window={:x} event={} reason={}{suffix}",
            now(),
            app.package_info().version,
            hash.finish(),
            event,
            reason
        );
    }
}

pub fn terminated(app: &AppHandle, label: &str, reason: &'static str) {
    let handle = app.clone();
    let label = label.to_owned();
    let _ = app.run_on_main_thread(move || {
        let state = handle.state::<Recovery>();
        let Ok(mut windows) = state.windows.lock() else {
            return;
        };
        let Some(entry) = windows.get_mut(&label) else {
            return;
        };
        if reason == "browser-exited" {
            entry.browser_exited = true;
        }
        let reload_supported = !entry.browser_exited;
        let capture_control = entry.capture_control;
        if !entry.lifecycle.terminated(now()) {
            return;
        }
        let metrics = diagnostics::format_termination_metrics(entry.description.as_ref());
        drop(windows);
        // Stop delivery to the dead renderer, not its PTY/SSH or other windows.
        let app_state = handle.state::<crate::state::AppState>();
        crate::terminal::revoke_window_outputs(&app_state, &label);
        crate::servers::release_tab_lock_for_window(&app_state, &label);
        record_with_metrics(&handle, &label, "terminated", reason, Some(&metrics));
        if capture_control {
            crate::screenshot::stop_orphaned_capture_controls(&handle);
            return;
        }
        // Main and notes normally draw their close control inside the renderer.
        // Expose real OS chrome on failure so Later never strands a white window.
        if let Some(window) = handle.get_webview_window(&label) {
            let _ = window.set_fullscreen(false);
            if window.set_decorations(true).is_err() {
                record(&handle, &label, "native-controls-failed", "decorations");
            }
        }
        // Main owns dictation. Stop capture, not PTYs/services/AI jobs. Other
        // native recording/scroll controls remain usable in their own windows.
        if label == "main" {
            crate::voice::commands::stop_orphaned_capture();
        }
        failure_dialog(&handle, &label, reload_supported);
    });
}

fn failure_dialog(app: &AppHandle, label: &str, reload_supported: bool) {
    let state = app.state::<Recovery>();
    let Ok(mut windows) = state.windows.lock() else {
        return;
    };
    let Some(entry) = windows.get_mut(label) else {
        return;
    };
    let Some(token) = entry.begin_dialog() else {
        return;
    };
    drop(windows);
    let handle = app.clone();
    let label = label.to_owned();
    let message = if reload_supported {
        "界面渲染进程已退出。原终端和后台任务未被关闭。重试仅恢复标签说明；终端画面、未保存编辑及操作结果可能不完整，不会重发命令、SQL或邮件。选择稍后处理后，可使用窗口关闭按钮再次打开原生恢复选项。"
    } else {
        "浏览器进程已退出，当前平台不能安全重建此窗口。原终端和后台任务未被关闭；请稍后核对任务，不要直接重启应用。"
    };
    let buttons = if reload_supported {
        MessageDialogButtons::OkCancelCustom("重试界面".into(), "稍后处理".into())
    } else {
        MessageDialogButtons::OkCustom("稍后处理".into())
    };
    app.dialog()
        .message(message)
        .title("Taomni 界面恢复")
        .buttons(buttons)
        .show(move |retry| {
            if finish_dialog(&handle, &label, token) && retry && reload_supported {
                manual_retry(&handle, &label);
            }
        });
}

fn manual_retry(app: &AppHandle, label: &str) {
    let state = app.state::<Recovery>();
    let generation = state.windows.lock().ok().and_then(|mut w| {
        w.get_mut(label)
            .filter(|entry| !entry.browser_exited)
            .and_then(|entry| {
                entry.lifecycle.retry(now())?;
                Some(entry.lifecycle.token())
            })
    });
    let Some(token) = generation else {
        record(app, label, "retry-deferred", "cooldown-or-browser-exited");
        app.dialog().message("此窗口暂不能重试：浏览器进程已退出，或距离上次尝试不足60秒。后台任务未被关闭。满60秒后可使用窗口关闭按钮，再次选择“重试界面”；不会自动重试。")
            .title("Taomni 界面恢复").show(|_| {});
        return;
    };
    record(app, label, "retry", "manual");
    let handle = app.clone();
    let label = label.to_owned();
    let _ = app.run_on_main_thread(move || {
        if !handle
            .state::<Recovery>()
            .windows
            .lock()
            .ok()
            .is_some_and(|windows| {
                windows.get(&label).is_some_and(|entry| {
                    entry.lifecycle.matches(token) && entry.lifecycle.phase == Phase::Recovering
                })
            })
        {
            return;
        }
        let result = handle
            .get_webview_window(&label)
            .ok_or(())
            .and_then(|w| w.reload().map_err(|_| ()));
        if result.is_err() {
            if let Ok(mut windows) = handle.state::<Recovery>().windows.lock() {
                if let Some(entry) = windows
                    .get_mut(&label)
                    .filter(|entry| entry.lifecycle.matches(token))
                {
                    entry.lifecycle.timeout(token.generation);
                }
            }
            failure_dialog(&handle, &label, true);
            return;
        }
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            let expired = handle
                .state::<Recovery>()
                .windows
                .lock()
                .ok()
                .is_some_and(|mut w| {
                    w.get_mut(&label).is_some_and(|e| {
                        e.lifecycle.matches(token) && e.lifecycle.timeout(token.generation)
                    })
                });
            if expired {
                record(&handle, &label, "failed", "bootstrap-timeout");
                failure_dialog(&handle, &label, true);
            }
        });
    });
}

#[derive(Debug, PartialEq, Eq)]
enum CloseChoice {
    Retry,
    Exit,
    Keep,
}

fn close_choice(result: MessageDialogResult, retry_available: bool) -> CloseChoice {
    match result {
        MessageDialogResult::Custom(label) if label == "重试界面" && retry_available => {
            CloseChoice::Retry
        }
        MessageDialogResult::Custom(label) if label == "退出应用" => CloseChoice::Exit,
        MessageDialogResult::Yes if retry_available => CloseChoice::Retry,
        MessageDialogResult::No if retry_available => CloseChoice::Exit,
        MessageDialogResult::Ok | MessageDialogResult::Yes if !retry_available => CloseChoice::Exit,
        _ => CloseChoice::Keep,
    }
}

pub fn install(window: &WebviewWindow) {
    diagnostics::mark_started();
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    if let Ok(mut windows) = app.state::<Recovery>().windows.lock() {
        windows.entry(label.clone()).or_default();
    }
    record(&app, &label, "registered", "native-hook");
    let close_app = app.clone();
    let close_label = label.clone();
    window.on_window_event(move |event| match event {
        tauri::WindowEvent::CloseRequested { api, .. } => {
            let state = close_app.state::<Recovery>();
            let Ok(mut windows) = state.windows.lock() else { api.prevent_close(); return; };
            let Some(entry) = windows.get_mut(&close_label) else { return; };
            if !entry.lifecycle.needs_native_close() { return; }
            api.prevent_close();
            let retry_available = entry.lifecycle.phase == Phase::Failed && !entry.browser_exited;
            let Some(token) = entry.begin_dialog() else { return; };
            drop(windows);
            let app = close_app.clone();
            let label = close_label.clone();
            let buttons = if retry_available {
                MessageDialogButtons::YesNoCancelCustom("重试界面".into(), "退出应用".into(), "保留后台".into())
            } else {
                MessageDialogButtons::OkCancelCustom("退出应用".into(), "保留后台".into())
            };
            app.clone().dialog().message(
                "退出应用会结束后台任务，并先清理 SocksCap 网络接管。选择保留后台可继续等待；再次使用窗口关闭按钮可打开这些选项。界面重试间隔至少60秒。"
            ).title("Taomni 恢复选项").buttons(buttons)
            .show_with_result(move |result| {
                if !finish_dialog(&app, &label, token) { return; }
                match close_choice(result, retry_available) {
                    CloseChoice::Retry => manual_retry(&app, &label),
                    CloseChoice::Keep => {},
                    CloseChoice::Exit => {
                        tauri::async_runtime::spawn(async move {
                            // The recovery dialog is native and can outlive the shell WebView.
                            // It still goes through the same document and shutdown checks.
                            if let Err(error) = crate::runtime::shutdown::request(
                                app.clone(),
                                crate::runtime::shutdown::ExitAction::Quit(None),
                            ).await {
                                app.dialog().message(format!("安全退出未完成，应用与后台任务仍保留。\n{error}\n请核对网络清理错误，再使用窗口关闭按钮重试。"))
                                    .title("Taomni 未退出").show(|_| {});
                            }
                        });
                    }
                }
            });
        }
        tauri::WindowEvent::Destroyed => {
            close_app.state::<crate::state::AppState>().core.document_edits.close_window(&close_label);
            crate::servers::release_tab_lock_for_window(&close_app.state::<crate::state::AppState>(), &close_label);
            if let Ok(mut windows) = close_app.state::<Recovery>().windows.lock() { windows.remove(&close_label); }
        }
        _ => {}
    });
    install_hooks(window);
}

/// Detect-only for recording/scroll controls. Never use ordinary-window close,
/// replacement, reload or metadata restoration for capture surfaces.
pub(crate) fn install_capture_control(window: &WebviewWindow) {
    let state = window.app_handle().state::<Recovery>();
    if let Ok(mut windows) = state.windows.lock() {
        windows
            .entry(window.label().to_owned())
            .or_default()
            .capture_control = true;
    }
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            if let Ok(mut windows) = app.state::<Recovery>().windows.lock() {
                windows.remove(&label);
            }
        }
    });
    install_hooks(window);
}

fn install_hooks(window: &WebviewWindow) {
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::WebViewExt;
        let failure_app = app.clone();
        let failure_label = label.clone();
        if window
            .with_webview(move |view| {
                view.inner()
                    .connect_web_process_terminated(move |_, reason| {
                        let reason = match reason {
                            webkit2gtk::WebProcessTerminationReason::Crashed => "crashed",
                            webkit2gtk::WebProcessTerminationReason::ExceededMemoryLimit => {
                                "memory-limit"
                            }
                            _ => "terminated",
                        };
                        terminated(&failure_app, &failure_label, reason);
                    });
            })
            .is_err()
        {
            record(&app, &label, "hook-failed", "linux");
        }
    }
    #[cfg(target_os = "windows")]
    {
        use webview2_com::{Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler};
        let failure_app = app.clone();
        let failure_label = label.clone();
        let log_app = app.clone();
        let log_label = label.clone();
        let _ = window.with_webview(move |view| unsafe {
            let result = (|| -> windows::core::Result<()> {
                let core = view.controller().CoreWebView2()?;
                let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND(0);
                        args.ProcessFailedKind(&mut kind)?;
                        match kind {
                            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                                terminated(&failure_app, &failure_label, "renderer-exited")
                            }
                            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                                terminated(&failure_app, &failure_label, "browser-exited")
                            }
                            _ => {} // GPU, frame and unresponsive events are not renderer death.
                        }
                    }
                    Ok(())
                }));
                let mut token = 0;
                core.add_ProcessFailed(&handler, &mut token)?;
                // WebView owns the handler until destruction; no global COM reference.
                Ok(())
            })();
            if result.is_err() {
                record(&log_app, &log_label, "hook-failed", "windows");
            }
        });
    }
}

#[cfg(test)]
mod tests;
