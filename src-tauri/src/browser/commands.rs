//! Tauri IPC commands for the built-in browser (contract §1).
//!
//! Every command derives its caller identity from the real `WebviewWindow` and
//! validates the window label against the trusted shell set plus the local
//! application origin. Browser page views are native webviews, never Tauri
//! webviews, so remote content cannot reach these commands. Commands run on
//! blocking worker threads; nothing waits on disk/network on the UI thread.

use super::identity::{
    DecisionChoice, DecisionResolveResult, DecisionScope, IdentityAction, IdentityActivateResult,
    IdentityApplyResult, IdentityDirectorySnapshot,
};
use super::model::*;
use super::preferences::{self, ClearOptions};
use super::service::{BrowserRuntime, is_trusted_shell_label};
use super::service_prefs::{ClearResult, PreferencesConfirmation};
use crate::state::AppState;
use tauri::{AppHandle, Manager, WebviewWindow};

fn policy(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail)
}

fn stale(detail: &str) -> BrowserError {
    BrowserError::stale_owner(detail)
}

/// Only the local application origin may call browser IPC. Remote pages never
/// run in a Tauri webview; this additionally rejects remote/content origins.
pub(crate) fn application_origin_allowed(url: &url::Url, dev: Option<&url::Url>) -> bool {
    if !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let packaged = url.port().is_none()
        && matches!(
            (url.scheme(), url.host_str()),
            ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
        );
    packaged
        || dev.is_some_and(|dev| {
            matches!(dev.scheme(), "http" | "https") && url.origin() == dev.origin()
        })
}

pub(crate) fn local_origin_allowed(app: &AppHandle, window: &WebviewWindow) -> bool {
    let Ok(url) = window.url() else {
        return false;
    };
    let dev = if cfg!(debug_assertions) {
        app.config().build.dev_url.as_ref()
    } else {
        None
    };
    application_origin_allowed(&url, dev)
}

pub(crate) fn main_shell_allowed(app: &AppHandle, window: &WebviewWindow) -> bool {
    window.label() == "main" && local_origin_allowed(app, window)
}

/// Trusted shell window (`main`, `plugin-*`, `browser-*`) on the local origin.
fn link_caller(app: &AppHandle, window: &WebviewWindow) -> Result<String, BrowserError> {
    let label = window.label().to_string();
    if !is_trusted_shell_label(&label) {
        return Err(policy("untrusted-window"));
    }
    if !local_origin_allowed(app, window) {
        return Err(policy("untrusted-origin"));
    }
    if app.get_webview_window(&label).is_none() {
        return Err(stale("window"));
    }
    Ok(label)
}

/// Detached plugin windows may route web links and scoped attachment grants,
/// but not manage browser data.
pub(crate) fn control_shell_label(label: &str) -> bool {
    label == "main" || super::session::is_detached_label(label)
}

fn trusted_shell(app: &AppHandle, window: &WebviewWindow) -> Result<String, BrowserError> {
    let label = link_caller(app, window)?;
    if !control_shell_label(&label) {
        return Err(policy("untrusted-window"));
    }
    Ok(label)
}

/// A window that may hold a browser mount/lease: the main window or one of the
/// detached `browser-*` windows.
fn browser_mount_window(app: &AppHandle, window: &WebviewWindow) -> Result<String, BrowserError> {
    let label = trusted_shell(app, window)?;
    if label != "main" && !label.starts_with("browser-") {
        return Err(policy("untrusted-window"));
    }
    Ok(label)
}

async fn run<T, F>(app: AppHandle, f: F) -> Result<T, BrowserError>
where
    T: Send + 'static,
    F: FnOnce(&AppHandle, &AppState) -> Result<T, BrowserError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        f(&app, &state)
    })
    .await
    .map_err(|_| BrowserError::unavailable("task-join"))?
}

fn with_db<T>(
    state: &AppState,
    f: impl FnOnce(&rusqlite::Connection) -> Result<T, BrowserError>,
) -> Result<T, BrowserError> {
    let db = state
        .core
        .db
        .lock()
        .map_err(|_| BrowserError::storage("db-unavailable"))?;
    f(&db)
}

