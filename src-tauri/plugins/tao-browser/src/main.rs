#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::io::Result<()> {
    #[cfg(all(
        windows,
        any(target_arch = "x86_64", target_arch = "aarch64"),
        feature = "windows-cef-candidate"
    ))]
    if cfg!(feature = "windows-cef-release") || option_env!("TAOMNI_CEF_RUNTIME_SHA256").is_some() {
        return taomni_plugin_tao_browser::windows::serve_installed();
    }
    #[cfg(all(unix, feature = "posix-cef-release"))]
    return taomni_plugin_tao_browser::posix::serve_installed();
    #[cfg(not(all(unix, feature = "posix-cef-release")))]
    taomni_plugin_tao_browser::serve_stdio()
}
