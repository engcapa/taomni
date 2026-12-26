use crate::{browser::service::RemoteOpenStage as Stage, mobile::Core};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use tauri::Manager;

pub const REMOTE_BROWSER_LABEL: &str = crate::browser::service::REMOTE_HOST_LABEL;
const MAX_BROWSER_URL_LEN: usize = 2048;

#[derive(Clone, Debug, Deserialize)]
pub struct BrowserOpenRequest {
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BrowserOpenResult {
    pub ok: bool,
    #[serde(default)]
    pub persistent_sites: bool,
    pub url: String,
    pub window_id: String,
    pub title: String,
}

/// Validates and normalizes a URL entered remotely before opening it on the server desktop.
pub fn normalize_browser_url(raw: &str) -> Result<url::Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_BROWSER_URL_LEN
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err("invalid_browser_url".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    let candidate = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_owned()
    } else if trimmed.contains("://")
        || matches!(
            lower.split(':').next(),
            Some("javascript" | "data" | "file" | "about" | "blob" | "tauri" | "mailto" | "tel")
        )
    {
        return Err("invalid_browser_url".into());
    } else if lower.starts_with("localhost")
        || lower.starts_with("127.")
        || lower.starts_with("[::1]")
        || lower.starts_with("0.0.0.0")
    {
        format!("http://{trimmed}")
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate).map_err(|_| "invalid_browser_url".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none_or(str::is_empty)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("invalid_browser_url".into());
    }
    Ok(parsed)
}

/// Opens or navigates the managed server-side browser window so desktop screen capture
/// (and Mobile Web / Feishu viewers when screen capture is enabled) can display it.
pub async fn open_browser(core: &Core, raw_url: &str) -> Result<BrowserOpenResult, String> {
    // D1/D2 retain the authenticated user's existing explicit address action
    // (including their own development site). This is not a site permission
    // or authorization to contact a second local origin from webpage content.
    let parsed = normalize_browser_url(raw_url)?;
    crate::browser::policy::validate_web_url(parsed.as_str())
        .map_err(|_| "invalid_browser_url".to_string())?;
    #[cfg(test)]
    if let Some(driver) = core.state().legacy.mobile.desktop.test_driver() {
        return driver.open_browser(&parsed);
    }
    let Core::Desktop(app) = core else {
        return Err("desktop_required".into());
    };
    // Serialize requests, not desktop input. Neither the caller nor the loaded
    // site obtains a shell lease or a way to approve a desktop operation.
    static WINDOW: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
        std::sync::OnceLock::new();
    let _permit = WINDOW
        .get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(1)))
        .clone()
        .try_acquire_owned()
        .map_err(|_| "desktop_browser_busy".to_string())?;
    Stage::ActorRequested.record(app);
    let state = core.state();
    let rt = &state.core.browser;
    rt.sync_generation();
    let existing = app.get_webview_window(REMOTE_BROWSER_LABEL);
    let service = rt
        .remote_actor(existing.is_none())
        .map_err(|_| "desktop_browser_unavailable".to_string())?;
    Stage::ActorReady.record(app);
    let prev_seq = state
        .legacy
        .mobile
        .desktop
        .browser_load_seq
        .load(Ordering::SeqCst);
    let window = if let Some(w) = existing {
        w
    } else {
        let dev = if cfg!(debug_assertions) {
            app.config().build.dev_url.clone()
        } else {
            None
        };
        let builder = tauri::WebviewWindowBuilder::new(
            app,
            REMOTE_BROWSER_LABEL,
            tauri::WebviewUrl::App("remote-browser-status.html".into()),
        )
        .title("Dedicated remote browser · 独立远控浏览器")
        .inner_size(1120., 760.)
        .resizable(true)
        .visible(true)
        .focused(true)
        .incognito(true)
        .on_navigation(move |target| inert_host(target, dev.as_ref()));
        #[cfg(not(target_os = "linux"))]
        let builder = builder.center();
        Stage::BuildingInertHost.record(app);
        let w = builder
            .build()
            .map_err(|_| "desktop_browser_open_failed".to_string())?;
        let weak = std::sync::Arc::downgrade(&service);
        let handle = app.clone();
        let pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        w.on_window_event(move |e| {
            let Some(s) = weak.upgrade() else { return };
            match e {
                tauri::WindowEvent::Destroyed => {
                    let a = handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        a.state::<crate::AppState>().core.browser.remote_closed(&s)
                    });
                }
                tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. } => {
                    if !pending.swap(true, Ordering::AcqRel) {
                        let gate = pending.clone();
                        let app = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            gate.store(false, Ordering::Release);
                            if let Some(w) = app.get_webview_window(REMOTE_BROWSER_LABEL) {
                                let _ = s.remote_resize(&w);
                            }
                        });
                    }
                }
                _ => {}
            }
        });
        w
    };
    Stage::InertHostReady.record(app);
    // Ordinary Core route, native navigation validation, site permissions and
    // download/popup defaults run inside a separately owned physical actor.
    let a = app.clone();
    let w = window.clone();
    let url = parsed.to_string();
    let persistent_sites = tauri::async_runtime::spawn_blocking(move || {
        Stage::WorkerStarted.record(&a);
        service.remote_navigate(&a, &w, &url)
    })
    .await
    .map_err(|_| "desktop_browser_open_failed".to_string())?
    .map_err(|_| "desktop_browser_isolation_or_navigation_unavailable".to_string())?;
    let title = if persistent_sites {
        "Dedicated remote browser · 独立远控浏览器"
    } else {
        "Remote browser · Persistent login unavailable · 无法保留登录"
    }
    .to_string();
    Stage::FocusingHost.record(app);
    let _ = window.set_title(&title);
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    state
        .legacy
        .mobile
        .desktop
        .wait_browser_loaded(prev_seq, std::time::Duration::from_millis(1200))
        .await;
    Stage::ReturningResult.record(app);
    Ok(BrowserOpenResult {
        ok: true,
        url: parsed.to_string(),
        window_id: format!("tauri:{REMOTE_BROWSER_LABEL}"),
        title,
        persistent_sites,
    })
}
/// Only this packaged inert page can ever navigate the hosting Tauri webview.
/// Browser sites have no Tauri webview, no shell privileges and no IPC path.
fn inert_host(u: &url::Url, dev: Option<&url::Url>) -> bool {
    u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none()
        && u.path() == "/remote-browser-status.html"
        && ((u.port().is_none()
            && matches!(
                (u.scheme(), u.host_str()),
                ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
            ))
            || dev.is_some_and(|d| {
                matches!(d.scheme(), "http" | "https")
                    && matches!(d.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
                    && d.origin() == u.origin()
            }))
}
#[cfg(test)]
mod isolated_tests {
    use super::*;
    #[test]
    fn host_accepts_only_exact_packaged_placeholder_and_uses_no_script() {
        for u in [
            "tauri://localhost/remote-browser-status.html",
            "https://tauri.localhost/remote-browser-status.html",
        ] {
            assert!(inert_host(&url::Url::parse(u).unwrap(), None));
        }
        for u in [
            "https://example.test/remote-browser-status.html",
            "tauri://localhost/index.html",
            "http://tauri.localhost:8080/remote-browser-status.html",
            "tauri://localhost/remote-browser-status.html?url=other",
            "file:///remote-browser-status.html",
        ] {
            assert!(!inert_host(&url::Url::parse(u).unwrap(), None));
        }
        let html = include_str!("../../../../public/remote-browser-status.html");
        assert!(html.contains("default-src 'none'"));
        assert!(!html.contains("<script"));
    }
}
