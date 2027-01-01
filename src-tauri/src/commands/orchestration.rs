//! Desktop Tauri IPC entry points for the orchestration runtime (§3.2).

use crate::orchestration::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
    OrchestrationResponse, SubscriptionSnapshot,
};
use crate::orchestration::store::now_ms;
use crate::state::AppState;
use tauri::{Emitter, State, WebviewWindow};

mod notice;
mod sessions;
mod workbook;

#[tauri::command]
pub async fn orchestration_request(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: OrchestrationRequest,
) -> Result<OrchestrationResponse, String> {
    let principal = AuthenticatedPrincipal::desktop_human(window.label(), now_ms());
    // Pricing resolves Settings in the writer service, with the route revision
    // captured alongside the actual resolved proxy (including saved sessions).
    let service = state.core.orchestration.service().clone();
    // Capture before the blocking pool or device lock can queue the request.
    let request_epoch = match service.capture_request_epoch(request.authority_key()) {
        Ok(epoch) => epoch,
        Err(error) => {
            return Ok(OrchestrationResponse::failure(
                request.request_id,
                error,
                None,
            ));
        }
    };
    if request.command == "pr.watch" && request.params["mode"] == "manual" {
        return Ok(service
            .manual_pr_request(&principal, &request, request_epoch)
            .await);
    }
    let mobile = state.legacy.mobile.clone();
    let response = tauri::async_runtime::spawn_blocking(move || {
        if request.command == "handover.decide" && principal.channel == "desktop:main" {
            use crate::mobile::auth::DeviceCapability;
            let stale = || {
                OrchestrationResponse::failure(
                    &request.request_id,
                    OrchestrationError::new(
                        ErrorCode::PreviewStale,
                        false,
                        "orch.error.handoverStale",
                    ),
                    None,
                )
            };
            // Serialize acceptance/offer with revocation and capability mutation at the host.
            let Ok(auth) = mobile.auth.lock() else {
                return stale();
            };
            let mut request = request.clone();
            let device = if request.params["decision"] == "offer" {
                let Some(device) = request.params["deviceId"].as_str() else {
                    return stale();
                };
                let Some(target) = request.params["targetDir"].as_str() else {
                    return stale();
                };
                let valid_root = std::fs::canonicalize(target).ok().is_some_and(|path| {
                    mobile
                        .authorized_workspace_roots(service.data_dir())
                        .iter()
                        .any(|root| path != *root && path.starts_with(root))
                });
                if !valid_root {
                    return stale();
                }
                Some(device.to_owned())
            } else if let Some(decision @ ("accepted" | "rejected" | "withdraw")) =
                request.params["decision"].as_str()
            {
                let (Some(id), Some(run)) = (
                    request.params["id"].as_str(),
                    request.params["runId"].as_str(),
                ) else {
                    return stale();
                };
                service
                    .with_store(|store| store.mobile_handover_device(id, run, decision))
                    .ok()
                    .flatten()
            } else {
                return stale();
            };
            let Some(device) = device else { return stale() };
            if !auth.exists(&device)
                || !auth.has_capability(&device, DeviceCapability::Observe)
                || !auth.has_capability(&device, DeviceCapability::Operate)
            {
                let _ = service.commit(|store| store.revoke_mobile_handovers(&device, now_ms()));
                return stale();
            }
            let Some(epoch) = auth.handover_epoch(&device) else {
                return stale();
            };
            request.params["_deviceEpoch"] = epoch.into();
            return service.execute_at_epoch(&principal, request, Ok(None), request_epoch);
        }
        service.execute_at_epoch(&principal, request, Ok(None), request_epoch)
    })
    .await
    .map_err(|e| e.to_string())?;
    // Only committed mutation events forwarded by `orchestration_subscribe` emit
    // `orchestration:event`; read-only requests (such as `events.since`) must never
    // trigger a self-feeding notification loop (CR-03).
    Ok(response)
}

