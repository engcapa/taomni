//! Auto-update support helpers.
//!
//! The heavy lifting (download, minisign verification, install) is done by
//! `tauri-plugin-updater`. Core selects the allowed artifact and proxy.
//! An installer that exits must go through the document exit gate.
//!
//! The updater looks up `latest.json`'s `platforms` map with a key of the form
//! `{os}-{arch}` (e.g. `darwin-aarch64`). By default it uses the running
//! binary's own target, so an x86_64 build can never offer to switch the user
//! to the native arm64 build. We want to let the user choose (see
//! `claudedocs/auto-update-plan.md`), so the frontend asks this command which
//! targets are valid for the current OS/hardware and which one to recommend,
//! then passes the chosen target to `check({ target })`.

use serde::Serialize;

pub(crate) mod exit_install;

#[cfg(all(target_os = "macos", debug_assertions))]
mod qa;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QaUpdateMetadata {
    install_on_exit: bool,
    rid: tauri::ResourceId,
    current_version: String,
    version: String,
    body: Option<String>,
    raw_json: serde_json::Value,
}

#[derive(Serialize)]
pub struct QaUpdateCheck {
    configured: bool,
    update: Option<QaUpdateMetadata>,
}

/// QA renderer calls this only in its separately built bundle. Production
/// launches cannot redirect the updater or its installation path.
#[tauri::command]
pub async fn qa_updater_check(
    app: tauri::AppHandle,
    webview: tauri::Webview,
    target: Option<String>,
) -> Result<QaUpdateCheck, String> {
    if !cfg!(debug_assertions) || app.config().identifier != crate::QA_APP_ID {
        return Err("Updater QA is unavailable in production".into());
    }
    #[cfg(all(target_os = "macos", debug_assertions))]
    {
        let configured = crate::resolved_app_data_dir(&app)?
            .join("updater-qa.json")
            .exists();
        let update = qa::check(app, webview, target).await?;
        Ok(QaUpdateCheck { configured, update })
    }
    #[cfg(not(all(target_os = "macos", debug_assertions)))]
    {
        let _ = (webview, target);
        Ok(QaUpdateCheck {
            configured: false,
            update: None,
        })
    }
}

/// Resolve the update route inside Core, retaining the authenticated proxy
/// only in the updater resource. The renderer receives metadata and a handle.
#[tauri::command]
pub async fn updater_check(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    webview: tauri::Webview,
    target: Option<String>,
) -> Result<Option<QaUpdateMetadata>, String> {
    use tauri::Manager;
    use tauri_plugin_updater::UpdaterExt;

    if !crate::windowing::origin::main_shell_allowed(&app, &window) {
        return Err("Updater access denied".into());
    }
    let target = explicit_target(target, &updater_platform())?;
    let route = {
        let state = app.state::<crate::state::AppState>();
        let config =
            crate::proxy::AppProxyConfig::load_strict(&crate::proxy::default_app_proxy_path())?;
        let db = state.core.db.lock().map_err(|_| "Database unavailable")?;
        crate::proxy::resolve_strict_with_db(&config, Some(&db), Some(&state.core.vault))?
    };
    let builder = app.updater_builder();
    let builder = match target {
        Some(target) => builder.target(target),
        None => builder,
    };
    let builder = match route {
        Some(proxy) => builder.proxy(proxy.to_url().parse().map_err(|_| "Proxy URL is invalid")?),
        None => builder.no_proxy(),
    };
    // Native updater errors may contain a proxy URL. Do not return them to
    // renderer diagnostics or silently retry over a direct connection.
    let updater = builder
        .build()
        .map_err(|_| "Could not configure update transport")?;
    let Some(update) = updater
        .check()
        .await
        .map_err(|_| "Update check failed; check network and proxy settings")?
    else {
        return Ok(None);
    };
    Ok(Some(QaUpdateMetadata {
        install_on_exit: exit_install::requires_exit(),
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        body: update.body.clone(),
        raw_json: update.raw_json.clone(),
        rid: webview.resources_table().add(update),
    }))
}

/// Platform/architecture info used to drive the update-package selector.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterPlatform {
    /// Updater OS token: `"darwin" | "windows" | "linux"`.
    pub os: String,
    /// Updater key for the currently running binary, e.g. `"darwin-x86_64"`.
    pub native_target: String,
    /// Target we suggest installing (native arch preferred).
    pub recommended_target: String,
    /// Targets that can actually run on this machine, for the selector. Always
    /// contains `native_target`. Length 1 ⇒ the frontend hides the selector.
    pub candidates: Vec<String>,
    /// macOS only: the running x86_64 binary is translated by Rosetta on an
    /// Apple Silicon machine, so switching to the native arm64 build is worth
    /// recommending.
    pub is_rosetta: bool,
}

/// An absent override must stay absent: the upstream updater selects the
/// installed bundle type (deb/rpm/msi/nsis/appimage) before a generic key.
fn explicit_target(
    target: Option<String>,
    platform: &UpdaterPlatform,
) -> Result<Option<String>, String> {
    if target
        .as_ref()
        .is_some_and(|value| !platform.candidates.contains(value))
    {
        return Err("Unsupported updater target".into());
    }
    Ok(target)
}

/// Updater OS token for the build target.
fn os_token() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