mod identity_ipc;
mod module_approval;
mod privacy_ipc;
mod project_ipc;
mod security_ipc;
mod recovery_ipc;
mod sandbox_ipc;
mod save_picker;

#[tauri::command]
pub async fn browser_request_open(
    app: AppHandle,
    window: WebviewWindow,
    request: BrowserOpenRequest,
    explicit_identity_id: Option<String>,
    module_id: Option<String>,
) -> Result<BrowserOpenResult, BrowserError> {
    let label = link_caller(&app, &window)?;
    if label.starts_with("plugin-") && matches!(&request.resource, OpenResource::Home) {
        return Err(policy("untrusted-window"));
    }
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let module = module_id
            .as_deref()
            .and_then(|id| id.strip_prefix("taomni-plugin-"))
            .and_then(|slug| {
                // Signed same-realm code is trusted by the established module contract.
                // Detached arbitrary labels never authenticate a different module.
                if label != "main" && label != format!("plugin-{slug}") {
                    return None;
                }
                state
                    .plugins
                    .get(slug)
                    .filter(|r| {
                        r.state == crate::plugin::LifecycleState::Enabled
                            && r.manifest.id == format!("taomni-plugin-{slug}")
                    })
                    .map(|r| r.manifest.id)
            });
        with_db(state, |db| {
            runtime.request_routed(
                Some(app),
                db,
                &state.core.vault,
                &label,
                request,
                explicit_identity_id.as_deref(),
                module.as_deref(),
            )
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_open(
    app: AppHandle,
    window: WebviewWindow,
    mount_id: String,
    group_id: Option<String>,
    transfer_id: Option<String>,
    protocol: Option<u32>,
) -> Result<BrowserMount, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        with_db(state, |db| {
            runtime.open_window(
                Some(app),
                db,
                &state.core.vault,
                &label,
                &mount_id,
                group_id.as_deref(),
                transfer_id.as_deref(),
                protocol,
            )
        })
    })
    .await
}

/// Inspect only the foreground tab held by the real shell, on the live lease.
#[tauri::command]
pub async fn browser_site_info(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
    tab_id: String,
    nav_id: u64,
) -> Result<super::site::SiteInfo, BrowserError> {
    let caller = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let rt = &state.core.browser;
        rt.sync_generation();
        rt.service_for(&caller)?
            .site_info(&caller, &lease_id, epoch, &tab_id, nav_id)
    })
    .await
}

#[tauri::command]
pub async fn browser_site_rule_revoke(app:AppHandle,window:WebviewWindow,lease_id:String,epoch:u64,tab_id:String,nav_id:u64,revision:u64,capability:taomni_browser_routing::site_permissions::Capability)->Result<(),BrowserError>{
    let caller=trusted_shell(&app,&window)?;
    run(app,move |_app,state|{let rt=&state.core.browser;rt.sync_generation();rt.service_for(&caller)?.site_revoke(&caller,&lease_id,epoch,&tab_id,nav_id,revision,capability)}).await
}