#[tauri::command]
pub async fn orchestration_subscribe(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<SubscriptionSnapshot, String> {
    let service = state.core.orchestration.service().clone();
    let (snapshot, mut rx) = service
        .subscribe_with_events(window.label())
        .map_err(|e| serde_json::to_string(&e).unwrap_or(e.message_key))?;
    let sub_id = snapshot.subscription_id.clone();
    let expected_gen = snapshot.generation.clone();
    let watermark = snapshot.watermark_seq.parse::<u64>().unwrap_or(0);
    tauri::async_runtime::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if !service.has_subscription(&sub_id) {
                        break;
                    }
                    if event.follows_snapshot(&expected_gen, watermark) {
                        // The window notification is an invalidation signal only.
                        // Do not disclose a main-only action type to detached windows.
                        let event_type = if (window.label() != "main"
                            || service.is_read_only()
                            || service.is_vault_locked())
                            && crate::orchestration::gates::is_main_only_event(&event)
                        {
                            "projection.invalidated"
                        } else {
                            event.event_type.as_str()
                        };
                        let _ = window.emit(
                            "orchestration:event",
                            serde_json::json!({
                                "generation": event.generation,
                                "seq": event.seq,
                                "eventType": event_type
                            }),
                        );
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    if !service.has_subscription(&sub_id) {
                        break;
                    }
                    let _ = window.emit(
                        "orchestration:event",
                        serde_json::json!({
                            "generation": expected_gen,
                            "resync": true
                        }),
                    );
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    Ok(snapshot)
}

#[tauri::command]
pub async fn orchestration_unsubscribe(
    window: WebviewWindow,
    state: State<'_, AppState>,
    subscription_id: String,
) -> Result<bool, String> {
    Ok(state
        .core
        .orchestration
        .service()
        .unsubscribe_window(&subscription_id, window.label()))
}

#[tauri::command]
pub async fn orchestration_cli(
    window: WebviewWindow,
    state: State<'_, AppState>,
    action: String,
    revision: Option<String>,
) -> Result<crate::orchestration::cli_install::CliReview, String> {
    use crate::orchestration::cli_install::{COMMAND, manage};
    if window.label() != "main" {
        return Err("orch.error.scopeDenied".into());
    }
    let service = state.core.orchestration.service().clone();
    let epoch = service
        .capture_request_epoch(COMMAND)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        manage(&service, epoch, &action, revision.as_deref()).map_err(|e| e.message_key)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn orchestration_cli_receipt(
    window: WebviewWindow,
    state: State<'_, AppState>,
    generation: String,
    request_id: String,
) -> Result<crate::orchestration::cli_history::Receipt, String> {
    use crate::orchestration::cli_history::{COMMAND, inspect};
    let label = window.label().to_owned();
    if label != "main" {
        return Err("orch.error.scopeDenied".into());
    }
    let service = state.core.orchestration.service().clone();
    let epoch = service
        .capture_request_epoch(COMMAND)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        inspect(&service, &label, epoch, generation, request_id).map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.cliReceiptUnavailable".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_document_history(
    window: WebviewWindow,
    state: State<'_, AppState>,
    generation: String,
    task_id: String,
) -> Result<serde_json::Value, String> {
    #[cfg(not(unix))]
    {
        let _ = (window, state, generation, task_id);
        Err("orch.error.scopeDenied".into())
    }
    #[cfg(unix)]
    {
        use crate::orchestration::document_undo::history::{COMMAND, read};
        let label = window.label().to_owned();
        if label != "main" {
            return Err("orch.error.scopeDenied".into());
        }
        let service = state.core.orchestration.service().clone();
        let epoch = service
            .capture_request_epoch(COMMAND)
            .map_err(|e| e.message_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            read(&service, &label, epoch, &generation, &task_id).map_err(|e| e.message_key)
        })
        .await
        .map_err(|_| "orch.error.documentUndoUnknown".to_owned())?
    }
}

#[tauri::command]
pub(crate) async fn orchestration_usage_import_directory(
    window: WebviewWindow,
    state: State<'_, AppState>,
    generation: String,
    request_id: String,
    directory: String,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::usage_import;
    let actor = AuthenticatedPrincipal::desktop_human(window.label(), now_ms());
    let service = state.core.orchestration.service().clone();
    let epoch = service
        .capture_request_epoch(usage_import::REVIEW)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        usage_import::check_directory(
            &service,
            &actor,
            &generation,
            epoch,
            &directory,
            &request_id,
        )
        .map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.runtimeUnavailable".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_usage_import_status(
    window: WebviewWindow,
    state: State<'_, AppState>,
    generation: String,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::usage_import;
    let actor = AuthenticatedPrincipal::desktop_human(window.label(), now_ms());
    let service = state.core.orchestration.service().clone();
    let epoch = service
        .capture_request_epoch(usage_import::STATUS)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        usage_import::status(&service, &actor, &generation, epoch).map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.runtimeUnavailable".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_artifact_retirement(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::artifact_retirement;
    let service = state.core.orchestration.service().clone();
    let actor = AuthenticatedPrincipal::desktop_human(window.label(), now_ms());
    let epoch = service
        .capture_request_epoch(artifact_retirement::COMMAND)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        artifact_retirement::execute(&service, &actor, epoch, request).map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.checkpointUnconfirmed".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_document_expiry(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    #[cfg(not(unix))]
    {
        let _ = (window, state, request);
        Err("orch.error.scopeDenied".into())
    }
    #[cfg(unix)]
    {
        use crate::orchestration::document_undo::expiry;
        let service = state.core.orchestration.service().clone();
        let label = window.label().to_owned();
        if label != "main" {
            return Err("orch.error.scopeDenied".into());
        }
        let epoch = service
            .capture_request_epoch(expiry::COMMAND)
            .map_err(|e| e.message_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            expiry::execute(&service, &label, epoch, request).map_err(|e| e.message_key)
        })
        .await
        .map_err(|_| "orch.error.documentUndoUnknown".to_owned())?
    }
}

#[tauri::command]
pub(crate) async fn orchestration_document_recover(
    window: WebviewWindow,
    state: State<'_, AppState>,
    decision: serde_json::Value,
) -> Result<serde_json::Value, String> {
    #[cfg(not(unix))]
    {
        let _ = (window, state, decision);
        Err("orch.error.scopeDenied".into())
    }
    #[cfg(unix)]
    {
        use crate::orchestration::document_undo::history::{REPAIR, recover};
        let label = window.label().to_owned();
        if label != "main" {
            return Err("orch.error.scopeDenied".into());
        }
        let decision =
            serde_json::from_value(decision).map_err(|_| "orch.error.previewStale".to_owned())?;
        let service = state.core.orchestration.service().clone();
        let epoch = service
            .capture_request_epoch(REPAIR)
            .map_err(|e| e.message_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            recover(&service, &label, epoch, decision).map_err(|e| e.message_key)
        })
        .await
        .map_err(|_| "orch.error.documentUndoUnknown".to_owned())?
    }
}

