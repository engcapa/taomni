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

#[tauri::command]
pub async fn browser_identity_list(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<IdentityDirectorySnapshot, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        runtime.service_for(&label)?.identity_list()
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_apply(
    app: AppHandle,
    window: WebviewWindow,
    request_id: String,
    expected_revision: u64,
    action: IdentityAction,
) -> Result<IdentityApplyResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        runtime.apply_directory(Some(app),&label,&request_id,expected_revision,action)
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_activate(
    app: AppHandle,
    window: WebviewWindow,
    request_id: String,
    identity_id: String,
    mount_id: String,
) -> Result<IdentityActivateResult, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        with_db(state, |db| runtime.activate(Some(app),db,&state.core.vault,&label,&request_id,&identity_id,&mount_id))
    })
    .await
}

#[tauri::command]
pub async fn browser_decision_resolve(
    app: AppHandle,
    window: WebviewWindow,
    request_id: String,
    choice: DecisionChoice,
    scope: Option<DecisionScope>,
) -> Result<DecisionResolveResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        service.decision_resolve(&label, &request_id, choice, scope)
    })
    .await
}

#[tauri::command]
pub async fn browser_identity_reopen(app:AppHandle,window:WebviewWindow,lease_id:String,epoch:u64,tab_id:String,identity_id:String,request_id:String)->Result<BrowserOpenResult,BrowserError>{
    let label=browser_mount_window(&app,&window)?;
    run(app,move|app,s|{s.core.browser.sync_generation();with_db(s,|db|s.core.browser.reopen_tab(Some(app),db,&s.core.vault,&label,&lease_id,epoch,&tab_id,&identity_id,&request_id))}).await
}
#[tauri::command]
pub async fn browser_route_choices(app:AppHandle,window:WebviewWindow)->Result<Vec<super::service::RouteChoice>,BrowserError>{
    if !main_shell_allowed(&app,&window){return Err(policy("identity-choice-owner"))}
    run(app,move|_,s|{s.core.browser.sync_generation();Ok(s.core.browser.route_choices())}).await
}
#[tauri::command]
pub async fn browser_route_answer(app:AppHandle,window:WebviewWindow,token:String,identity_id:Option<String>)->Result<Option<BrowserOpenResult>,BrowserError>{
    if !main_shell_allowed(&app,&window){return Err(policy("identity-choice-owner"))}
    run(app,move|app,s|{s.core.browser.sync_generation();with_db(s,|db|s.core.browser.answer_route(Some(app),db,&s.core.vault,&token,identity_id.as_deref()))}).await
}

