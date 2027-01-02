use serde_json::Value;

mod owner_activation;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};

pub use super::plugin_network::PluginDownloadProxyEndpoint;
use crate::{
    plugin::{
        PluginRecord,
        download::{
            DownloadProgress, DownloadRequest, ModuleCatalog, ProxyRoute,
            validate_download_paths_within_root,
        },
    },
    state::AppState,
};

fn legacy_profile_root(state: &AppState) -> PathBuf {
    state.core.paths.data.clone()
}

fn legacy_version(value: Option<String>) -> String {
    value
        .filter(|version| !version.trim().is_empty())
        .unwrap_or_else(|| crate::plugin::migration::LEGACY_SOURCE_VERSION.to_owned())
}

pub(super) fn publish_registry_change(app: &AppHandle, result: &Result<PluginRecord, String>) {
    // Only invalidate renderer projections. Every WebView must re-read the
    // registry, never accept an event payload as installation/activation proof.
    let slug = result
        .as_ref()
        .ok()
        .map(|record| record.manifest.slug.as_str());
    let _ = app.emit(
        "plugin-registry-changed",
        serde_json::json!({ "slug": slug }),
    );
}

#[tauri::command]
pub async fn plugin_list(
    state: State<'_, AppState>,
    slugs: Option<Vec<String>>,
) -> Result<Vec<PluginRecord>, String> {
    let registry = state.plugins.clone();
    tauri::async_runtime::spawn_blocking(move || match slugs {
        Some(slugs) => slugs
            .into_iter()
            .filter_map(|slug| registry.get(&slug))
            .collect(),
        None => registry.list(),
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn plugin_set_enabled(
    slug: String,
    enabled: bool,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<PluginRecord, String> {
    let _rates = if !enabled && slug == super::plugin_rates::CALCULATOR {
        Some(state.rate_updates.quiesce(false).await?)
    } else {
        None
    };
    #[cfg(target_os = "macos")]
    let _sockscap_disable = if !enabled && slug == taomni_sockscap_api::SLUG {
        Some(state.legacy.sockscap.prepare_module_disable().await?)
    } else {
        None
    };
    let registry = state.plugins.clone();
    let orch_slug = slug.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "macos")]
        let _sockscap_disable = _sockscap_disable;
        registry
            .set_enabled(&slug, enabled)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?;
    if !enabled {
        let _ = state
            .core
            .orchestration
            .service()
            .on_plugin_disable_or_upgrade(&orch_slug, crate::orchestration::store::now_ms());
    }
    publish_registry_change(&app, &result);
    result
}

/// Compatibility entry point: unsigned renderer directories are rejected.
#[tauri::command]
pub fn plugin_install_staged(
    slug: String,
    version: String,
    package_dir: String,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<PluginRecord, String> {
    let _ = state
        .core
        .orchestration
        .service()
        .on_plugin_disable_or_upgrade(&slug, crate::orchestration::store::now_ms());
    let result = state
        .plugins
        .install_staged(&slug, &version, &PathBuf::from(package_dir))
        .map_err(|error| error.to_string());
    publish_registry_change(&app, &result);
    result
}

/// Install a signed offline archive, or an artifact bound to the last verified
/// remote catalog. Neither caller-provided platform nor a verification flag is
/// accepted as proof of trust.
#[tauri::command]
pub async fn plugin_install_archive(
    archive_path: String,
    detached_signature: Option<String>,
    plugin_id: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<PluginRecord, String> {
    let registry = state.plugins.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let path = PathBuf::from(archive_path);
        let package = match (plugin_id, detached_signature) {
            (Some(id), None) => {
                crate::plugin::package_from_cached_catalog(&path, registry.root(), &id)
                    .map_err(|error| error.to_string())?
            }
            (None, Some(signature)) => crate::plugin::verify::VerifiedPackage::from_offline(
                &path,
                &signature,
                crate::plugin::current_platform(),
            )
            .map_err(|error| error.to_string())?,
            _ => {
                return Err(
                    "provide either a catalog plugin id or an offline detached signature".into(),
                );
            }
        };
        registry
            .install_verified(&package)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?;
    if let Ok(ref rec) = result {
        let _ = state
            .core
            .orchestration
            .service()
            .on_plugin_disable_or_upgrade(
                &rec.manifest.slug,
                crate::orchestration::store::now_ms(),
            );
    }
    publish_registry_change(&app, &result);
    result
}

#[tauri::command]
pub async fn plugin_rollback(
    slug: String,
    version: Option<String>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<PluginRecord, String> {
    let _ = state
        .core
        .orchestration
        .service()
        .on_plugin_disable_or_upgrade(&slug, crate::orchestration::store::now_ms());
    let registry = state.plugins.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        registry
            .rollback_to(&slug, version.as_deref())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?;
    publish_registry_change(&app, &result);
    result
}

#[tauri::command]
pub async fn plugin_uninstall(
    slug: String,
    delete_data: Option<bool>,
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<PluginRecord, String> {
    let _ = state
        .core
        .orchestration
        .service()
        .on_plugin_disable_or_upgrade(&slug, crate::orchestration::store::now_ms());
    let _rates = if slug == super::plugin_rates::CALCULATOR {
        Some(state.rate_updates.quiesce(true).await?)
    } else {
        None
    };
    let registry = state.plugins.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        registry
            .uninstall(&slug, delete_data.unwrap_or(false))
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?;
    publish_registry_change(&app, &result);
    result
}

#[tauri::command]
pub async fn plugin_refresh(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<Vec<PluginRecord>, String> {
    let registry = state.plugins.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        registry.scan().map_err(|error| error.to_string())?;
        Ok(registry.list())
    })
    .await
    .map_err(|error| error.to_string())?;
    let _ = app.emit(
        "plugin-registry-changed",
        serde_json::json!({ "slug": null }),
    );
    result
}

#[tauri::command]
pub async fn plugin_invoke(
    window: tauri::WebviewWindow,
    slug: String,
    command: String,
    payload: Option<Value>,
    request_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<Value, taomni_plugin_api::RpcError> {
    if slug == super::plugin_rates::CALCULATOR && super::plugin_rates::handles(&command) {
        return super::plugin_rates::invoke(&state, &command, payload).await;
    }
    if (slug == "tao-browser"
        && !matches!(
            command.as_str(),
            "browser/state" | "browser/edit" | "browser/resolve"
        ))
        || (slug == crate::vnc::MODULE_SLUG && command.starts_with("vnc/"))
        || (slug == taomni_server_process::vnc::SLUG
            && taomni_server_process::vnc::COMMANDS.contains(&command.as_str()))
        || (slug == taomni_server_process::rdp::SLUG
            && taomni_server_process::rdp::COMMANDS.contains(&command.as_str()))
        || (slug == taomni_server_process::local::SLUG
            && taomni_server_process::local::COMMANDS.contains(&command.as_str()))
        || (slug == taomni_screenshot_api::SLUG
            && taomni_screenshot_api::COMMANDS.contains(&command.as_str()))
        || (slug == taomni_local_voice_api::SLUG
            && taomni_local_voice_api::COMMANDS.contains(&command.as_str()))
        || (slug == taomni_sockscap_api::SLUG
            && taomni_sockscap_api::COMMANDS.contains(&command.as_str()))
        || (slug == taomni_mail_api::SLUG && command.starts_with("mail/"))
    {
        // The desktop commands resolve these routes and credentials.
        return Err(taomni_plugin_api::RpcError::from_code(
            taomni_plugin_api::ErrorCode::MethodNotFound,
        ));
    }
    let registry = state.plugins.clone();
    let request_id = request_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let mut payload = payload.unwrap_or(Value::Null);
        let _routes = (slug == "tao-browser")
            .then(crate::links::page::route_guard)
            .transpose()
            .map_err(|_| {
                taomni_plugin_api::RpcError::from_code(taomni_plugin_api::ErrorCode::InvalidState)
            })?;
        if slug == "tao-browser" {
            crate::links::page::control_payload(
                &window,
                &window.state::<AppState>(),
                &command,
                &mut payload,
            )?;
        }
        let result = registry.invoke_with_id(&slug, &command, payload, &request_id);
        if let Ok(receipt) = &result
            && slug == "tao-browser"
            && matches!(command.as_str(), "browser/state" | "browser/edit")
        {
            let state = window.state::<AppState>();
            if state.plugins.browser_policy_supported()
                && state.plugins.browser_page_activation().is_ok()
            {
                crate::links::page::collect_browser_proxies(&state, receipt).map_err(|_| {
                    taomni_plugin_api::RpcError::new(
                        taomni_plugin_api::ErrorCode::InvalidState,
                        "browser-proxy-cleanup",
                    )
                })?;
            }
            if command == "browser/edit" {
                let _ = window.app_handle().emit("browser-policy-changed", ());
            }
        }
        result.map_err(|error| match error {
            crate::plugin::PluginError::Rpc { code, message } => taomni_plugin_api::RpcError {
                code,
                message,
                data: None,
            },
            error => taomni_plugin_api::RpcError::new(
                match error {
                    crate::plugin::PluginError::CommandDenied { .. } => {
                        taomni_plugin_api::ErrorCode::MethodNotFound
                    }
                    crate::plugin::PluginError::PermissionDenied { .. } => {
                        taomni_plugin_api::ErrorCode::PermissionDenied
                    }
                    crate::plugin::PluginError::NotFound(_)
                    | crate::plugin::PluginError::Disabled(_) => {
                        taomni_plugin_api::ErrorCode::InvalidState
                    }
                    _ => taomni_plugin_api::ErrorCode::InternalError,
                },
                error.to_string(),
            ),
        })
    })
    .await
    .map_err(|error| {
        taomni_plugin_api::RpcError::new(
            taomni_plugin_api::ErrorCode::InternalError,
            error.to_string(),
        )
    })?
}

#[tauri::command]
pub fn plugin_cancel_request(slug: String, request_id: String, state: State<'_, AppState>) -> bool {
    state.plugins.cancel_request(&slug, &request_id)
}

/// Start a resumable module package download. The task remains owned by the
/// native manager after this command returns, so closing the settings view does
/// not cancel it. Paths are validated by the download service and should point
/// at the app's plugin staging directory.
#[tauri::command]
pub async fn plugin_download_start(
    id: String,
    url: String,
    partial_path: String,
    completed_path: String,
    expected_total: Option<u64>,
    expected_sha256: Option<String>,
    proxy_mode: Option<String>,
    application_proxy: Option<PluginDownloadProxyEndpoint>,
    feature_proxy: Option<PluginDownloadProxyEndpoint>,
    state: State<'_, AppState>,
) -> Result<DownloadProgress, String> {
    let service =
        super::plugin_network::service(&state, proxy_mode, application_proxy, feature_proxy)?;
    let download_root = state.plugins.root().join(".downloads");
    std::fs::create_dir_all(&download_root)
        .map_err(|error| format!("create module download staging root: {error}"))?;
    let partial_path = PathBuf::from(partial_path);
    let completed_path = PathBuf::from(completed_path);
    validate_download_paths_within_root(&partial_path, &completed_path, &download_root)
        .map_err(|error| error.to_string())?;
    let request = DownloadRequest {
        id: id.clone(),
        url,
        partial_path,
        completed_path,
        expected_total,
        expected_sha256,
        proxy: ProxyRoute::NoProxy,
    };
    state
        .plugin_downloads
        .start_with_service(request, service)
        .await
        .map_err(|error| error.to_string())?;
    state
        .plugin_downloads
        .snapshot(&id)
        .await
        .ok_or_else(|| "download task disappeared after start".into())
}

#[tauri::command]
pub async fn plugin_download_status(
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<DownloadProgress>, String> {
    Ok(state.plugin_downloads.snapshot(&id).await)
}

#[tauri::command]
pub async fn plugin_download_cancel(
    id: String,
    state: State<'_, AppState>,
) -> Result<DownloadProgress, String> {
    state
        .plugin_downloads
        .cancel(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn plugin_download_forget(id: String, state: State<'_, AppState>) -> Result<(), String> {
    state
        .plugin_downloads
        .forget(&id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn plugin_download_list(
    state: State<'_, AppState>,
) -> Result<crate::plugin::download::DownloadListing, String> {
    Ok(state.plugin_downloads.list().await)
}

#[tauri::command]
pub async fn plugin_download_resume(
    id: String,
    proxy_mode: Option<String>,
    application_proxy: Option<PluginDownloadProxyEndpoint>,
    feature_proxy: Option<PluginDownloadProxyEndpoint>,
    state: State<'_, AppState>,
) -> Result<DownloadProgress, String> {
    let service =
        super::plugin_network::service(&state, proxy_mode, application_proxy, feature_proxy)?;
    state
        .plugin_downloads
        .resume_with_service(&id, service)
        .await
        .map_err(|error| error.to_string())?;
    state
        .plugin_downloads
        .snapshot(&id)
        .await
        .ok_or_else(|| "module download task was not registered".to_owned())
}

/// Fetch and authenticate the catalog and its detached signature over the
/// same selected proxy. Persist the verified bytes for subsequent installs.
#[tauri::command]
pub async fn plugin_catalog_fetch(
    url: String,
    proxy_mode: Option<String>,
    application_proxy: Option<PluginDownloadProxyEndpoint>,
    feature_proxy: Option<PluginDownloadProxyEndpoint>,
    state: State<'_, AppState>,
) -> Result<ModuleCatalog, String> {
    let service =
        super::plugin_network::service(&state, proxy_mode, application_proxy, feature_proxy)?;
    crate::plugin::fetch_trusted_catalog(&service, &url, state.plugins.root()).await
}

/// Read the installed 0.5.x profile before any upgrade writes occur. The
/// command deliberately derives the profile root from the native registry so
/// a renderer cannot make the migration scanner read an arbitrary directory.
#[tauri::command]
pub fn plugin_migration_inspect(
    from_version: Option<String>,
    state: State<'_, AppState>,
) -> Result<crate::plugin::migration::LegacyInstallSnapshot, String> {
    use crate::plugin::migration::MigrationJournal;
    let root = legacy_profile_root(&state);
    let mut snapshot = inspect_legacy_profile(&root, from_version, &state)?;
    if let Ok(journal) = MigrationJournal::load(&root.join("migration/journal.json")) {
        snapshot
            .candidates
            .retain(|candidate| !journal.has_valid_commit(candidate.item));
    }
    Ok(snapshot)
}

fn inspect_legacy_profile(
    root: &std::path::Path,
    from_version: Option<String>,
    state: &AppState,
) -> Result<crate::plugin::migration::LegacyInstallSnapshot, String> {
    use crate::plugin::migration::{MigrationItem, inspect_legacy_install};
    let mut snapshot = inspect_legacy_install(root, legacy_version(from_version))?;
    if state.legacy.mfa.legacy_store()?.is_none() {
        snapshot
            .candidates
            .retain(|candidate| candidate.item != MigrationItem::Mfa);
    }
    Ok(snapshot)
}

/// Acknowledge core-owned sessions once their verified viewer is ready.
/// Other candidates keep their journal state until their exporters run.
#[tauri::command]
pub fn plugin_migration_execute(
    from_version: Option<String>,
    state: State<'_, AppState>,
) -> Result<crate::plugin::migration::MigrationExecutionResult, String> {
    let source_root = legacy_profile_root(&state);
    let snapshot = inspect_legacy_profile(&source_root, from_version, &state)?;
    let journal_path = source_root.join("migration").join("journal.json");
    let executor = crate::plugin::migration::MigrationExecutor::new(
        source_root,
        state.plugins.root().to_path_buf(),
        journal_path,
        snapshot.from_version.clone(),
        crate::plugin::CORE_API_VERSION,
    )?;
    state.plugins.record_legacy_migration(&executor, &snapshot)
}

#[tauri::command]
pub async fn plugin_mfa_migrate_and_restart(
    app: AppHandle,
    window: tauri::WebviewWindow,
    archive: Option<PathBuf>,
    signature: Option<PathBuf>,
    master_password: String,
    operation_id: Option<String>,
) -> Result<(), String> {
    let request = zeroize::Zeroizing::new(master_password);
    crate::windowing::origin::require_lifecycle_owner(&app, &window)?;
    crate::runtime::document_lifecycle::require_approval(&app, operation_id.as_deref())?;
    let owner = app.clone();
    let handoff = tauri::async_runtime::spawn_blocking(move || {
        let package = match (archive, signature) {
            (Some(archive), Some(signature)) => (archive, signature),
            (None, None) => {
                use tauri::Manager;
                owner
                    .state::<AppState>()
                    .plugins
                    .installed_mfa_upgrade_package()?
            }
            _ => return Err("Choose both the MFA package and its detached signature".into()),
        };
        crate::runtime::mfa_restart::MfaRestart::prepare(&owner, package.0, package.1, request)
    })
    .await
    .map_err(|error| error.to_string())??;
    // Recheck after asynchronous package preparation, before handing off
    // ownership. A rejected request drops the unapproved helper.
    crate::windowing::origin::require_lifecycle_owner(&app, &window)?;
    crate::runtime::shutdown::request(
        app,
        crate::runtime::shutdown::ExitAction::UpgradeMfa(handoff, operation_id),
    )
    .await
}

#[tauri::command]
pub async fn plugin_mfa_migration_required(state: State<'_, AppState>) -> Result<bool, String> {
    if state.legacy.mfa.legacy_store()?.is_none() {
        return Ok(false);
    }
    let profile = legacy_profile_root(&state);
    tauri::async_runtime::spawn_blocking(move || {
        crate::mfa::ownership::legacy_has_accounts(&profile)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn plugin_mfa_migration_result(state: State<'_, AppState>) -> Option<&'static str> {
    let result = crate::runtime::mfa_restart::last_result()?;
    if result == "complete" && !matches!(state.legacy.mfa.legacy_store(), Ok(None)) {
        return None;
    }
    Some(result)
}

pub(super) fn handles(command: &str) -> bool {
    matches!(
        command,
        "plugin_list"
            | "plugin_set_enabled"
            | "plugin_owner_activation"
            | "plugin_install_staged"
            | "plugin_install_archive"
            | "plugin_rollback"
            | "plugin_uninstall"
            | "plugin_refresh"
            | "plugin_invoke"
            | "plugin_cancel_request"
            | "plugin_transfer_stage_document"
            | "plugin_transfer_write_binary"
            | "plugin_transfer_read_binary"
            | "plugin_transfer_release"
            | "plugin_download_start"
            | "plugin_download_status"
            | "plugin_download_cancel"
            | "plugin_download_forget"
            | "plugin_download_list"
            | "plugin_download_resume"
            | "plugin_catalog_fetch"
            | "plugin_network_get"
            | "plugin_network_save"
            | "plugin_marketplace_catalog"
            | "plugin_marketplace_download"
            | "plugin_marketplace_review"
            | "plugin_marketplace_install"
            | "plugin_marketplace_provision"
            | "plugin_marketplace_dismiss_new"
            | "plugin_migration_inspect"
            | "plugin_migration_execute"
            | "plugin_mfa_migrate_and_restart"
            | "plugin_mfa_migration_required"
            | "plugin_mfa_migration_result"
    )
}

pub(super) fn handle(invoke: tauri::ipc::Invoke<tauri::Wry>) -> bool {
    let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        crate::commands::plugin::plugin_list,
        crate::commands::plugin::plugin_set_enabled,
        crate::commands::plugin::owner_activation::plugin_owner_activation,
        crate::commands::plugin::plugin_install_staged,
        crate::commands::plugin::plugin_install_archive,
        crate::commands::plugin::plugin_rollback,
        crate::commands::plugin::plugin_uninstall,
        crate::commands::plugin::plugin_refresh,
        crate::commands::plugin::plugin_invoke,
        crate::commands::plugin::plugin_cancel_request,
        crate::commands::plugin_transfer::plugin_transfer_stage_document,
        crate::commands::plugin_transfer::plugin_transfer_write_binary,
        crate::commands::plugin_transfer::plugin_transfer_read_binary,
        crate::commands::plugin_transfer::plugin_transfer_release,
        crate::commands::plugin::plugin_download_start,
        crate::commands::plugin::plugin_download_status,
        crate::commands::plugin::plugin_download_cancel,
        crate::commands::plugin::plugin_download_forget,
        crate::commands::plugin::plugin_download_list,
        crate::commands::plugin::plugin_download_resume,
        crate::commands::plugin::plugin_catalog_fetch,
        crate::commands::plugin_network::plugin_network_get,
        crate::commands::plugin_network::plugin_network_save,
        crate::commands::plugin_marketplace::plugin_marketplace_catalog,
        crate::commands::plugin_marketplace::plugin_marketplace_download,
        crate::commands::plugin_marketplace::plugin_marketplace_review,
        crate::commands::plugin_marketplace::plugin_marketplace_install,
        crate::commands::plugin_marketplace::plugin_marketplace_provision,
        crate::commands::plugin_marketplace::plugin_marketplace_dismiss_new,
        crate::commands::plugin::plugin_migration_inspect,
        crate::commands::plugin::plugin_migration_execute,
        crate::commands::plugin::plugin_mfa_migrate_and_restart,
        crate::commands::plugin::plugin_mfa_migration_required,
        crate::commands::plugin::plugin_mfa_migration_result,
    ];
    handler(invoke)
}
