//! WebView2 environment lifecycle, explicit egress arguments and site data.
//!
//! One environment is created per profile with its own `UserDataFolder` under
//! the profile's isolated `browser/sites/<profile-id>/data` directory. The
//! Chromium network stack is configured only through fixed browser arguments:
//! `--no-proxy-server` for explicit direct mode, or `--proxy-server=...` for a
//! resolved explicit HTTP/SOCKS5 proxy (with loopback bypass disabled so QA
//! loopback origins also obey the route). Credentialed upstream proxies are
//! rejected fail-closed because WebView2 offers no supported proxy-auth hook;
//! `caps()` reports that limitation and never falls back to direct.

use super::super::site::SitePaths;
use super::{PlatformInner, proxy_failed};
use crate::browser::model::BrowserError;
use std::sync::mpsc;
use std::time::Duration;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, GetAvailableCoreWebView2BrowserVersionString,
    ICoreWebView2_13, ICoreWebView2Environment, ICoreWebView2EnvironmentOptions,
    ICoreWebView2Profile2,
};
use webview2_com::{
    ClearBrowsingDataCompletedHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2EnvironmentCompletedHandler, take_pwstr,
};
use windows::Win32::Foundation::{E_POINTER, E_UNEXPECTED};
use windows::core::{Interface, PCWSTR, PWSTR};

const ENV_TIMEOUT: Duration = Duration::from_secs(20);

/// WebView2 runtime version and whether the engine is usable. Plain loader API,
/// safe before any environment or window exists.
pub(super) fn engine_info() -> (String, bool, Option<&'static str>) {
    let mut version = PWSTR::null();
    let result = unsafe {
        GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version as *mut _)
    };
    let version = if result.is_ok() {
        take_pwstr(version)
    } else {
        String::new()
    };
    if version.trim().is_empty() {
        return (
            "WebView2 (runtime unavailable)".to_string(),
            false,
            Some("engine-unavailable"),
        );
    }
    (format!("WebView2 {version}"), true, None)
}

/// Numeric runtime comparison; WebView2 evergreen versions (`131.x`) and
/// SDK-style versions (`1.0.2903.40`) both compare by component.
pub(super) fn version_at_least(version: &str, want: (u64, u64, u64, u64)) -> bool {
    let mut parts = version
        .split(|ch: char| !ch.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<u64>().unwrap_or(0));
    let got = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    got >= want
}

/// The `Find` API (`ICoreWebView2_28`/`ICoreWebView2Environment15`) requires a
/// runtime from the 1.0.2903.40 SDK generation.
pub(super) fn supports_find(engine_version: &str) -> bool {
    let version = engine_version
        .strip_prefix("WebView2 ")
        .unwrap_or(engine_version);
    version_at_least(version, (1, 0, 2903, 40))
}

/// Fixed browser arguments for a route. Direct mode never consults system or
/// environment proxies; proxy routes send every target (including loopback)
/// through the explicit proxy.
pub(super) fn browser_arguments(proxy_url: Option<&str>) -> String {
    let mut arguments =
        String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
    match proxy_url {
        Some(proxy) => {
            arguments.push_str(" --proxy-server=");
            arguments.push_str(proxy);
            // Chromium bypasses loopback by default; an explicit route must
            // also govern loopback targets (the Linux forwarder behaves so).
            arguments.push_str(" --proxy-bypass-list=<-loopback>");
        }
        None => arguments.push_str(" --no-proxy-server"),
    }
    arguments
}