/// Arch token matching Tauri's updater keys. We only ship `x86_64`/`aarch64`,
/// which line up with `std::env::consts::ARCH` exactly; 32-bit/armv7 would need
/// a remap (`x86` → `i686`, `arm` → `armv7`) before being offered.
fn arch_token() -> &'static str {
    std::env::consts::ARCH
}

/// Detect whether the current (x86_64) process is running under Rosetta 2 on
/// Apple Silicon. Returns `false` on every non-macOS platform and on native
/// arm64 / Intel macOS.
#[cfg(target_os = "macos")]
fn detect_rosetta() -> bool {
    // `sysctl.proc_translated`: 1 = translated (Rosetta), 0 = native,
    // absent (rc == -1, errno ENOENT) = the key doesn't exist ⇒ genuine Intel.
    let mut translated: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>() as libc::size_t;
    // SAFETY: `sysctlbyname` writes at most `size` bytes into `translated` and
    // updates `size`; the name is a valid NUL-terminated C string.
    let rc = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            &mut translated as *mut libc::c_int as *mut libc::c_void,
            &mut size as *mut libc::size_t,
            std::ptr::null_mut(),
            0,
        )
    };
    rc == 0 && translated == 1
}

#[cfg(not(target_os = "macos"))]
fn detect_rosetta() -> bool {
    false
}

/// Pure resolver so the matrix is unit-testable without touching the OS.
///
/// * `os` / `arch` — updater tokens for the running binary.
/// * `is_rosetta` — true only when an x86_64 macOS binary runs on Apple Silicon.
fn resolve(os: &str, arch: &str, is_rosetta: bool) -> UpdaterPlatform {
    let native_target = format!("{os}-{arch}");

    let (candidates, recommended_target) = match os {
        "darwin" => {
            if arch == "aarch64" {
                // Apple Silicon native: native arm64 + x86_64 (runs via Rosetta).
                (
                    vec!["darwin-aarch64".to_string(), "darwin-x86_64".to_string()],
                    "darwin-aarch64".to_string(),
                )
            } else if is_rosetta {
                // x86_64 binary on Apple Silicon: offer both, recommend native arm64.
                (
                    vec!["darwin-aarch64".to_string(), "darwin-x86_64".to_string()],
                    "darwin-aarch64".to_string(),
                )
            } else {
                // Genuine Intel Mac: arm64 won't run, so x86_64 only.
                (
                    vec!["darwin-x86_64".to_string()],
                    "darwin-x86_64".to_string(),
                )
            }
        }
        // Windows/Linux currently ship a single x86_64 artifact. When arm64
        // builds are added, extend these arms (and arch detection above).
        _ => (vec![native_target.clone()], native_target.clone()),
    };

    UpdaterPlatform {
        os: os.to_string(),
        native_target,
        recommended_target,
        candidates,
        is_rosetta,
    }
}

/// Frontend-facing command: see module docs.
#[tauri::command]
pub fn updater_platform() -> UpdaterPlatform {
    resolve(os_token(), arch_token(), detect_rosetta())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_override_preserves_installer_specific_lookup() {
        for os in ["linux", "windows", "darwin"] {
            let platform = resolve(os, "x86_64", false);
            assert_eq!(explicit_target(None, &platform).unwrap(), None);
        }
        let mac = resolve("darwin", "aarch64", false);
        assert_eq!(
            explicit_target(Some("darwin-x86_64".into()), &mac)
                .unwrap()
                .as_deref(),
            Some("darwin-x86_64")
        );
        assert!(explicit_target(Some("windows-x86_64".into()), &mac).is_err());
    }

    #[test]
    fn apple_silicon_native_offers_both_recommends_arm64() {
        let p = resolve("darwin", "aarch64", false);
        assert_eq!(p.native_target, "darwin-aarch64");
        assert_eq!(p.recommended_target, "darwin-aarch64");
        assert_eq!(p.candidates, vec!["darwin-aarch64", "darwin-x86_64"]);
        assert!(!p.is_rosetta);
    }

    #[test]
    fn rosetta_offers_both_recommends_native_arm64() {
        let p = resolve("darwin", "x86_64", true);
        // Running binary is x86_64...
        assert_eq!(p.native_target, "darwin-x86_64");
        // ...but we steer the user to the native build.
        assert_eq!(p.recommended_target, "darwin-aarch64");
        assert_eq!(p.candidates, vec!["darwin-aarch64", "darwin-x86_64"]);
        assert!(p.is_rosetta);
    }

    #[test]
    fn intel_mac_offers_x86_only() {
        let p = resolve("darwin", "x86_64", false);
        assert_eq!(p.native_target, "darwin-x86_64");
        assert_eq!(p.recommended_target, "darwin-x86_64");
        assert_eq!(p.candidates, vec!["darwin-x86_64"]);
        assert!(!p.is_rosetta);
    }

    #[test]
    fn windows_single_candidate_hides_selector() {
        let p = resolve("windows", "x86_64", false);
        assert_eq!(p.native_target, "windows-x86_64");
        assert_eq!(p.recommended_target, "windows-x86_64");
        assert_eq!(p.candidates, vec!["windows-x86_64"]);
    }

    #[test]
    fn linux_single_candidate() {
        let p = resolve("linux", "x86_64", false);
        assert_eq!(p.candidates, vec!["linux-x86_64"]);
        assert_eq!(p.recommended_target, "linux-x86_64");
    }
}
