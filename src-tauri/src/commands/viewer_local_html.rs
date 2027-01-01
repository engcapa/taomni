//! Offline viewer commands accept only document operations. The native shell
//! supplies the profile and caller label. Every operation after attach proves
//! it still targets the same native window instance.
use crate::{
    state::AppState,
    viewer::local_html::{
        LocalSource, PreviewAccessError, PreviewAccessKind,
        owner::{
            DetachedGroup, Lease, Opened, Owner, PendingDocument, Preview, Selection, VaultStatus,
            Version,
            exit::{Claim, Round},
        },
        pending::LocalGrantSummary,
    },
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, WebviewWindow, WindowEvent};

mod mail;
#[cfg(test)]
mod tests;
mod window;

#[derive(Debug, Deserialize)]
#[serde(
    tag = "op",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    Attach {},
    VaultStatus {},
    ConfirmCover {
        epoch: u64,
    },
    BeginExit {},
    ReviewExit {
        operation_id: String,
    },
    ReleaseExit {
        operation_id: String,
    },
    ClaimExit {
        instance: String,
        notice: String,
    },
    AnswerExit {
        instance: String,
        notice: String,
        accepted: bool,
    },
    ReviewMail {
        instance: String,
        path: String,
        request_id: String,
        language: mail::Language,
    },
    ReopenMail {
        instance: String,
        id: String,
        generation: u64,
    },
    MailPermission {
        instance: String,
    },
    RevokeMail {
        instance: String,
        revision: String,
    },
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
    Reuse {
        instance: String,
        grant_id: String,
        request_id: String,
    },
    Focus {
        instance: String,
        grant_id: String,
        request_id: String,
    },
    CancelFocus {
        instance: String,
        grant_id: String,
        request_id: String,
    },
    AcceptFocus {
        instance: String,
        notice: String,
    },
    Detach {
        instance: String,
        documents: Vec<Version>,
        active_id: String,
    },
    ReceiveDetach {
        instance: String,
    },
    ReturnToMain {
        instance: String,
        documents: Vec<Version>,
        active_id: String,
    },
    AcceptReturn {
        instance: String,
        notice: String,
    },
    DeclineReturn {
        instance: String,
        notice: String,
    },
    Pending {
        instance: String,
    },
    Reopen {
        instance: String,
        id: String,
        generation: u64,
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
    CloseMany {
        instance: String,
        documents: Vec<Version>,
    },
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Reply {
    ExitOperation(String),
    Exit(Claim),
    Vault(VaultStatus),
    Attached(Lease),
    Granted(LocalGrantSummary),
    MailPermission(crate::viewer::local_html::owner::mail::Permission),
    Open(Opened),
    Focused(Version),
    Received(DetachedGroup),
    Pending(Vec<PendingDocument>),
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
        Request::ReviewMail { .. }
        | Request::ReopenMail { .. }
        | Request::MailPermission { .. }
        | Request::RevokeMail { .. } => {
            return Err(denied("native-mail-required"));
        }
        Request::VaultStatus {} | Request::ConfirmCover { .. } => {
            return Err(denied("native-window-required"));
        }
        Request::BeginExit {}
        | Request::ReviewExit { .. }
        | Request::ReleaseExit { .. }
        | Request::ClaimExit { .. } => {
            return Err(denied("native-exit-required"));
        }
        Request::AnswerExit {
            instance,
            notice,
            accepted,
        } => {
            owner.answer_exit(&lease(instance), &notice, accepted)?;
            Reply::Closed
        }
        Request::Focus { .. } | Request::AcceptFocus { .. } => {
            return Err(denied("native-focus-required"));
        }
        Request::Detach { .. }
        | Request::ReceiveDetach { .. }
        | Request::ReturnToMain { .. }
        | Request::AcceptReturn { .. }
        | Request::DeclineReturn { .. } => {
            return Err(denied("native-transfer-required"));
        }
        Request::Pending { instance } => Reply::Pending(owner.pending(&lease(instance))?),
        Request::Reopen {
            instance,
            id,
            generation,
            request_id,
        } => Reply::Reloaded(owner.reopen_pending(
            &lease(instance),
            &Version { id, generation },
            &request_id,
        )?),
        Request::CancelFocus {
            instance,
            grant_id,
            request_id,
        } => {
            owner.cancel_focus(&lease(instance), &grant_id, &request_id)?;
            Reply::Closed
        }
        Request::Grant {
            instance,
            path,
            source,
            request_id,
            read_only_reason,
        } => {
            if label != "main" {
                return Err(denied("main-selection-required"));
            }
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
                },
            )?)
        }
        Request::Open {
            instance,
            grant_id,
            request_id,
        } => Reply::Open(owner.open(&lease(instance), &grant_id, &request_id)?),
        Request::Reuse {
            instance,
            grant_id,
            request_id,
        } => Reply::Open(owner.reuse(&lease(instance), &grant_id, &request_id)?),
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
        Request::CloseMany {
            instance,
            documents,
        } => {
            owner.close_group(&lease(instance), &documents)?;
            Reply::Closed
        }
    })
}