#[tauri::command]
pub(crate) async fn orchestration_acp_document(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::acp_document::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::orchestration::acp_document::choose(&owner, window, request)
            .map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.acpDocumentDenied".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_cost_report(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::cost_report::Request,
) -> Result<serde_json::Value, String> {
    crate::orchestration::cost_report::execute(
        state.core.orchestration.service().clone(),
        window.label(),
        request,
    )
    .await
    .map_err(|e| e.message_key)
}

#[tauri::command]
pub(crate) async fn orchestration_subscription_balance(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::billing_receipts::entitlement::Request,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::billing_receipts::entitlement::{COMMAND, execute};
    let owner = state.core.orchestration.service().clone();
    let label = window.label().to_owned();
    let epoch = owner
        .capture_request_epoch(COMMAND)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        execute(&owner, &label, epoch, request).map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.subscriptionUnavailable".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_billing_batch(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::billing_receipts::batch::Request,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::billing_receipts::batch::{COMMAND, execute};
    let label = window.label().to_owned();
    let service = state.core.orchestration.service().clone();
    let epoch = service
        .capture_request_epoch(COMMAND)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        execute(&service, &label, epoch, request).map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.billingBatchUnavailable".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_billing_history(
    window: WebviewWindow,
    state: State<'_, AppState>,
    generation: String,
    cursor: Option<crate::orchestration::billing_receipts::history::Cursor>,
    review: Option<crate::orchestration::billing_receipts::history::Review>,
) -> Result<serde_json::Value, String> {
    use crate::orchestration::billing_receipts::history::{COMMAND, read};
    let label = window.label().to_owned();
    if label != "main" {
        return Err("orch.error.scopeDenied".into());
    }
    let service = state.core.orchestration.service().clone();
    let epoch = service
        .capture_request_epoch(COMMAND)
        .map_err(|e| e.message_key)?;
    tauri::async_runtime::spawn_blocking(move || {
        read(&service, &label, epoch, &generation, cursor, review).map_err(|e| e.message_key)
    })
    .await
    .map_err(|_| "orch.error.billingHistoryUnavailable".to_owned())?
}

