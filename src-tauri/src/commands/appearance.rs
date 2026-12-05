pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::appearance::list_system_fonts,
        crate::appearance::read_system_font,
    ];
    handler(invoke)
}