fn attach(app: &AppHandle, window: &WebviewWindow, owner: &Arc<Owner>) -> Result<Reply, Failure> {
    let (lease, fresh) = owner.attach_native(window.label())?;
    let mut provisional = None;
    if fresh {
        let captured = lease.clone();
        let weak = Arc::downgrade(owner);
        let mut changes = owner.watch_mail();
        let target = EventTarget::labeled(window.label());
        let app = app.clone();
        let watch = Arc::new(tauri::async_runtime::spawn(async move {
            while changes.changed().await.is_ok() {
                let _ = app.emit_to(target.clone(), "viewer-local-html-mail", ());
            }
        }));
        provisional = Some(watch.clone());
        window.on_window_event(move |event| {
            if matches!(event, WindowEvent::Destroyed) {
                watch.abort();
                if let Some(owner) = weak.upgrade() {
                    owner.destroy_native(&captured);
                }
            }
        });
    }
    // Do not leave a lease behind if destruction raced listener registration.
    if !window::allowed(app, window, owner) {
        if let Some(watch) = provisional {
            watch.abort();
        }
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
    let owner = state.core.local_html.clone();
    let request = serde_json::from_value(request).map_err(|_| denied("invalid-operation"))?;
    match request {
        Request::VaultStatus {} => {
            return Ok(Reply::Vault(window::vault_status(&app, &window, &owner)?));
        }
        Request::ConfirmCover { epoch } => {
            window::confirm_cover(&app, &window, &owner, epoch)?;
            return Ok(Reply::Closed);
        }
        _ => {}
    }
    if !window::allowed(&app, &window, &owner) {
        return Err(denied("preview-window"));
    }
    if matches!(request, Request::Attach {}) {
        return attach(&app, &window, &owner);
    }
    let label = window.label().to_owned();
    if matches!(request, Request::BeginExit {}) {
        if label != "main" {
            return Err(denied("main-exit-required"));
        }
        return Ok(Reply::ExitOperation(
            crate::runtime::document_lifecycle::offline::begin(&app, &owner)?,
        ));
    }
    if let Request::ReviewExit { operation_id } = request {
        if label != "main" {
            return Err(denied("main-exit-required"));
        }
        let return_focus = crate::runtime::document_lifecycle::offline::review(&app, &operation_id)
            .await
            .map_err(|_| denied("preview-exit-stale"))?;
        if return_focus
            && (!window::allowed(&app, &window, &owner) || !window::show(&window, &owner))
        {
            crate::runtime::document_lifecycle::offline::release(
                &app,
                &owner,
                &operation_id,
                false,
            );
            return Err(denied("preview-exit-window"));
        }
        return Ok(Reply::Closed);
    }
    if let Request::ReleaseExit { operation_id } = request {
        if label != "main" {
            return Err(denied("main-exit-required"));
        }
        crate::runtime::document_lifecycle::offline::release(&app, &owner, &operation_id, false);
        return Ok(Reply::Closed);
    }
    if let Request::ClaimExit { instance, notice } = request {
        let lease = Lease { label, instance };
        let claim = owner.claim_exit(&lease, &notice)?;
        if claim.round == Round::Review && !window::show(&window, &owner) {
            let _ = owner.answer_exit(&lease, &notice, false);
            return Err(denied("preview-exit-window"));
        }
        return Ok(Reply::Exit(claim));
    }
    if let Request::Detach {
        instance,
        documents,
        active_id,
    } = request
    {
        window::detach(
            &app,
            &owner,
            Lease { label, instance },
            documents,
            active_id,
        )
        .await?;
        return Ok(Reply::Closed);
    }
    if let Request::ReturnToMain {
        instance,
        documents,
        active_id,
    } = request
    {
        window::return_to_main(
            &app,
            &owner,
            Lease { label, instance },
            documents,
            active_id,
        )
        .await?;
        return Ok(Reply::Closed);
    }
    if let Request::DeclineReturn { instance, notice } = request {
        owner.decline_return(&Lease { label, instance }, &notice)?;
        return Ok(Reply::Closed);
    }
    if let Request::AcceptReturn { instance, notice } = request {
        let group = owner.accept_return(&Lease { label, instance }, &notice)?;
        // Ownership has already committed. A focus refusal must never make
        // either window retry the transfer or lose its pending references.
        let _ = window::show(&window, &owner);
        return Ok(Reply::Received(group));
    }
    if let Request::ReceiveDetach { instance } = request {
        if !owner.permits_detached_window(&label) || !window::show(&window, &owner) {
            return Err(denied("transfer-target"));
        }
        return Ok(Reply::Received(
            owner.receive_detach(&Lease { label, instance })?,
        ));
    }
    if let Request::Focus {
        instance,
        grant_id,
        request_id,
    } = request
    {
        let route = owner.begin_focus(&Lease { label, instance }, &grant_id, &request_id)?;
        let target = app
            .get_webview_window(&route.target)
            .filter(|target| window::allowed(&app, target, &owner))
            .ok_or_else(|| denied("other-window"))?;
        app.emit_to(
            EventTarget::labeled(target.label()),
            "viewer-local-html-focus",
            &route.notice,
        )
        .map_err(|_| denied("other-window"))?;
        return Ok(Reply::Focused(route.wait().await?));
    }
    if let Request::AcceptFocus { instance, notice } = request {
        let preview = owner.accept_focus(&Lease { label, instance }, &notice, || {
            window::show(&window, &owner)
        })?;
        return Ok(Reply::Reloaded(preview));
    }
    tauri::async_runtime::spawn_blocking(move || match request {
        Request::ReviewMail { .. }
        | Request::ReopenMail { .. }
        | Request::MailPermission { .. }
        | Request::RevokeMail { .. } => mail::operation(&app, &window, &owner, request),
        _ => operation(&owner, &label, request),
    })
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
