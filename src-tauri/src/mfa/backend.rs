//! Select the legacy store or the signed host while preserving each profile's data owner.
#[cfg(any(test, feature = "legacy-mfa"))]
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use taomni_mfa_api::INITIALIZATION_REQUIRED;
use taomni_plugin_api::services::CAPTURE_SCREEN_PERMISSION;
use taomni_plugin_services::OperationKind;

use crate::{
    plugin::{LifecycleState, PluginError, PluginRegistry},
    state::AppState,
};

use super::store::MfaStore;
#[cfg(any(test, feature = "legacy-mfa"))]
use super::{access, crypto::DataKey};

pub(crate) struct MfaBackend {
    legacy: Result<Option<MfaStore>, String>,
    #[cfg(any(test, feature = "legacy-mfa"))]
    selected_module: AtomicBool,
    #[cfg(any(test, feature = "legacy-mfa"))]
    legacy_dispatch: Mutex<()>,
    #[cfg(not(any(test, feature = "legacy-mfa")))]
    migration_required: Result<bool, String>,
}

impl MfaBackend {
    pub(crate) fn load(profile: &Path) -> Self {
        let owner = super::ownership::uses_module_data(profile);
        Self {
            #[cfg(not(any(test, feature = "legacy-mfa")))]
            migration_required: owner.clone().and_then(|owned| {
                if owned {
                    Ok(false)
                } else {
                    super::ownership::legacy_has_accounts(profile)
                }
            }),
            legacy: owner.map(|owned| (!owned).then(|| MfaStore::new(profile.join("mfa.db")))),
            #[cfg(any(test, feature = "legacy-mfa"))]
            selected_module: AtomicBool::new(false),
            #[cfg(any(test, feature = "legacy-mfa"))]
            legacy_dispatch: Mutex::new(()),
        }
    }

    pub(crate) fn legacy_store(&self) -> Result<Option<&MfaStore>, String> {
        #[cfg(any(test, feature = "legacy-mfa"))]
        if self.selected_module.load(Ordering::Acquire) {
            return Ok(None);
        }
        self.legacy
            .as_ref()
            .map(Option::as_ref)
            .map_err(Clone::clone)
    }

    /// The dispatch lock also covers each legacy operation, so a concurrent
    /// legacy add cannot race the decision that the profile has no accounts.
    #[cfg(any(test, feature = "legacy-mfa"))]
    fn with_legacy<T>(
        &self,
        registry: &PluginRegistry,
        profile: &Path,
        operation: impl FnOnce(&MfaStore) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        let _dispatch = self.legacy_dispatch.lock().map_err(|e| e.to_string())?;
        let Some(store) = self.legacy_store()? else {
            return Ok(None);
        };
        if let Some(record) = registry.get("mfa") {
            let enabled = record.state == LifecycleState::Enabled && record.reason.is_none();
            if !super::ownership::legacy_has_accounts(profile)? {
                if enabled {
                    self.selected_module.store(true, Ordering::Release);
                }
                return Ok(None);
            }
            // The signed renderer uses the release migration boundary in QA.
            if enabled && record.manifest.entry.frontend.is_some() {
                return Err(taomni_mfa_api::LEGACY_MIGRATION_REQUIRED.into());
            }
        }
        operation(store).map(Some)
    }

    #[cfg(not(any(test, feature = "legacy-mfa")))]
    fn require_module_owner(&self) -> Result<(), String> {
        if self.migration_required.clone()? {
            return Err(taomni_mfa_api::LEGACY_MIGRATION_REQUIRED.into());
        }
        Ok(())
    }
}

pub(crate) async fn run<T: DeserializeOwned + Send + 'static, A: Send + 'static>(
    state: &AppState,
    method: &'static str,
    kind: OperationKind,
    args: A,
    wire: impl Fn(&A) -> Value + Send + 'static,
    #[cfg(any(test, feature = "legacy-mfa"))] legacy: impl FnOnce(
        &mut rusqlite::Connection,
        &DataKey,
        A,
    ) -> Result<T, String>,
) -> Result<T, String> {
    #[cfg(not(any(test, feature = "legacy-mfa")))]
    state.legacy.mfa.require_module_owner()?;
    #[cfg(any(test, feature = "legacy-mfa"))]
    let args = {
        let mut args = Some(args);
        if let Some(result) =
            state
                .legacy
                .mfa
                .with_legacy(&state.plugins, &state.core.paths.data, |store| {
                    access::with_key(
                        &state.plugins,
                        &state.core.vault,
                        store,
                        kind,
                        |conn, key| {
                            legacy(conn, key, args.take().expect("legacy operation runs once"))
                        },
                    )
                })?
        {
            return Ok(result);
        }
        args.expect("module operation retains its arguments")
    };
    on_host(state, move |registry| {
        call(registry, method, kind, || wire(&args), deadline()).and_then(decode)
    })
    .await
}

