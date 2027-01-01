pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::update::updater_platform,
        crate::update::qa_updater_check,
        crate::update::updater_check,
        crate::update::exit_install::updater_download_for_exit,
        crate::update::exit_install::updater_install_on_exit,
    ];
    handler(invoke)
}