/// Create the isolated profile environment on the UI thread.
pub(super) fn create_environment(
    inner: &PlatformInner,
    expected_key: &str,
) -> Result<ICoreWebView2Environment, BrowserError> {
    let route = inner.route_snapshot()?;
    if route.key != expected_key {
        return Err(proxy_failed("route-changed"));
    }
    let sites = SitePaths::for_profile(&inner.paths);
    sites.ensure()?;
    let data_dir = windows::core::HSTRING::from(sites.data.to_string_lossy().to_string());
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_additional_browser_arguments(browser_arguments(route.proxy_url.as_deref()));
    }
    let (tx, rx) = mpsc::channel();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            let result = (|| {
                error_code?;
                environment.ok_or_else(|| windows::core::Error::from(E_POINTER))
            })();
            tx.send(result)
                .map_err(|_| windows::core::Error::from(E_UNEXPECTED))
        },
    ));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &data_dir,
            &ICoreWebView2EnvironmentOptions::from(options),
            &handler,
        )
        .map_err(|_| BrowserError::unavailable("environment"))?;
    }
    match webview2_com::wait_with_pump(rx) {
        Ok(Ok(environment)) => Ok(environment),
        _ => Err(BrowserError::unavailable("environment")),
    }
}

/// Clear the profile's browsing data. With live views the engine clears the
/// profile's data in place (the `UserDataFolder` stays locked); when no view
/// remains the environment is dropped so the isolated site directory can be
/// removed. Must be called on the UI thread.
pub(super) fn clear_browsing_data(inner: &PlatformInner) -> Result<(), BrowserError> {
    let webview = super::state::first_webview(inner.id);
    if let Some(webview) = webview {
        let profile = unsafe {
            webview
                .cast::<ICoreWebView2_13>()
                .map_err(|_| BrowserError::unavailable("profile"))?
                .Profile()
                .map_err(|_| BrowserError::unavailable("profile"))?
        };
        let profile = profile
            .cast::<ICoreWebView2Profile2>()
            .map_err(|_| BrowserError::unavailable("profile"))?;
        let (tx, rx) = mpsc::channel();
        let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
            let _ = tx.send(result.is_ok());
            Ok(())
        }));
        unsafe {
            profile
                .ClearBrowsingDataAll(&handler)
                .map_err(|_| BrowserError::storage("site-clear"))?;
        }
        match wait_for_clear(rx) {
            Some(true) => Ok(()),
            _ => Err(BrowserError::storage("site-clear")),
        }
    } else {
        super::state::drop_env(inner.id);
        SitePaths::for_profile(&inner.paths).remove()
    }
}

// WebView2 posts the completion callback back to this STA. A blocking
// channel receive on the UI thread starves it. Keep the existing deadline.
fn wait_for_clear(rx: mpsc::Receiver<bool>) -> Option<bool> {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
        PeekMessageW, PostQuitMessage, QS_ALLINPUT, TranslateMessage, WM_QUIT,
    };
    let deadline = std::time::Instant::now() + ENV_TIMEOUT;
    while std::time::Instant::now() < deadline {
        match rx.try_recv() {
            Ok(result) => return Some(result),
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let mut msg = MSG::default();
        unsafe {
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    PostQuitMessage(msg.wParam.0 as i32);
                    return None;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                let _ = MsgWaitForMultipleObjectsEx(None, 20, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_arguments_disable_all_proxies_and_proxy_arguments_override_loopback() {
        let direct = browser_arguments(None);
        assert!(direct.contains("--no-proxy-server"));
        assert!(!direct.contains("--proxy-server="));
        let proxy = browser_arguments(Some("http://127.0.0.1:8080"));
        assert!(proxy.contains("--proxy-server=http://127.0.0.1:8080"));
        assert!(proxy.contains("--proxy-bypass-list=<-loopback>"));
        assert!(!proxy.contains("--no-proxy-server"));
    }

    #[test]
    fn version_gate_accepts_evergreen_and_sdk_versions() {
        assert!(version_at_least("131.0.2903.86", (1, 0, 2903, 40)));
        assert!(version_at_least("1.0.2903.40", (1, 0, 2903, 40)));
        assert!(!version_at_least("1.0.2903.39", (1, 0, 2903, 40)));
        assert!(!supports_find("WebView2 (runtime unavailable)"));
        assert!(supports_find("WebView2 131.0.2903.86"));
    }
}
