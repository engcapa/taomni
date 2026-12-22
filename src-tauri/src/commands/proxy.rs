pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::proxy::editor::commands::proxy_editor_options,
        crate::proxy::editor::commands::proxy_editor_stage,
        crate::proxy::editor::commands::proxy_editor_discard,
        crate::proxy::editor::commands::proxy_editor_test,
        crate::proxy::editor::commands::proxy_editor_save_session,
        crate::proxy::get_app_proxy_config,
        crate::proxy::save_app_proxy_config,
        crate::proxy::get_app_proxy_url,
    ];
    handler(invoke)
}