/// App-exit preflight entry point (review S03). Unlike `browser_apply` this
/// does not require a browser lease: the main window may be on Explorer while
/// hidden browser groups and detached windows still hold edits/pages.
#[tauri::command]
pub async fn browser_exit_prepare(
    app: AppHandle,
    window: WebviewWindow,
    docs: Vec<LocalDocSnapshot>,
    language: Option<String>,
) -> Result<BrowserApplyResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    if label != "main" {
        return Err(policy("exit-owner"));
    }
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let out=runtime.exit_prepare(Some(app), &docs)?;
        if let Some(o)=out.result.as_ref() && let Some(count)=o["privatePending"].as_u64().filter(|n| *n>0) {
            use tauri_plugin_dialog::{DialogExt,MessageDialogButtons};
            let id=o["operationId"].as_str().ok_or_else(|| stale("exit-operation"))?;
            let zh=language.as_deref()==Some("zh");
            let message=if zh { format!("退出会取消无痕窗口中 {} 项未完成的下载或保存请求。已保存文件不会删除。", count) } else { format!("Quitting cancels {count} pending private downloads or save requests. Files already saved are kept.") };
            let yes=if zh {"退出并取消这些请求"} else {"Quit and cancel pending work"};
            let no=if zh {"保留窗口"} else {"Keep windows open"};
            let reply=window.dialog().message(message).title(if zh {"结束无痕浏览？"}else{"End private browsing?"}).parent(&window).buttons(MessageDialogButtons::OkCancelCustom(yes.into(),no.into())).blocking_show_with_result();
            use tauri_plugin_dialog::MessageDialogResult;
            let accepted=matches!(reply,MessageDialogResult::Ok)||matches!(&reply,MessageDialogResult::Custom(x) if x==yes);
            if !accepted { let _=runtime.exit_cancel(&label,id); return Err(BrowserError::new(ErrorCode::Cancelled,false).detail("private-close-cancelled")); }
            if let Err(e)=runtime.confirm_private_exit(id) { let _=runtime.exit_cancel(&label,id); return Err(e); }
        }
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn browser_exit_commit(
    app: AppHandle,
    window: WebviewWindow,
    operation_id: String,
    decisions: Vec<LocalDocDecision>,
    confirmed_leave: Vec<String>,
) -> Result<BrowserApplyResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    if label != "main" {
        return Err(policy("exit-owner"));
    }
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        runtime.exit_commit(&operation_id, &decisions, &confirmed_leave)
    })
    .await
}

#[tauri::command]
pub async fn browser_exit_cancel(
    app: AppHandle,
    window: WebviewWindow,
    operation_id: String,
) -> Result<BrowserApplyResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        runtime.exit_cancel(&label, &operation_id)
    })
    .await
}

#[tauri::command]
pub async fn browser_transfer_ack(
    app: AppHandle,
    window: WebviewWindow,
    transfer_id: String,
    lease_id: String,
    epoch: u64,
    drafts: std::collections::HashMap<String, String>,
) -> Result<bool, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    Ok(app
        .state::<AppState>()
        .core
        .browser
        .peek_for(&label)
        .is_some_and(|service| {
            service.acknowledge_transfer(&label, &transfer_id, &lease_id, epoch, drafts)
        }))
}

#[tauri::command]
pub async fn browser_transfer_take(
    app: AppHandle,
    window: WebviewWindow,
    transfer_id: String,
    lease_id: String,
    epoch: u64,
) -> Result<Option<std::collections::HashMap<String, String>>, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    Ok(app
        .state::<AppState>()
        .core
        .browser
        .peek_for(&label)
        .and_then(|service| service.take_transfer_drafts(&label, &lease_id, epoch, &transfer_id)))
}

#[tauri::command]
pub async fn browser_exit_finalize_ack(
    receipt_id: Option<String>,
    app: AppHandle,
    window: WebviewWindow,
    operation_id: String,
) -> Result<serde_json::Value, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    let accepted = app
        .state::<AppState>()
        .core
        .browser
        .peek_for(&label)
        .is_some_and(|service| {
            service.ack_exit_finalize(&label, &operation_id, receipt_id.as_deref())
        });
    Ok(serde_json::json!({ "accepted": accepted }))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn browser_apply(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
    request_id: Option<String>,
    base_revision: u64,
    action: serde_json::Value,
) -> Result<BrowserApplyResult, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        let request_id = request_id.unwrap_or_default();
        with_db(state, |db| {
            use crate::proxy::editor::runtime::{lease_input_locked,Writes};
            let mut pending=None;
            let guarded=matches!(action.get("type").and_then(|v|v.as_str()),Some("network.write"|"preferences.write"));
            let _guard=guarded.then(||runtime.proxy_transition());
            let action:BrowserAction=if guarded{
               if !std::sync::Arc::ptr_eq(&service,&runtime.service_for(&label)?){return Err(stale("proxy-editor-identity"))}
               let current=service.settings(db,preferences::read_preferences)?;
               let (a,secrets)=lease_input_locked(runtime,db,&label,action,&current)?;
               pending=Some(Writes::prepare(&state.core.vault,secrets).map_err(BrowserError::policy_denied)?);a
            }else{serde_json::from_value(action).map_err(|_|BrowserError::policy_denied("invalid-action"))?};
            let out=service.apply_action(
                Some(app),
                db,
                &state.core.vault,
                &label,
                &lease_id,
                epoch,
                &request_id,
                base_revision,
                action,
            )?;
            if out.accepted && out.result.as_ref().and_then(|v|v.get("accepted")).and_then(|v|v.as_bool())!=Some(false) {
               if let Some(mut w)=pending{w.keep()}
            }
            Ok(out)
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_snapshot(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
) -> Result<BrowserSnapshot, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        service.browser_snapshot(&label, &lease_id, epoch)
    })
    .await
}

