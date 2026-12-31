pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::storage::storage_status,
        crate::storage::storage_connect,
        crate::storage::storage_new_code,
        crate::storage::storage_run,
        crate::storage::storage_cancel,
    ];
    handler(invoke)
}
