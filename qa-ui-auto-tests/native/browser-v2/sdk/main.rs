//! Disposable, stateless Linux QA plugin host. No browser API or URL input.
// The shared observer also implements modes unavailable over this protocol.
#[allow(dead_code)]
#[path = "../owner/isolated.rs"]
mod isolated;
mod monitor;
mod scope;
mod session;

use serde_json::Value;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use taomni_plugin_api::{ErrorCode, RpcError};
use taomni_plugin_sdk::{HostConfig, Operation, PluginHandler};

const ID: &str = "taomni-plugin-tao-browser";
#[cfg(not(qa_windowless))]
const VERSION: &str = "0.0.3-qa.1";
#[cfg(all(qa_windowless, not(qa_cpu_view)))]
const VERSION: &str = "0.0.4-qa.1";
#[cfg(all(qa_windowless, qa_cpu_view))]
const VERSION: &str = "0.0.5-qa.1";
#[cfg(all(qa_cpu_view, not(qa_windowless)))]
compile_error!("CPU view requires the separate OSR build");
const OPEN: &str = "cefqa/open";
const CLOSE: &str = "cefqa/close";

fn ensure(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("invalid QA host state"))
    }
}

fn config() -> HostConfig {
    HostConfig {
        plugin_id: ID.into(),
        plugin_version: VERSION.into(),
        commands: [OPEN, CLOSE].map(String::from).into(),
        permissions: Default::default(),
        required_services: Default::default(),
        optional_services: Default::default(),
        operation_timeout: Duration::from_secs(30),
        snapshot_timeout: Duration::from_secs(5),
    }
}

#[derive(Default)]
enum State {
    #[default]
    Fresh,
    Running(session::Engine),
    Retired,
}

#[derive(Default)]
struct Host(Mutex<State>);

fn request(method: &str, params: Option<Value>, state: &State) -> Result<(), RpcError> {
    if params.is_some() {
        return Err(RpcError::from_code(ErrorCode::InvalidParams));
    }
    match (method, state) {
        (OPEN, State::Fresh) | (CLOSE, State::Running(_)) => Ok(()),
        (OPEN | CLOSE, _) => Err(RpcError::from_code(ErrorCode::InvalidState)),
        _ => Err(RpcError::from_code(ErrorCode::MethodNotFound)),
    }
}

impl PluginHandler for Host {
    fn invoke(
        &self,
        operation: &Operation,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        operation.check_current()?;
        let mut state = self
            .0
            .try_lock()
            .map_err(|_| RpcError::from_code(ErrorCode::InvalidState))?;
        request(method, params, &state)?;
        // Consume the generation before any fallible work. The SDK runs
        // operations on its persistent business worker while the reader
        // continues to handle cancellation and protocol heartbeats.
        match std::mem::replace(&mut *state, State::Retired) {
            State::Fresh => {
                let engine = session::Engine::open(operation)?;
                operation.check_current()?;
                *state = State::Running(engine);
                Ok(Value::from(std::process::id()))
            }
            State::Running(engine) => {
                engine.close(operation)?;
                Ok(Value::Bool(true))
            }
            State::Retired => Err(RpcError::from_code(ErrorCode::InvalidState)),
        }
    }
}

fn run() -> io::Result<()> {
    scope::desktop()?;
    taomni_plugin_sdk::serve_stdio_with(config(), |storage| {
        ensure(storage.is_some_and(|s| {
            s.root().path() == std::path::Path::new(scope::PROFILE)
                && s.context().owner == "tao-browser"
        }))?;
        Ok(Arc::new(Host::default()))
    })
}

fn main() {
    // Do not surface RPC data, the private profile path or environment.
    std::panic::set_hook(Box::new(|_| {}));
    if run().is_err() {
        std::process::exit(119);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_paths_options_or_replayed_launches() {
        assert!(request(OPEN, None, &State::Fresh).is_ok());
        for method in [OPEN, CLOSE, "navigate", "plugin/enable", "plugin/invoke"] {
            assert!(request(method, None, &State::Retired).is_err());
            for parameter in [
                Value::Null,
                serde_json::json!({"url":"about:blank"}),
                Value::Bool(false),
            ] {
                assert!(request(method, Some(parameter), &State::Fresh).is_err());
            }
        }
        assert!(request(CLOSE, None, &State::Fresh).is_err());
        assert!(request("cefqa/open ", None, &State::Fresh).is_err());
        assert!(request("plugin/enable", None, &State::Fresh).is_err());
    }

    #[test]
    fn no_ambient_activation_or_core_services() {
        let host = config();
        assert_eq!(host.commands.len(), 2);
        assert!(host.permissions.is_empty());
        assert!(host.required_services.is_empty() && host.optional_services.is_empty());
        assert!(scope::desktop().is_err());
    }
}
