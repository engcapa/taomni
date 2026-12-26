//! One native chooser for the whole application; pickers never turn a stale
//! tab, decision or lease into an approval in a replacement browsing context.
use super::save_picker_evidence::{Counts, Stage};
use super::*;
use std::sync::{Arc, OnceLock};
use tauri_plugin_dialog::DialogExt;

fn trace(app: &AppHandle, stage: Stage) {
    static COUNT: Counts = Counts::new();
    if COUNT.observe(app.config().identifier == crate::QA_APP_ID, stage) {
        log::info!(target: "taomni::qa::save_picker", "owned save picker: {stage:?}");
    }
}

#[tauri::command]
pub async fn browser_download_pick_path(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
    offer_id: Option<String>,
    decision_id: Option<String>,
    language: String,
) -> Result<Option<String>, BrowserError> {
    static PICKER: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();
    trace(&app, Stage::Received);
    if offer_id.is_some() == decision_id.is_some() {
        return Err(policy("picker-subject"));
    }
    let label = browser_mount_window(&app, &window)?;
    let permit = PICKER
        .get_or_init(Default::default)
        .clone()
        .lock_owned()
        .await;
    run(app, move |app, state| {
        let _permit = permit;
        browser_mount_window(app, &window)?;
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        let owned = || {
            let current = runtime.service_for(&label)?;
            if !Arc::ptr_eq(&current, &service) {
                return Err(stale("picker-context"));
            }
            let snap = service.browser_snapshot(&label, &lease_id, epoch)?;
            let zh = language == "zh";
            if let Some(id) = offer_id.as_deref() {
                let o = snap
                    .offers
                    .into_iter()
                    .find(|o| o.offer_id == id)
                    .ok_or_else(|| stale("offer-expired"))?;
                let mime = o.mime.as_deref().unwrap_or(if zh {
                    "未知文件类型"
                } else {
                    "Unknown file type"
                });
                let title = if zh {
                    format!("从 {} 保存 · {mime}", o.source_origin)
                } else {
                    format!("Save from {} · {mime}", o.source_origin)
                };
                Ok((title, o.suggested_name))
            } else {
                let id = decision_id
                    .as_deref()
                    .ok_or_else(|| policy("picker-subject"))?;
                let d = snap
                    .decisions
                    .into_iter()
                    .find(|d| d.decision_id == id && d.kind == "publish-target")
                    .ok_or_else(|| stale("decision-expired"))?;
                Ok((
                    (if zh {
                        "为已下载文件选择新的保存位置"
                    } else {
                        "Choose a location for the verified download"
                    })
                    .to_owned(),
                    d.file_name.ok_or_else(|| policy("target-invalid"))?,
                ))
            }
        };
        let (title, name) = owned()?;
        trace(app, Stage::OwnerVerified);
        let chooser = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(title)
            .set_file_name(name);
        trace(app, Stage::PlatformRequested);
        let picked = chooser.blocking_save_file();
        trace(
            app,
            if picked.is_some() {
                Stage::PathReturned
            } else {
                Stage::NoPathReturned
            },
        );
        browser_mount_window(app, &window)?;
        runtime.sync_generation();
        let _ = owned()?;
        trace(app, Stage::OwnerRevalidated);
        let Some(picked) = picked else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|_| policy("target-invalid"))?;
        if let Some(id) = &decision_id {
            let inner = service.lock();
            if inner.down {
                return Err(stale("shutting-down"));
            }
            crate::browser::session_ops::validate_lease(&inner.session, &label, &lease_id, epoch)?;
            let manager = inner
                .download
                .as_ref()
                .ok_or_else(|| stale("download-unavailable"))?;
            manager.reselect_publish(&label, id, &path)?;
            // Core presents an independent path/risk/incumbent review. No
            // renderer-controlled path can be supplied to approve this task.
            return Ok(None);
        }
        path.into_os_string()
            .into_string()
            .map(Some)
            .map_err(|_| policy("target-invalid"))
    })
    .await
}
