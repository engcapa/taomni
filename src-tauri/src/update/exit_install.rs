//! For an installer that exits the application, installation must be a
//! committed ExitAction. Keep the signed bytes and transport in one opaque
//! resource belonging to the initiating WebView. Never accept either from JS.
use crate::{
    runtime::shutdown::{self, ExitAction},
    windowing::origin::require_lifecycle_owner,
};
use serde::Serialize;
use std::sync::Arc;
use tauri::{AppHandle, Manager, ResourceId, Webview, WebviewWindow, ipc::Channel};
use tauri_plugin_updater::Update;

const UNAVAILABLE: &str = "update-resource-unavailable";

#[derive(Serialize)]
#[serde(tag = "event", content = "data", rename_all_fields = "camelCase")]
pub(crate) enum Progress {
    Started { content_length: Option<u64> },
    Progress { chunk_length: usize },
    Finished,
}

pub(crate) struct ExitInstall {
    update: Arc<Update>,
    bytes: Vec<u8>,
}

impl tauri::Resource for ExitInstall {}

impl ExitInstall {
    /// Called only by the worker which owns the approved document freeze.
    /// The upstream Windows installer normally terminates this process.
    pub(crate) fn install_after_shutdown(&self) -> Result<(), &'static str> {
        if !requires_exit() {
            return Err(UNAVAILABLE);
        }
        self.update
            .install(&self.bytes)
            .map_err(|_| "Could not launch the signed installer")
    }
}

pub(super) fn requires_exit() -> bool {
    cfg!(target_os = "windows")
}

fn ensure_current<T>(first: &Arc<T>, current: &Arc<T>) -> Result<(), String> {
    if Arc::ptr_eq(first, current) {
        Ok(())
    } else {
        Err(UNAVAILABLE.into())
    }
}

#[tauri::command]
pub(crate) async fn updater_download_for_exit(
    app: AppHandle,
    window: WebviewWindow,
    webview: Webview,
    rid: ResourceId,
    on_event: Channel<Progress>,
) -> Result<ResourceId, String> {
    require_lifecycle_owner(&app, &window)?;
    if !requires_exit() {
        return Err(UNAVAILABLE.into());
    }
    let update = webview
        .resources_table()
        .get::<Update>(rid)
        .map_err(|_| UNAVAILABLE)?;
    let mut started = false;
    // The plugin verifies the download against its configured release key
    // before returning. Do not project errors containing authenticated URLs.
    let bytes = update
        .download(
            |chunk_length, content_length| {
                if !started {
                    started = true;
                    let _ = on_event.send(Progress::Started { content_length });
                }
                let _ = on_event.send(Progress::Progress { chunk_length });
            },
            || {},
        )
        .await
        .map_err(|_| "Update download or signature verification failed")?;
    require_lifecycle_owner(&app, &window)?;
    let mut resources = webview.resources_table();
    let current = resources.get::<Update>(rid).map_err(|_| UNAVAILABLE)?;
    ensure_current(&update, &current)?;
    let handle = resources.add(ExitInstall { update, bytes });
    drop(resources);
    if on_event.send(Progress::Finished).is_err() {
        let _ = webview.resources_table().close(handle);
        return Err(UNAVAILABLE.into());
    }
    Ok(handle)
}

#[tauri::command]
pub(crate) async fn updater_install_on_exit(
    app: AppHandle,
    window: WebviewWindow,
    webview: Webview,
    download_rid: ResourceId,
    operation_id: Option<String>,
) -> Result<(), String> {
    require_lifecycle_owner(&app, &window)?;
    if !requires_exit() {
        return Err(UNAVAILABLE.into());
    }
    let pending = webview
        .resources_table()
        .get::<ExitInstall>(download_rid)
        .map_err(|_| UNAVAILABLE)?;
    shutdown::request(app, ExitAction::InstallUpdate(pending, operation_id)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_and_reused_handle_cannot_publish_late_bytes() {
        let original = Arc::new("same-metadata");
        let replacement = Arc::new("same-metadata");
        assert_eq!(ensure_current(&original, &original.clone()), Ok(()));
        assert_eq!(
            ensure_current(&original, &replacement),
            Err(UNAVAILABLE.into())
        );
    }

    #[test]
    fn progress_stays_compatible_without_transport_details() {
        use serde_json::{json, to_value};

        assert_eq!(
            to_value(Progress::Started {
                content_length: Some(42)
            })
            .unwrap(),
            json!({"event": "Started", "data": {"contentLength": 42}})
        );
        assert_eq!(
            to_value(Progress::Progress { chunk_length: 13 }).unwrap(),
            json!({"event": "Progress", "data": {"chunkLength": 13}})
        );
        assert_eq!(
            to_value(Progress::Finished).unwrap(),
            json!({"event": "Finished"})
        );
    }
}
