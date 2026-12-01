#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod preferences;
mod rates;

use serde_json::Value;
use std::{io, sync::Arc, time::Duration};
use taomni_plugin_api::{ErrorCode, RpcError};
use taomni_plugin_sdk::{HostConfig, Operation, PluginHandler, serve_stdio_with};

const COMMANDS: [&str; 4] = [
    "calculator/preferences/read",
    "calculator/preferences/write",
    "calculator/rates/read",
    "calculator/rates/accept",
];

struct Calculator(preferences::Store);

impl PluginHandler for Calculator {
    fn invoke(
        &self,
        operation: &Operation,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        operation.check_current()?;
        match method {
            "calculator/preferences/read" => self.0.read(),
            "calculator/preferences/write" => self.0.write(
                params.ok_or_else(|| RpcError::from_code(ErrorCode::InvalidParams))?,
                || operation.check_current(),
            ),
            "calculator/rates/read" => self.0.read_rates(),
            "calculator/rates/accept" => {
                let xml = params
                    .as_ref()
                    .and_then(Value::as_str)
                    .ok_or_else(|| RpcError::from_code(ErrorCode::InvalidParams))?;
                self.0.accept_rates(xml, || operation.check_current())
            }
            _ => Err(RpcError::from_code(ErrorCode::MethodNotFound)),
        }
    }
}

fn main() -> io::Result<()> {
    serve_stdio_with(
        HostConfig {
            plugin_id: "taomni-plugin-calculator".into(),
            plugin_version: env!("CARGO_PKG_VERSION").into(),
            commands: COMMANDS.into_iter().map(str::to_owned).collect(),
            permissions: ["fs.dataDir".into(), "network.egress".into()].into(),
            required_services: Default::default(),
            optional_services: Default::default(),
            operation_timeout: Duration::from_secs(10),
            snapshot_timeout: Duration::from_secs(10),
        },
        |storage| {
            let profile =
                storage.ok_or_else(|| io::Error::other("Calculator needs a profile lease"))?;
            Ok(Arc::new(Calculator(preferences::Store::new(
                profile.root().path().to_path_buf(),
            ))))
        },
    )
}
