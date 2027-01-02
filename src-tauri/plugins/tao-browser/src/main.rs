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
    #[cfg(all(
        feature = "posix-cef-candidate",
        any(
            all(
                target_os = "linux",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ),
            all(
                target_os = "macos",
                any(target_arch = "x86_64", target_arch = "aarch64")
            )
        )
    ))]
    {
        return taomni_plugin_tao_browser::serve_installed();
    }
    #[allow(unreachable_code)]
    taomni_plugin_tao_browser::serve_stdio()
}