#[tauri::command]
pub(crate) async fn orchestration_provider_accounts(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: serde_json::Value,
) -> Result<serde_json::Value, String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, state, request);
        Err("orch.error.scopeDenied".into())
    }
    #[cfg(target_os = "linux")]
    {
        use crate::orchestration::provider_accounts::{COMMAND, execute};
        let label = window.label().to_owned();
        if label != "main" {
            return Err("orch.error.scopeDenied".into());
        }
        let request =
            serde_json::from_value(request).map_err(|_| "orch.error.invalidInput".to_owned())?;
        let service = state.core.orchestration.service().clone();
        let epoch = service
            .capture_request_epoch(COMMAND)
            .map_err(|e| e.message_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            execute(&service, &label, epoch, request).map_err(|e| e.message_key)
        })
        .await
        .map_err(|_| "orch.error.runtimeUnavailable".to_owned())?
    }
}

#[cfg(target_os = "linux")]
type ModelDecision = crate::orchestration::model_gateway::Decision;
#[cfg(not(target_os = "linux"))]
type ModelDecision = serde_json::Value;

#[tauri::command]
pub(crate) async fn orchestration_model_review(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: ModelDecision,
) -> Result<serde_json::Value, String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, state, request);
        Err("orch.error.scopeDenied".into())
    }
    #[cfg(target_os = "linux")]
    {
        use crate::orchestration::model_gateway::{COMMAND, execute};
        let label = window.label().to_owned();
        if label != "main" {
            return Err("orch.error.scopeDenied".into());
        }
        let service = state.core.orchestration.service().clone();
        let epoch = service
            .capture_request_epoch(COMMAND)
            .map_err(|e| e.message_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            execute(&service, &label, epoch, request).map_err(|e| e.message_key)
        })
        .await
        .map_err(|_| "orch.error.runtimeUnavailable".to_owned())?
    }
}

#[cfg(target_os = "linux")]
type PtyDecision = crate::orchestration::managed_pty::Decision;
#[cfg(not(target_os = "linux"))]
type PtyDecision = serde_json::Value;

#[tauri::command]
pub(crate) async fn orchestration_pty_review(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: PtyDecision,
) -> Result<serde_json::Value, String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, state, request);
        Err("orch.error.scopeDenied".into())
    }
    #[cfg(target_os = "linux")]
    {
        use crate::orchestration::managed_pty::{COMMAND, decide};
        let label = window.label().to_owned();
        if label != "main" {
            return Err("orch.error.scopeDenied".into());
        }
        let client = state.core.orchestration.clone();
        let epoch = client
            .service()
            .capture_request_epoch(COMMAND)
            .map_err(|e| e.message_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            decide(&client, &label, epoch, request).map_err(|e| e.message_key)
        })
        .await
        .map_err(|_| "orch.error.runtimeUnavailable".to_owned())?
    }
}

#[cfg(target_os = "linux")]
type AcpDecision = crate::orchestration::acp_actor::decision::Decision;
#[cfg(any(windows, target_os = "macos"))]
type AcpDecision = crate::orchestration::acp_actor::output_review::Request;
#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
type AcpDecision = serde_json::Value;

#[tauri::command]
pub(crate) async fn orchestration_acp_background(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: AcpDecision,
) -> Result<serde_json::Value, String> {
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    {
        let _ = (window, state, request);
        Err("orch.error.scopeDenied".into())
    }
    #[cfg(any(windows, target_os = "macos"))]
    {
        use crate::orchestration::acp_actor::output_review;
        let owner = state.core.orchestration.clone();
        let epoch = owner
            .service()
            .capture_request_epoch("orchestration_acp_background")
            .map_err(|e| e.message_key)?;
        tauri::async_runtime::spawn_blocking(move || {
            output_review::execute(&owner, &window, epoch, request).map_err(|e| e.message_key)
        })
        .await
        .map_err(|_| "orch.error.acpUnsynchronized".to_owned())?
    }
    #[cfg(target_os = "linux")]
    {
        use crate::orchestration::acp_actor::decision;
        decision::execute(&state.core.orchestration, window, request)
            .await
            .map_err(|_| "orch.error.acpUnsynchronized".to_owned())
    }
}

#[tauri::command]
pub(crate) async fn orchestration_history_search(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::history_index::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::history_index::execute(owner, window.label(), request)
        .await
        .map_err(|e| e.message_key)
}

#[tauri::command]
pub(crate) async fn orchestration_private_availability(
    window: WebviewWindow,
    state: State<'_, AppState>,
    generation: String,
    subscription_id: String,
    module: String,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    let label = window.label().to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        owner.private_availability(&label, &generation, &subscription_id, &module)
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or_else(|| "orch.error.scopeDenied".into())
}

