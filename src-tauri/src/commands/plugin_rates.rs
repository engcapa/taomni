//! The calculator may refresh its own reference data through the core proxy.
//! Renderers do not control the network endpoint, staging paths or validation.

use serde_json::Value;
use taomni_plugin_api::{ErrorCode, RpcError};

use crate::{
    plugin::{
        LifecycleState,
        data_contract::PluginDataRoot,
        download::HttpDownloadService,
        network::{ModuleNetworkConfig, transport_proxy},
        rates_download::{ACCEPT, MAX_BYTES},
    },
    state::AppState,
};

pub(super) use crate::plugin::rates_download::CALCULATOR;

const START: &str = "calculator/rates/start";
const STATUS: &str = "calculator/rates/status";
const CANCEL: &str = "calculator/rates/cancel";
const LOAD_NETWORK: &str = "calculator/rates/network/read";
const SAVE_NETWORK: &str = "calculator/rates/network/write";

pub(super) fn handles(command: &str) -> bool {
    matches!(
        command,
        START | STATUS | CANCEL | ACCEPT | LOAD_NETWORK | SAVE_NETWORK
    )
}

pub(super) async fn invoke(
    state: &AppState,
    command: &str,
    payload: Option<Value>,
) -> Result<Value, RpcError> {
    if command == ACCEPT {
        return Err(RpcError::from_code(ErrorCode::MethodNotFound));
    }
    let record = state
        .plugins
        .get(CALCULATOR)
        .filter(|record| record.state == LifecycleState::Enabled)
        .ok_or_else(|| RpcError::from_code(ErrorCode::InvalidState))?;
    if !record
        .manifest
        .permissions
        .iter()
        .any(|permission| permission == "network.egress")
        || !record
            .manifest
            .commands
            .iter()
            .any(|method| method == ACCEPT)
    {
        return Err(RpcError::from_code(ErrorCode::PermissionDenied));
    }
    let value = match command {
        STATUS => serde_json::to_value(state.rate_updates.status().await.map_err(state_error)?),
        CANCEL => serde_json::to_value(state.rate_updates.cancel().await.map_err(state_error)?),
        START => {
            let settings = read_network(state)?;
            let service = || {
                let db = state
                    .core
                    .db
                    .lock()
                    .map_err(|_| "Proxy session database is unavailable")?;
                let proxy = transport_proxy(
                    &settings,
                    &state.core.paths.config.join("taomni/proxy.json"),
                    Some(&db),
                    Some(&state.core.vault),
                )?;
                HttpDownloadService::for_snapshot(proxy, MAX_BYTES)
                    .map_err(|error| error.to_string())
            };
            serde_json::to_value(
                state
                    .rate_updates
                    .start(service)
                    .await
                    .map_err(state_error)?,
            )
        }
        LOAD_NETWORK => serde_json::to_value(read_network(state)?),
        SAVE_NETWORK => {
            let settings: ModuleNetworkConfig =
                serde_json::from_value(payload.unwrap_or(Value::Null))
                    .map_err(|_| RpcError::from_code(ErrorCode::InvalidParams))?;
            settings.save(&config_path(state)?).map_err(state_error)?;
            return Ok(Value::Null);
        }
        _ => return Err(RpcError::from_code(ErrorCode::MethodNotFound)),
    };
    value.map_err(state_error)
}

fn config_path(state: &AppState) -> Result<std::path::PathBuf, RpcError> {
    let root = PluginDataRoot::open(state.plugins.root(), CALCULATOR).map_err(state_error)?;
    Ok(root.data.join("network.json"))
}

fn read_network(state: &AppState) -> Result<ModuleNetworkConfig, RpcError> {
    ModuleNetworkConfig::load(&config_path(state)?).map_err(state_error)
}

fn state_error(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::InvalidState, error.to_string())
}
