//! Offline viewer commands accept only document operations. The native shell
//! supplies the profile and caller label. Every operation after attach proves
//! it still targets the same native window instance.
use crate::{
    state::AppState,
    viewer::local_html::{
        LocalSource, PreviewAccessError, PreviewAccessKind,
        owner::{Lease, Opened, Owner, Preview, Selection},
        pending::LocalGrantSummary,
    },
    windowing::origin::main_shell_allowed,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{AppHandle, Manager, State, WebviewWindow, WindowEvent};

#[cfg(test)]
mod tests;

#[derive(Debug, Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    Attach {},
    Grant {
        instance: String,
        path: String,
        source: String,
        request_id: String,
        read_only_reason: Option<String>,
    },
    Open {
        instance: String,
        grant_id: String,
        request_id: String,
    },
    Snapshot {
        instance: String,
    },
    Reload {
        instance: String,
        id: String,
        generation: u64,
    },
    Close {
        instance: String,
        id: String,
        generation: u64,
    },
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Reply {
    Attached(Lease),
    Granted(LocalGrantSummary),
    Open(Opened),
    Snapshot(Vec<Preview>),
    Reloaded(Preview),
    Closed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Failure {
    code: &'static str,
    detail_id: &'static str,
    retryable: bool,
}

fn denied(detail_id: &'static str) -> Failure {
    Failure {
        code: "POLICY_DENIED",
        detail_id,
        retryable: false,
    }
}

impl From<PreviewAccessError> for Failure {
    fn from(error: PreviewAccessError) -> Self {
        let (code, retryable) = match error.kind {
            PreviewAccessKind::PolicyDenied => ("POLICY_DENIED", false),
            PreviewAccessKind::Unsupported => ("UNSUPPORTED", false),
            PreviewAccessKind::TooLarge => (
                "TOO_LARGE",
                matches!(error.detail, "too-many-previews" | "too-many-grants"),
            ),
            PreviewAccessKind::NotFound => ("NOT_FOUND", true),
            PreviewAccessKind::SourceChanged => ("SOURCE_CHANGED", true),
            PreviewAccessKind::StaleOwner => ("STALE_OWNER", true),
        };
        Self {
            code,
            detail_id: error.detail,
            retryable,
        }
    }
}

fn operation(owner: &Owner, label: &str, request: Request) -> Result<Reply, Failure> {
    let lease = |instance| Lease {
        label: label.to_owned(),
        instance,
    };
    Ok(match request {
        Request::Attach {} => return Err(denied("native-attach-required")),
        Request::Grant {
            instance,
            path,
            source,
            request_id,
            read_only_reason,
        } => {
            let source = LocalSource::parse(&source)?;
            // Mail previews must pass through the signed module's reviewed,
            // fingerprint-bound handoff. A path alone is never that proof.
            if source == LocalSource::MailAttachment {
                return Err(denied("attachment-handoff-only"));
            }
            Reply::Granted(owner.grant(
                &lease(instance),
                Selection {
                    path: &path,
                    source,
                    request_id: &request_id,
                    read_only_reason: read_only_reason.as_deref(),
                    expected_file: None,
                },
            )?)
        }
        Request::Open {
            instance,
            grant_id,
            request_id,
        } => Reply::Open(owner.open(&lease(instance), &grant_id, &request_id)?),
        Request::Snapshot { instance } => Reply::Snapshot(owner.snapshot(&lease(instance))?),
        Request::Reload {
            instance,
            id,
            generation,
        } => Reply::Reloaded(owner.reload(&lease(instance), &id, generation)?),
        Request::Close {
            instance,
            id,
            generation,
        } => {
            owner.close(&lease(instance), &id, generation)?;
            Reply::Closed
        }
    })
}

fn attach(app: &AppHandle, window: &WebviewWindow, owner: &Arc<Owner>) -> Result<Reply, Failure> {
    let (lease, fresh) = owner.attach_native(window.label())?;
    if fresh {
        let captured = lease.clone();
        let weak = Arc::downgrade(owner);
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed)
                && let Some(owner) = weak.upgrade()
            {
                owner.detach(&captured);
            }
        });
    }
    // Do not leave a lease behind if destruction raced listener registration.
    if app.get_webview_window(window.label()).is_none() || !main_shell_allowed(app, window) {
        owner.detach(&lease);
        return Err(denied("preview-window"));
    }
    Ok(Reply::Attached(lease))
}

#[tauri::command]
async fn viewer_local_html(
    app: AppHandle,
    state: State<'_, AppState>,
    window: WebviewWindow,
    request: serde_json::Value,
) -> Result<Reply, Failure> {
    if !main_shell_allowed(&app, &window) || app.get_webview_window(window.label()).is_none() {
        return Err(denied("preview-window"));
    }
    let request = serde_json::from_value(request).map_err(|_| denied("invalid-operation"))?;
    let owner = state.core.local_html.clone();
    if matches!(request, Request::Attach {}) {
        return attach(&app, &window, &owner);
    }
    let label = window.label().to_owned();
    tauri::async_runtime::spawn_blocking(move || operation(&owner, &label, request))
        .await
        .map_err(|_| Failure {
            code: "UNAVAILABLE",
            detail_id: "preview-worker",
            retryable: true,
        })?
}

pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool =
        tauri::generate_handler![crate::commands::viewer_local_html::viewer_local_html,];
    handler(invoke)
}
