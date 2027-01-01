pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::exit_app,
        crate::commands::application::restart_app,
        crate::commands::application::macos_perform_edit_action,
    ];
    handler(invoke)
}

#[tauri::command]
async fn restart_app(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    operation_id: Option<String>,
) -> Result<(), String> {
    crate::windowing::origin::require_lifecycle_owner(&app, &window)?;
    crate::runtime::shutdown::request(
        app,
        crate::runtime::shutdown::ExitAction::Restart(operation_id),
    )
    .await
}

/// Forward standard macOS Edit menu actions (`undo:`, `redo:`, `selectAll:`) to the
/// current key window's first responder when focus is outside a sandboxed Craft canvas.
#[tauri::command]
async fn macos_perform_edit_action(app: tauri::AppHandle, action: String) -> Result<(), String> {
    if !matches!(action.as_str(), "undo" | "redo" | "selectAll") {
        return Err("Unsupported macOS edit action".into());
    }
    #[cfg(target_os = "macos")]
    {
        app.run_on_main_thread(move || {
            use objc2::{class, msg_send, rc::Retained, runtime::AnyObject, sel};
            let selector = match action.as_str() {
                "undo" => sel!(undo:),
                "redo" => sel!(redo:),
                _ => sel!(selectAll:),
            };
            // SAFETY: AppKit responder dispatch runs on the main thread with a nil
            // target so macOS routes the action to the active key window's responder.
            unsafe {
                let application: Retained<AnyObject> =
                    msg_send![class!(NSApplication), sharedApplication];
                let _: bool = msg_send![
                    &*application,
                    sendAction: selector,
                    to: std::ptr::null::<AnyObject>(),
                    from: std::ptr::null::<AnyObject>()
                ];
            }
        })
        .map_err(|err| err.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
    }
    Ok(())
}