async fn replicate(
    state: &AppState,
    payload: Value,
    password: Option<zeroize::Zeroizing<String>>,
) -> Result<Value, String> {
    #[cfg(not(any(test, feature = "legacy-mfa")))]
    state.legacy.mfa.require_module_owner()?;
    #[cfg(any(test, feature = "legacy-mfa"))]
    if state
        .legacy
        .mfa
        .with_legacy(&state.plugins, &state.core.paths.data, |_| Ok(()))?
        .is_some()
    {
        return Err(taomni_mfa_api::LEGACY_MIGRATION_REQUIRED.into());
    }
    on_host(state, move |registry| {
        let invoke = |args| {
            registry
                .replicate_mfa(args, password.as_ref().map(|p| p.as_str()), deadline())
                .map_err(error)
        };
        if password.is_some() && payload["type"] == "pair" {
            let first = invoke(payload.clone());
            if !first.as_ref().is_err_and(|e| e == INITIALIZATION_REQUIRED) {
                return first;
            }
            registry
                .invoke_scoped(
                    "mfa",
                    "mfa_initialize_empty",
                    json!({}),
                    &uuid::Uuid::new_v4().to_string(),
                    OperationKind::InitializeEmptyStore,
                    deadline(),
                )
                .map_err(error)?;
        }
        invoke(payload)
    })
    .await
    .map_err(|e| match e.as_str() {
        "KEY_REQUIRED"
        | "LOCAL_IO"
        | "INTEGRITY"
        | "LIMIT"
        | "STALE_REVIEW"
        | "HISTORY_MISSING"
        | "DUPLICATE_TOTP"
        | "CONFLICT"
        | "PENDING_WRITES"
        | "SYNC_FIRST"
        | "VAULT_LOCKED"
        | "VAULT_BAD_PASSWORD"
        | "VAULT_PASSWORD_REQUIRED"
        | taomni_mfa_api::LEGACY_MIGRATION_REQUIRED => e,
        _ => "MFA_UNAVAILABLE".into(),
    })
}

pub(crate) async fn pair_sync(
    state: &AppState,
    id: uuid::Uuid,
    code: &str,
    password: zeroize::Zeroizing<String>,
) -> Result<String, String> {
    decode(
        replicate(
            state,
            json!({"type":"pair","id":id,"code":code}),
            Some(password),
        )
        .await?,
    )
}

pub(crate) async fn sync(
    state: &AppState,
    id: uuid::Uuid,
    wrapped: &str,
    action: taomni_sync::Action,
) -> Result<taomni_sync::Outcome, String> {
    decode(
        replicate(
            state,
            json!({"type":"run","id":id,"wrapped":wrapped,"action":action}),
            None,
        )
        .await?,
    )
}

/// The original dataset code is unwrapped exclusively by its signed owner.
/// Old hosts keep their ordinary pairing/sync behavior and cannot fall back
/// to initializing an empty database for this request.
pub(crate) async fn recover_sync(
    state: &AppState,
    id: uuid::Uuid,
    wrapped: &str,
    password: zeroize::Zeroizing<String>,
) -> Result<zeroize::Zeroizing<String>, String> {
    let record = state.plugins.get("mfa").ok_or("MFA_UNAVAILABLE")?;
    if !semver::Version::parse(&record.manifest.version)
        .is_ok_and(|v| v >= semver::Version::new(0, 1, 6))
    {
        return Err("MFA_UPGRADE_REQUIRED".into());
    }
    let result = replicate(
        state,
        json!({"type":"recover","id":id,"wrapped":wrapped}),
        Some(password),
    )
    .await?;
    match result {
        Value::String(code) => Ok(zeroize::Zeroizing::new(code)),
        _ => Err("INTEGRITY".into()),
    }
}

