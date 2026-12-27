// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod windows_update_relaunch;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    #[cfg(target_os = "linux")]
    if first.as_deref().and_then(std::ffi::OsStr::to_str)
        == Some(taomni_lib::linux_webkit_launch::HELPER_ARG)
    {
        if args.next().is_some() {
            std::process::exit(64);
        }
        // Same desktop defaults in this fresh process, before starting GTK.
        unsafe { taomni_lib::linux_startup::prepare_desktop_environment() };
        std::process::exit(taomni_lib::linux_webkit_launch::helper());
    }
    if first.as_deref().and_then(std::ffi::OsStr::to_str) == Some(taomni_lib::PLUGIN_WATCHDOG_ARG) {
        std::process::exit(taomni_lib::run_plugin_watchdog(args));
    }
    let maintenance = match first.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some(taomni_lib::MAIL_MAINTENANCE_ARG) => Some(taomni_lib::run_mail_maintenance(args)),
        Some(taomni_lib::MFA_MAINTENANCE_ARG) => Some(taomni_lib::run_mfa_maintenance(args)),
        Some(taomni_lib::MFA_RESTART_HELPER_ARG) => Some(taomni_lib::run_mfa_restart_helper(args)),
        _ => None,
    };
    if let Some(result) = maintenance {
        if let Err(error) = result {
            eprintln!("Module maintenance failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--headless") {
        std::process::exit(taomni_lib::mobile::headless::run());
    }
    if std::env::args().nth(1).as_deref() == Some("--ssh-stdio-forward") {
        std::process::exit(taomni_lib::terminal::openssh::stdio_forward());
    }
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--screenshot-scroll-input") {
        std::process::exit(taomni_lib::run_screenshot_scroll_input());
    }
    #[cfg(windows)]
    if windows_update_relaunch::handoff_to_desktop() {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: The desktop runtime has not started any threads yet.
        // WebKit subprocesses inherit the JSC defaults when the first view is created.
        unsafe { taomni_lib::linux_startup::prepare_desktop_environment() };
    }
    taomni_lib::enable_plugin_watchdog_exec();
    taomni_lib::run();
}