#[tauri::command]
pub async fn browser_release(
    app: AppHandle,
    window: WebviewWindow,
    lease_id: String,
    epoch: u64,
) -> Result<(), BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        runtime.release_window(Some(app), &label, &lease_id, epoch)
    })
    .await
}

#[tauri::command]
pub async fn browser_local_grant(
    app: AppHandle,
    window: WebviewWindow,
    path: String,
    source: String,
    read_only_reason: Option<String>,
    request_id: Option<String>,
    language: Option<String>,
) -> Result<BrowserLocalGrant, BrowserError> {
    let label = link_caller(&app, &window)?;
    // The grant service enforces registered mail-only, read-only, request-bound
    // handoff for plugin callers; no browser controls or arbitrary path grants.
    if !control_shell_label(&label)
        && (!label.starts_with("plugin-") || source != "mail-attachment")
    {
        return Err(policy("untrusted-window"));
    }
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        if source == "mail-attachment" {
            return module_approval::approved_mail(
                app,
                &window,
                state,
                &label,
                &path,
                request_id.as_deref(),
                language.as_deref(),
            );
        }
        let service = runtime.service_for(&label)?;
        service.local_grant(
            &label,
            &path,
            &source,
            read_only_reason.as_deref(),
            request_id.as_deref(),
        )
    })
    .await
}

#[tauri::command]
pub async fn browser_popup_permissions(
    app: AppHandle,
    window: WebviewWindow,
    revoke: Option<String>,
) -> Result<Vec<String>, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        #[cfg(windows)]
        {
            let runtime = &state.core.browser;
            runtime.sync_generation();
            runtime.service_for(&label)?.popup_permissions(revoke)
        }
        #[cfg(not(windows))]
        {
            let _ = (label, state, revoke);
            Ok(Vec::new())
        }
    })
    .await
}

