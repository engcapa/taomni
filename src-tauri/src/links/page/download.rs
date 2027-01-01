//! The window owner supplies the file picker and checks the original
//! activation again after user interaction. No path travels via the WebView.
use super::{
    AppHandle, AppState, DENIED, SLUG, STALE, Value, WebviewWindow, WindowLease, json, launch,
    live, prompt, route_guard,
};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    request_id: Uuid,
    host_instance: Uuid,
    identity_id: Uuid,
    id: Uuid,
    revision: u64,
    operation: String,
    language: prompt::Language,
}

impl Request {
    fn valid(&self) -> bool {
        [
            self.request_id,
            self.host_instance,
            self.identity_id,
            self.id,
        ]
        .iter()
        .all(|id| !id.is_nil() && id.get_version_num() == 4)
            && self.revision > 0
            && self.revision <= u32::MAX as u64
            && matches!(
                self.operation.as_str(),
                "pause" | "resume" | "cancel" | "restart" | "save"
            )
    }

    fn host_payload(&self) -> Value {
        let mut result = json!({
            "hostInstance":self.host_instance, "identityId":self.identity_id,
            "id":self.id, "revision":self.revision,
        });
        if self.operation == "save" {
            result["intent"] = "publishDownload".into();
        } else {
            result["intent"] = "downloadControl".into();
            result["operation"] = self.operation.clone().into();
        }
        result
    }
}

pub(super) async fn handle(
    app: AppHandle,
    window: WebviewWindow,
    lease: WindowLease,
    request: Request,
) -> Result<Value, &'static str> {
    if !request.valid() {
        return Err(DENIED);
    }
    let pending = lease.ledger.1.begin(request.request_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        run(&app, &window, &state, &lease, request, pending)
    })
    .await
    .map_err(|_| DENIED)?
}

fn destination(path: &Path) -> Result<PathBuf, &'static str> {
    if !path.is_absolute() || path.try_exists().map_err(|_| DENIED)? {
        return Err(DENIED);
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| {
            !s.starts_with('.')
                && !s.ends_with([' ', '.'])
                && !s.contains([':', '/', '\\'])
                && !s.chars().any(|c| {
                    c.is_control()
                        || ('\u{202a}'..='\u{202e}').contains(&c)
                        || ('\u{2066}'..='\u{2069}').contains(&c)
                })
        })
        .ok_or(DENIED)?;
    let chosen = path
        .parent()
        .ok_or(DENIED)?
        .canonicalize()
        .map_err(|_| DENIED)?
        .join(name);
    crate::workspace::viewer_io::reject_private_document_target(&chosen).map_err(|_| DENIED)?;
    Ok(chosen)
}

fn run(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &AppState,
    lease: &WindowLease,
    request: Request,
    pending: launch::Pending,
) -> Result<Value, &'static str> {
    let epoch = live(app, window, state, lease)?;
    if !state.plugins.browser_policy_supported()
        || !state.plugins.browser_host_running()
        || !(window.label() == "main" && lease.tab.is_none()
            || window.label().starts_with("plugin-plugin-")
                && lease
                    .tab
                    .as_deref()
                    .is_some_and(|t| t.slug == SLUG && t.kind == SLUG))
    {
        return Err(DENIED);
    }
    let (initial, digest) = state.plugins.browser_package().map_err(|_| DENIED)?;
    let invoke = |payload: Value| {
        let _lock = route_guard()?;
        let (activation, hash) = state.plugins.browser_package().map_err(|_| STALE)?;
        if !Arc::ptr_eq(&initial, &activation)
            || digest != hash
            || !pending.current()
            || !state.plugins.browser_host_running()
            || live(app, window, state, lease)? != epoch
        {
            return Err(STALE);
        }
        let result = state
            .plugins
            .invoke(SLUG, "browser/openPage", payload)
            .map_err(|_| DENIED)?;
        if result != json!({"acknowledged":true}) {
            return Err(DENIED);
        }
        Ok(())
    };
    let mut payload = request.host_payload();
    if request.operation == "save" {
        invoke(payload.clone())?;
        let title = match request.language {
            prompt::Language::En => "Save an untrusted web download as a new file",
            prompt::Language::Zh => "将来自网页的未受信任下载另存为新文件",
        };
        let dialog = window
            .dialog()
            .file()
            .set_parent(window)
            .set_title(title)
            .set_file_name("download.bin");
        let Some(chosen) = dialog.blocking_save_file() else {
            return Ok(json!({"cancelled":true}));
        };
        let path = destination(&chosen.into_path().map_err(|_| DENIED)?)?;
        payload["destination"] = path.to_str().ok_or(DENIED)?.into();
    }
    invoke(payload)?;
    let _ = app.emit("browser-policy-changed", ());
    Ok(json!({"acknowledged":true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_may_not_choose_a_path_or_an_address_or_submit_an_approval() {
        let value = json!({"intent":"download","operation":"save","requestId":Uuid::new_v4(),
            "hostInstance":Uuid::new_v4(), "identityId":Uuid::new_v4(),"id":Uuid::new_v4(),
            "revision":1, "language":"zh"});
        let launch::Intent::Download(request) = serde_json::from_value(value.clone()).unwrap()
        else {
            panic!("incorrect intent");
        };
        assert!(request.valid());
        assert!(request.host_payload().get("destination").is_none());
        for name in [
            "path",
            "address",
            "token",
            "destination",
            "approved",
            "noSandbox",
            "owner",
        ] {
            let mut wrong = value.clone();
            wrong[name] = "file".into();
            assert!(serde_json::from_value::<launch::Intent>(wrong).is_err());
        }
    }

    #[test]
    fn exports_cannot_replace_an_existing_file_or_address_a_stream_or_hidden_file() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("prior.bin");
        std::fs::write(&target, b"preserve").unwrap();
        assert!(destination(&target).is_err());
        for name in [".hidden", "current:local", "ends.", "x\u{202e}txt"] {
            assert!(destination(&root.path().join(name)).is_err());
        }
        assert_eq!(std::fs::read(target).unwrap(), b"preserve");
    }
}