#[tauri::command]
pub(crate) async fn orchestration_local_voice(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::local_voice::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    let ai = state.legacy.ai_ctx.clone();
    crate::orchestration::local_voice::execute(owner, window, ai, request)
        .await
        .map_err(|_| "orch.error.localVoiceUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_local_ocr(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::local_ocr::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::local_ocr::execute(owner, window, request)
        .await
        .map_err(|_| "orch.error.localOcrUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_personal_mail(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::personal_mail::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::personal_mail::execute(owner, window.label(), request)
        .await
        .map_err(|_| "orch.error.personalMailUnavailable".into())
}

#[tauri::command]
pub(crate) async fn orchestration_model_artifacts(
    window: WebviewWindow,
    state: State<'_, AppState>,
    request: crate::orchestration::model_artifacts::Request,
) -> Result<serde_json::Value, String> {
    let owner = state.core.orchestration.service().clone();
    crate::orchestration::model_artifacts::execute(owner, window.label(), request)
        .await
        .map_err(|e| e.message_key)
}

pub(super) fn handles(command: &str) -> bool {
    matches!(
        command,
        "orchestration_cli"
            | "orchestration_provider_accounts"
            | "orchestration_local_chat"
            | "orchestration_browser_session"
            | "orchestration_model_artifacts"
            | "orchestration_model_review"
            | "orchestration_pty_review"
            | "orchestration_acp_background"
            | "orchestration_database_session"
            | "orchestration_remote_session"
            | "orchestration_storage_session"
            | "orchestration_history_search"
            | "orchestration_personal_mail"
            | "orchestration_local_notice"
            | "orchestration_local_ocr"
            | "orchestration_local_voice"
            | "orchestration_local_workbook"
            | "orchestration_private_availability"
            | "orchestration_note_session"
            | "orchestration_workbook_session"
            | "orchestration_workspace_job"
            | "orchestration_document_history"
            | "orchestration_document_recover"
            | "orchestration_artifact_retirement"
            | "orchestration_document_expiry"
            | "orchestration_usage_import_status"
            | "orchestration_usage_import_directory"
            | "orchestration_billing_history"
            | "orchestration_subscription_balance"
            | "orchestration_billing_batch"
            | "orchestration_acp_document"
            | "orchestration_cost_report"
            | "orchestration_cli_receipt"
            | "orchestration_request"
            | "orchestration_subscribe"
            | "orchestration_unsubscribe"
    )
}

pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::commands::orchestration::orchestration_cli,
        crate::commands::orchestration::orchestration_provider_accounts,
        crate::commands::orchestration::sessions::orchestration_local_chat,
        crate::commands::orchestration::sessions::orchestration_browser_session,
        crate::commands::orchestration::orchestration_model_artifacts,
        crate::commands::orchestration::orchestration_model_review,
        crate::commands::orchestration::orchestration_pty_review,
        crate::commands::orchestration::orchestration_acp_background,
        crate::commands::orchestration::sessions::orchestration_database_session,
        crate::commands::orchestration::sessions::orchestration_remote_session,
        crate::commands::orchestration::sessions::orchestration_storage_session,
        crate::commands::orchestration::orchestration_history_search,
        crate::commands::orchestration::orchestration_personal_mail,
        crate::commands::orchestration::notice::orchestration_local_notice,
        crate::commands::orchestration::orchestration_local_ocr,
        crate::commands::orchestration::orchestration_local_voice,
        crate::commands::orchestration::workbook::orchestration_local_workbook,
        crate::commands::orchestration::orchestration_private_availability,
        crate::commands::orchestration::sessions::orchestration_note_session,
        crate::commands::orchestration::sessions::orchestration_workbook_session,
        crate::commands::orchestration::sessions::orchestration_workspace_job,
        crate::commands::orchestration::orchestration_document_history,
        crate::commands::orchestration::orchestration_document_recover,
        crate::commands::orchestration::orchestration_artifact_retirement,
        crate::commands::orchestration::orchestration_document_expiry,
        crate::commands::orchestration::orchestration_usage_import_status,
        crate::commands::orchestration::orchestration_usage_import_directory,
        crate::commands::orchestration::orchestration_billing_history,
        crate::commands::orchestration::orchestration_subscription_balance,
        crate::commands::orchestration::orchestration_billing_batch,
        crate::commands::orchestration::orchestration_acp_document,
        crate::commands::orchestration::orchestration_cost_report,
        crate::commands::orchestration::orchestration_cli_receipt,
        crate::commands::orchestration::orchestration_request,
        crate::commands::orchestration::orchestration_subscribe,
        crate::commands::orchestration::orchestration_unsubscribe,
    ];
    handler(invoke)
}
