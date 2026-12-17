//! One WebView environment per isolated QA application. WebView2 rejects a
//! second view with different browser arguments for an existing profile.
use tauri::{AppHandle, WebviewWindowBuilder};

#[cfg(windows)]
static QA_SHELL_ARGUMENTS: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// EdgeDriver injects overrides that take precedence over WebView2's explicit
/// options. Keep them on the shell builders only. Otherwise an isolated site
/// tries to reuse the shell profile with incompatible proxy arguments.
#[cfg(windows)]
pub(crate) fn prepare_qa_driver(identifier: &str) {
    if identifier != crate::QA_APP_ID
        || (std::env::var_os("NEWMOB_DATA_DIR").is_none()
            && std::env::var_os("TAOMNI_QA_WEBVIEW_DIR").is_none())
    {
        return;
    }
    let Ok(arguments) = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS") else {
        return;
    };
    if !arguments.contains("--remote-debugging-port=") {
        return;
    }
    let _ = QA_SHELL_ARGUMENTS.set(arguments);
    // SAFETY: Windows permits environment changes. Run once before building
    // any windows, never swap process overrides during a navigation.
    unsafe {
        std::env::remove_var("WEBVIEW2_USER_DATA_FOLDER");
        std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS");
    }
}

pub(crate) fn configure<'a>(
    app: &AppHandle,
    mut builder: WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let asset_app = app.clone();
    builder = builder.on_web_resource_request(move |request, response| {
        crate::plugin::protocol::serve_app_resource(&asset_app, request, response);
    });
    let qa_webview_override = std::env::var("TAOMNI_QA_WEBVIEW_DIR")
        .ok()
        .map(|raw| std::path::PathBuf::from(raw.trim()))
        .filter(|path| path.is_absolute());
    if app.config().identifier == crate::QA_APP_ID
        && (std::env::var_os("NEWMOB_DATA_DIR").is_some() || qa_webview_override.is_some())
    {
        if let Some(directory) = qa_webview_override.or_else(|| {
            crate::resolved_app_data_dir(app)
                .ok()
                .map(|dir| dir.join("webview"))
        }) {
            let _ = std::fs::create_dir_all(&directory);
            builder = builder.data_directory(directory);
        }
        #[cfg(target_os = "windows")]
        if let Some(arguments) = QA_SHELL_ARGUMENTS
            .get()
            .cloned()
            .or_else(|| std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok())
        {
            if !arguments.trim().is_empty() {
                builder = builder.additional_browser_args(&arguments);
            }
        }
        #[cfg(target_os = "macos")]
        if std::env::var("TAOMNI_QA_WEBDRIVER_PORT")
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .is_some_and(|port| port != 0)
        {
            // The real ARD fixture switches the console to its disposable
            // account. Keep this opt-in QA view's JS bridge responsive while
            // it is in the runner's background login session. Production and
            // manual QA launches retain the default scheduling policy.
            builder = builder
                .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled);
        }
    }
    builder
}