#[tauri::command]
pub async fn browser_preferences_read(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<serde_json::Value, BrowserError> {
 let label=trusted_shell(&app,&window)?;run(app,move|_,state|{let rt=&state.core.browser;rt.sync_generation();let s=rt.service_for(&label)?;with_db(state,|db|{let p=s.settings(db,preferences::read_preferences)?;crate::proxy::editor::runtime::public_prefs(rt,db,&label,&p)})}).await
}
#[tauri::command]
pub async fn browser_preferences_write(app:AppHandle,window:WebviewWindow,expected_revision:u64,preferences:serde_json::Value,confirmed_leave:Option<Vec<String>>,leave_token:Option<String>)->Result<serde_json::Value,BrowserError>{
 use crate::proxy::editor::runtime::{private_prefs_locked,public_result,Writes};
 let label=trusted_shell(&app,&window)?;run(app,move|app,state|{let rt=&state.core.browser;rt.sync_generation();let s=rt.service_for(&label)?;with_db(state,|db|{
 let guard=rt.proxy_transition();
 if !std::sync::Arc::ptr_eq(&s,&rt.service_for(&label)?){return Err(stale("proxy-editor-identity"))}
 let before=s.settings(db,super::preferences::read_preferences)?;
 if before.revision!=expected_revision{drop(guard);return public_result(rt,db,&label,BrowserPreferencesWriteResult{accepted:false,conflict:true,revision:before.revision,preferences:Some(before),leave_required:None})}
 let (p,secrets)=private_prefs_locked(rt,db,&label,preferences,&before)?;
 if !std::sync::Arc::ptr_eq(&s,&rt.service_for(&label)?){return Err(stale("proxy-editor-identity"))}
 let mut writes=Writes::prepare(&state.core.vault,secrets).map_err(BrowserError::policy_denied)?;
 let confirmation=PreferencesConfirmation{confirmed_leave:confirmed_leave.unwrap_or_default(),leave_token};
 let out=s.write_preferences_flow_confirmed(Some(app),db,&state.core.vault,expected_revision,&p,&confirmation)?;if out.accepted {writes.keep()}
 drop(guard);public_result(rt,db,&label,out)
 })}).await
}

#[tauri::command]
pub async fn browser_link_target_read(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<BrowserLinkTarget, BrowserError> {
    let label = link_caller(&app, &window)?;
    run(app, move |_app, state| {
        let service = state.core.browser.service_for(&label)?;
        with_db(state, |db| {
            service.settings(db, preferences::read_link_target)
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_data_clear(
    app: AppHandle,
    window: WebviewWindow,
    clear_history: Option<bool>,
    clear_restore: Option<bool>,
    clear_site_data: Option<bool>,
    clear_download_records: Option<bool>,
) -> Result<ClearResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    let options = ClearOptions {
        clear_history: clear_history.unwrap_or(false),
        clear_restore: clear_restore.unwrap_or(false),
        clear_site_data: clear_site_data.unwrap_or(false),
        clear_download_records: clear_download_records.unwrap_or(false),
    };
    if !options.any() {
        return Ok(ClearResult {
            cleared: Vec::new(),
            failed: Vec::new(),
        });
    }
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        with_db(state, |db| {
            service.clear_data_flow(Some(app), db, &state.core.vault, options, &label)
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_app_proxy_preflight(
    app: AppHandle,
    window: WebviewWindow,
    config: Option<crate::proxy::editor::Edit>,
    expected: Option<crate::proxy::editor::Edit>,
) -> Result<Option<BrowserLeaveRequirement>, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        with_db(state, |db| {
            use crate::proxy::editor::{runtime::planned,Area};
            let rt=&state.core.browser;let resolve=|d:&crate::proxy::editor::Edit|planned(rt,db,&label,Area::Application,d).map(|p|p.config).map_err(BrowserError::policy_denied);
            let config=config.as_ref().map(resolve).transpose()?;let expected=expected.as_ref().map(resolve).transpose()?;
            state.core.browser.proxy_preflight_all(
                &label,
                db,
                config.as_ref(),
                expected.as_ref(),
                &crate::proxy::default_app_proxy_path(),
            )
        })
    })
    .await
}

pub(crate) fn handles(command: &str) -> bool {
    matches!(
        command,
        "browser_request_open"
            | "browser_private_open"
            | "browser_private_cleanup_status"
            | "browser_module_grants"
            | "browser_private_review"
            | "browser_identity_startup"
            | "browser_identity_download_display"
            | "browser_identity_impact"
            | "browser_identity_cleanup"
            | "browser_identity_draft"
            | "browser_identity_reopen"
            | "browser_route_choices"
            | "browser_route_answer"
            | "browser_identity_list"
            | "browser_identity_apply"
            | "browser_identity_activate"
            | "browser_decision_resolve"
            | "browser_open"
            | "browser_apply"
            | "browser_site_info"
            | "browser_site_rule_revoke"
            | "browser_exit_prepare"
            | "browser_exit_commit"
            | "browser_exit_cancel"
            | "browser_transfer_ack"
            | "browser_transfer_take"
            | "browser_exit_finalize_ack"
            | "browser_app_proxy_preflight"
            | "browser_download_pick_path"
            | "browser_snapshot"
            | "browser_release"
            | "browser_local_grant"
            | "browser_popup_permissions"
            | "browser_preferences_read"
            | "browser_preferences_write"
            | "browser_link_target_read"
            | "browser_project_list" | "browser_project_pick" | "browser_project_revoke" | "browser_preview_network_origin"
            | "browser_settings_scope" | "browser_open_failed_system" | "browser_review_linux_sandbox"
            | "browser_privacy_targets"
            | "browser_privacy_review"
            | "browser_privacy_apply"
            | "browser_data_clear"
    )
}

pub(crate) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        browser_request_open,
        identity_ipc::browser_identity_list,
        identity_ipc::browser_route_choices,
        identity_ipc::browser_route_answer,
        identity_ipc::browser_identity_reopen,
        identity_ipc::browser_private_open,
        identity_ipc::browser_private_review,
        module_approval::browser_module_grants,
        identity_ipc::browser_private_cleanup_status,
        identity_ipc::browser_identity_startup,
        identity_ipc::browser_identity_download_display,
        identity_ipc::browser_identity_impact,
        identity_ipc::browser_identity_cleanup,
        identity_ipc::browser_identity_draft,
        identity_ipc::browser_identity_apply,
        identity_ipc::browser_identity_activate,
        identity_ipc::browser_decision_resolve,
        browser_open,
        browser_apply,
        browser_site_info,
        browser_site_rule_revoke,
        browser_exit_prepare,
        browser_exit_commit,
        browser_exit_cancel,
        browser_transfer_ack,
        browser_transfer_take,
        browser_exit_finalize_ack,
        browser_app_proxy_preflight,
        save_picker::browser_download_pick_path,
        browser_snapshot,
        browser_release,
        browser_local_grant,
        browser_popup_permissions,
        browser_preferences_read,
        browser_preferences_write,
        browser_link_target_read,
        project_ipc::browser_project_list,
        project_ipc::browser_preview_network_origin,
        project_ipc::browser_project_pick,
        project_ipc::browser_project_revoke,
        security_ipc::browser_settings_scope,
        recovery_ipc::browser_open_failed_system,
        sandbox_ipc::browser_review_linux_sandbox,
        privacy_ipc::browser_privacy_targets,
        privacy_ipc::browser_privacy_review,
        privacy_ipc::browser_privacy_apply,
        browser_data_clear,
    ];
    handler(invoke)
}

/// Exported for the browser runtime integration tests and `BrowserRuntime`
/// references so the module is not dead code in non-test builds.
pub(crate) type _Runtime = BrowserRuntime;

#[cfg(test)]
mod origin_tests {
    use super::*;

    #[test]
    fn plugin_windows_have_link_admission_but_not_browser_control() {
        assert!(is_trusted_shell_label("plugin-example"));
        assert!(!control_shell_label("plugin-example"));
        assert!(control_shell_label("main"));
        assert!(control_shell_label("browser-example"));
        assert!(!control_shell_label("browser-"));
        assert!(!control_shell_label("mobile-browser"));
    }

    #[test]
    fn packaged_origin_and_exact_configured_dev_origin_only() {
        let dev = url::Url::parse("http://localhost:1980").unwrap();
        for allowed in [
            "tauri://localhost/index.html",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/",
        ] {
            assert!(application_origin_allowed(
                &url::Url::parse(allowed).unwrap(),
                None
            ));
        }
        for denied in [
            "https://localhost/",
            "http://localhost:1981/",
            "https://tauri.localhost.evil/",
            "https://tauri.localhost:3000/",
            "http://user@tauri.localhost/",
            "https://127.0.0.1:1980/",
        ] {
            assert!(!application_origin_allowed(
                &url::Url::parse(denied).unwrap(),
                Some(&dev)
            ));
        }
        assert!(application_origin_allowed(
            &url::Url::parse("http://localhost:1980/index.html").unwrap(),
            Some(&dev)
        ));
        assert!(!application_origin_allowed(&dev, None));
    }
}