pub(crate) async fn export(
    state: &AppState,
    id: String,
    password: zeroize::Zeroizing<String>,
) -> Result<String, String> {
    #[cfg(not(any(test, feature = "legacy-mfa")))]
    state.legacy.mfa.require_module_owner()?;
    #[cfg(any(test, feature = "legacy-mfa"))]
    if let Some(result) =
        state
            .legacy
            .mfa
            .with_legacy(&state.plugins, &state.core.paths.data, |store| {
                access::export_with_password(
                    &state.plugins,
                    &state.core.vault,
                    store,
                    &id,
                    &password,
                )
            })?
    {
        return Ok(result);
    }
    on_host(state, move |registry| {
        registry
            .export_mfa_uri(&id, &password, deadline())
            .map_err(error)
            .and_then(decode)
    })
    .await
}

pub(crate) async fn reset(state: &AppState) -> Result<(), String> {
    #[cfg(not(any(test, feature = "legacy-mfa")))]
    state.legacy.mfa.require_module_owner()?;
    #[cfg(any(test, feature = "legacy-mfa"))]
    if state
        .legacy
        .mfa
        .with_legacy(&state.plugins, &state.core.paths.data, |store| {
            access::reset_store(&state.plugins, &state.core.vault, store)
        })?
        .is_some()
    {
        return Ok(());
    }
    on_host(state, move |registry| {
        registry
            .reset_mfa_host(deadline())
            .map_err(error)
            .and_then(decode)
    })
    .await
}

pub(super) async fn scan_in_host(
    state: &AppState,
    window: tauri::WebviewWindow,
) -> Result<Option<Vec<String>>, String> {
    const METHOD: &str = "mfa_scan_screen_codes";
    let registry = &state.plugins;
    if !registry.get("mfa").is_some_and(|record| {
        record.state == LifecycleState::Enabled
            && record.reason.is_none()
            && record.manifest.commands.contains(METHOD)
            && record
                .manifest
                .permissions
                .contains(CAPTURE_SCREEN_PERMISSION)
    }) {
        return Ok(None);
    }
    on_host(state, move |registry| {
        registry
            .invoke_scoped_capture(
                window,
                "mfa",
                METHOD,
                json!({}),
                &uuid::Uuid::new_v4().to_string(),
                deadline(),
            )
            .map_err(|failure| match error(failure).as_str() {
                "SCREEN_PERMISSION_REQUIRED" => super::ERR_SCREEN_PERMISSION.into(),
                "SCREEN_CAPTURE_NO_DISPLAY" => super::ERR_NO_DISPLAY.into(),
                "SCREEN_CAPTURE_FAILED" => super::ERR_CAPTURE_FAILED.into(),
                message => message.to_owned(),
            })
            .and_then(decode)
            .map(Some)
    })
    .await
}

async fn on_host<T: Send + 'static>(
    state: &AppState,
    operation: impl FnOnce(&PluginRegistry) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let registry = state.plugins.clone();
    tauri::async_runtime::spawn_blocking(move || operation(&registry))
        .await
        .map_err(|error| error.to_string())?
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn call(
    registry: &PluginRegistry,
    method: &str,
    kind: OperationKind,
    params: impl Fn() -> Value,
    deadline: Instant,
) -> Result<Value, String> {
    let invoke = |method, kind, params| {
        registry
            .invoke_scoped(
                "mfa",
                method,
                params,
                &uuid::Uuid::new_v4().to_string(),
                kind,
                deadline,
            )
            .map_err(error)
    };
    let first = invoke(method, kind, params());
    if first
        .as_ref()
        .is_err_and(|error| error == INITIALIZATION_REQUIRED)
    {
        // The first call returned without committing. Its shared permit has
        // been released before we admit the separate initialization.
        invoke(
            "mfa_initialize_empty",
            OperationKind::InitializeEmptyStore,
            json!({}),
        )?;
        return invoke(method, kind, params());
    }
    first
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|_| "MFA_RESULT_DECODING_FAILED".into())
}

fn error(error: PluginError) -> String {
    match error {
        PluginError::Rpc { message, .. } | PluginError::HostRequest(message)
            if message == "STALE_PLUGIN_CONTEXT" =>
        {
            crate::vault::ERR_VAULT_LOCKED.into()
        }
        PluginError::Rpc { message, .. } | PluginError::HostRequest(message) => message,
        other => other.to_string(),
    }
}