#[tauri::command]
pub async fn browser_request_open(
    app: AppHandle,
    window: WebviewWindow,
    request: BrowserOpenRequest,
    explicit_identity_id:Option<String>,
    module_id:Option<String>,
) -> Result<BrowserOpenResult, BrowserError> {
    let label = link_caller(&app, &window)?;
    if label.starts_with("plugin-") && matches!(&request.resource, OpenResource::Home) {
        return Err(policy("untrusted-window"));
    }
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let module=module_id.as_deref().and_then(|id|id.strip_prefix("taomni-plugin-")).and_then(|slug|{
            // Signed same-realm code is trusted by the established module contract.
            // Detached arbitrary labels never authenticate a different module.
            if label!="main" && label!=format!("plugin-{slug}"){return None}
            state.plugins.get(slug).filter(|r|r.state==crate::plugin::LifecycleState::Enabled && r.manifest.id==format!("taomni-plugin-{slug}")).map(|r|r.manifest.id)
        });
        with_db(state, |db| runtime.request_routed(Some(app),db,&state.core.vault,&label,request,explicit_identity_id.as_deref(),module.as_deref()))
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

/// App-exit preflight entry point (review S03). Unlike `browser_apply` this
/// does not require a browser lease: the main window may be on Explorer while
/// hidden browser groups and detached windows still hold edits/pages.
#[tauri::command]
pub async fn browser_exit_prepare(
    app: AppHandle,
    window: WebviewWindow,
    docs: Vec<LocalDocSnapshot>,
) -> Result<BrowserApplyResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    if label != "main" {
        return Err(policy("exit-owner"));
    }
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        // Exit can be the first browser command in a workspace-only session.
        // Bind the event transport before sending any directed approval checks.
        service.attach_app(app);
        service.exit_prepare(&docs)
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
        let service = runtime.service_for(&label)?;
        service.exit_commit(&operation_id, &decisions, &confirmed_leave)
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
        let service = runtime.service_for(&label)?;
        if label != "main" && !service.participates_in_exit(&label, &operation_id) {
            return Err(policy("exit-owner"));
        }
        service.exit_cancel(&operation_id)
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
    action: BrowserAction,
) -> Result<BrowserApplyResult, BrowserError> {
    let label = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        let request_id = request_id.unwrap_or_default();
        with_db(state, |db| {
            service.apply_action(
                Some(app),
                db,
                &state.core.vault,
                &label,
                &lease_id,
                epoch,
                &request_id,
                base_revision,
                action,
            )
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

/// Serialize real OS chooser lifetimes across every shell webview. A queued
/// offer is checked after acquiring the app-wide slot and again on return:
/// closing the window or replacing its lease cannot apply a stale path.
#[tauri::command]
pub async fn browser_download_pick_path(
    app: AppHandle, window: WebviewWindow, lease_id: String, epoch: u64,
    offer_id: String, language: String,
) -> Result<Option<String>, BrowserError> {
    use std::sync::{Arc, OnceLock};
    use tauri_plugin_dialog::DialogExt;
    static PICKER: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();
    let label=browser_mount_window(&app,&window)?;
    let permit=PICKER.get_or_init(Default::default).clone().lock_owned().await;
    run(app, move |app,state| {
        let _permit=permit;
        browser_mount_window(app,&window)?;
        let runtime=&state.core.browser;runtime.sync_generation();
        let service=runtime.service_for(&label)?;
        let owned=|| service.browser_snapshot(&label,&lease_id,epoch)?.offers.into_iter()
            .find(|o|o.offer_id==offer_id).ok_or_else(||stale("offer-expired"));
        let offer=owned()?;
        let zh=language=="zh";
        let mime=offer.mime.as_deref().unwrap_or(if zh{"未知文件类型"}else{"Unknown file type"});
        let title=if zh{format!("从 {} 保存 · {mime}",offer.source_origin)}else{format!("Save from {} · {mime}",offer.source_origin)};
        let selected=window.dialog().file().set_parent(&window).set_title(title)
            .set_file_name(offer.suggested_name).blocking_save_file();
        let _=owned()?;
        selected.map(|file|file.into_path().ok().and_then(|p|p.into_os_string().into_string().ok())
            .ok_or_else(||policy("target-invalid"))).transpose()
    }).await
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
) -> Result<BrowserLocalGrant, BrowserError> {
    let label = link_caller(&app, &window)?;
    // The grant service enforces registered mail-only, read-only, request-bound
    // handoff for plugin callers; no browser controls or arbitrary path grants.
    if !control_shell_label(&label)
        && (!label.starts_with("plugin-") || source != "mail-attachment")
    {
        return Err(policy("untrusted-window"));
    }
    run(app, move |_app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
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
) -> Result<BrowserPreferences, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let service = state.core.browser.service_for(&label)?;
        with_db(state, |db| service.settings(db, preferences::read_preferences))
    })
    .await
}

#[tauri::command]
pub async fn browser_preferences_write(
    app: AppHandle,
    window: WebviewWindow,
    expected_revision: u64,
    preferences: BrowserPreferences,
    confirmed_leave: Option<Vec<String>>,
    leave_token: Option<String>,
) -> Result<BrowserPreferencesWriteResult, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |app, state| {
        let runtime = &state.core.browser;
        runtime.sync_generation();
        let service = runtime.service_for(&label)?;
        with_db(state, |db| {
            let confirmation = PreferencesConfirmation {
                confirmed_leave: confirmed_leave.unwrap_or_default(),
                leave_token,
            };
            service.write_preferences_flow_confirmed(
                Some(app),
                db,
                &state.core.vault,
                expected_revision,
                &preferences,
                &confirmation,
            )
        })
    })
    .await
}

#[tauri::command]
pub async fn browser_link_target_read(
    app: AppHandle,
    window: WebviewWindow,
) -> Result<BrowserLinkTarget, BrowserError> {
    let label = link_caller(&app, &window)?;
    run(app, move |_app, state| {
        let service = state.core.browser.service_for(&label)?;
        with_db(state, |db| service.settings(db, preferences::read_link_target))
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
    config: Option<crate::proxy::AppProxyConfig>,
    expected: Option<crate::proxy::AppProxyConfig>,
) -> Result<Option<BrowserLeaveRequirement>, BrowserError> {
    let label = trusted_shell(&app, &window)?;
    run(app, move |_app, state| {
        let service = state.core.browser.service_for(&label)?;
        with_db(state, |db| {
            service.app_proxy_change_preflight(db, config.as_ref(), expected.as_ref())
        })
    })
    .await
}

pub(crate) fn handles(command: &str) -> bool {
    matches!(
        command,
        "browser_request_open"
            | "browser_identity_reopen" | "browser_route_choices" | "browser_route_answer"
            | "browser_identity_list"
            | "browser_identity_apply"
            | "browser_identity_activate"
            | "browser_decision_resolve"
            | "browser_open"
            | "browser_apply"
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
            | "browser_data_clear"
    )
}

pub(crate) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        browser_request_open,
        browser_identity_list,
        browser_route_choices,browser_route_answer,browser_identity_reopen,
        browser_identity_apply,
        browser_identity_activate,
        browser_decision_resolve,
        browser_open,
        browser_apply,
        browser_exit_prepare,
        browser_exit_commit,
        browser_exit_cancel,
        browser_transfer_ack,
        browser_transfer_take,
        browser_exit_finalize_ack,
        browser_app_proxy_preflight,
        browser_download_pick_path,
        browser_snapshot,
        browser_release,
        browser_local_grant,
        browser_popup_permissions,
        browser_preferences_read,
        browser_preferences_write,
        browser_link_target_read,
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
