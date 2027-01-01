use super::lifetime::RedirectorStartError;
use super::limits::CONTROL_CONNECT_TIMEOUT;
use super::limits::STOP_TIMEOUT;
use crate::sockscap::redirector::bridge_protocol::BRIDGE_PROTOCOL_VERSION;
use crate::sockscap::redirector::bridge_protocol::BridgeCommand;
use crate::sockscap::redirector::bridge_protocol::BridgeEvent;
use crate::sockscap::redirector::bridge_protocol::ManagementReader;
use crate::sockscap::redirector::bridge_protocol::decode_line;
use crate::sockscap::redirector::bridge_protocol::encode_line;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::io::BufReader;
use tokio::io::BufWriter;
use tokio::net::UnixListener;
use tokio::process::Child;
use tokio::process::ChildStdin;
use tokio::process::ChildStdout;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub(super) struct SocketCleanup(pub(super) PathBuf);

impl Drop for SocketCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(super) struct BridgeSession {
    pub(super) child: Child,
    pub(super) input: BufWriter<ChildStdin>,
    pub(super) output: ManagementReader<BufReader<ChildStdout>>,
    pub(super) session_id: String,
    pub(super) provider_pid: u32,
    pub(super) module_host_pid: u32,
    pub(super) generation: u64,
    pub(super) next_request_id: u64,
}

pub(super) fn random_socket_path(label: &str) -> PathBuf {
    PathBuf::from(format!(
        "/tmp/taomni-redirector-{label}-{}.sock",
        uuid::Uuid::new_v4().simple()
    ))
}

pub(super) fn bind_private_listener(path: &PathBuf) -> Result<UnixListener, String> {
    let listener = UnixListener::bind(path)
        .map_err(|error| format!("bind Redirector IPC {}: {error}", path.display()))?;
    if let Err(error) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        let _ = std::fs::remove_file(path);
        return Err(format!("secure Redirector IPC {}: {error}", path.display()));
    }
    Ok(listener)
}

/// The enabled package advertises its secondary entrypoint over the host channel.
async fn spawn_bridge(
    registry: &std::sync::Arc<crate::plugin::PluginRegistry>,
    redirector: &std::path::Path,
    provider_socket: &std::path::Path,
    flow_socket: &std::path::Path,
) -> Result<(Child, u32), String> {
    use crate::plugin::LifecycleState;
    use taomni_sockscap_api::{REDIRECTOR_BRIDGE_ARG, RUNTIME_INFO, RuntimeInfo, SLUG};
    let provider = provider_socket.to_path_buf();
    let flow = flow_socket.to_path_buf();
    let redirector = redirector.to_path_buf();
    let spawn = move |mut command: Command| {
        command
            .arg("--provider-socket")
            .arg(provider)
            .arg("--flow-socket")
            .arg(flow)
            .arg("--redirector")
            .arg(redirector)
            .arg("--parent-pid")
            .arg(std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(false)
            .spawn()
    };
    let record = registry
        .get(SLUG)
        .filter(|record| record.state == LifecycleState::Enabled && record.reason.is_none())
        .ok_or("Install and enable the SocksCap module before starting capture")?;
    if !record.manifest.commands.contains(RUNTIME_INFO) {
        return Err("Update the SocksCap module to start macOS capture".into());
    }
    let info: RuntimeInfo =
        crate::sockscap::module_host::invoke(registry, RUNTIME_INFO, serde_json::json!({})).await?;
    if info.redirector_bridge_protocol != Some(BRIDGE_PROTOCOL_VERSION) {
        return Err("The installed SocksCap module has an incompatible Redirector bridge".into());
    }
    let birth = info
        .host_start_micros
        .filter(|birth| *birth > 0)
        .ok_or("The SocksCap module did not identify its running host")?;
    let registry = registry.clone();
    let module_host_pid = info.host_pid;
    let child = tokio::task::spawn_blocking(move || {
        registry.launch_verified_mode(SLUG, &record.manifest.version, RUNTIME_INFO, |executable| {
            let mut command = Command::new(executable);
            command
                .arg(REDIRECTOR_BRIDGE_ARG)
                .arg("--module-host")
                .arg(format!("{}:{birth}", info.host_pid));
            spawn(command)
        })
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    Ok((child, module_host_pid))
}

pub(super) async fn launch_bridge(
    registry: &std::sync::Arc<crate::plugin::PluginRegistry>,
    redirector: &std::path::Path,
    provider_socket: &std::path::Path,
    flow_socket: &std::path::Path,
    actions: &[String],
    session_id: &str,
    cancel: &CancellationToken,
) -> Result<BridgeSession, RedirectorStartError> {
    if actions.is_empty() {
        return Err(RedirectorStartError::before_scope(
            "Redirector bridge actions must not be empty",
        ));
    }
    if session_id.trim().is_empty() {
        return Err(RedirectorStartError::before_scope(
            "Redirector bridge session id must not be empty",
        ));
    }
    if cancel.is_cancelled() {
        return Err(RedirectorStartError::before_scope(
            "SocksCap activation cancelled",
        ));
    }
    let (mut child, module_host_pid) =
        spawn_bridge(registry, redirector, provider_socket, flow_socket).await?;
    let Some(stdin) = child.stdin.take() else {
        terminate_bridge_child(&mut child).await;
        return Err(RedirectorStartError::before_scope(
            "Redirector bridge stdin is unavailable",
        ));
    };
    let Some(stdout) = child.stdout.take() else {
        terminate_bridge_child(&mut child).await;
        return Err(RedirectorStartError::before_scope(
            "Redirector bridge stdout is unavailable",
        ));
    };
    let mut input = BufWriter::new(stdin);
    let mut output = ManagementReader::new(BufReader::new(stdout));

    let ready = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            terminate_bridge_child(&mut child).await;
            return Err(RedirectorStartError::before_scope("SocksCap activation cancelled"));
        }
        ready = tokio::time::timeout(CONTROL_CONNECT_TIMEOUT, read_bridge_event(&mut output)) => match ready {
            Ok(Ok(event)) => event,
            Ok(Err(error)) => {
                terminate_bridge_child(&mut child).await;
                return Err(RedirectorStartError::before_scope(error));
            }
            Err(_) => {
                terminate_bridge_child(&mut child).await;
                return Err(RedirectorStartError::before_scope(
                    "timed out waiting for Redirector bridge control readiness",
                ));
            }
        },
    };
    let provider_pid = match ready {
        BridgeEvent::ControlReady {
            version,
            provider_pid,
        } if version == BRIDGE_PROTOCOL_VERSION => provider_pid,
        BridgeEvent::Error { message, .. } => {
            terminate_bridge_child(&mut child).await;
            return Err(RedirectorStartError::before_scope(message));
        }
        event => {
            terminate_bridge_child(&mut child).await;
            return Err(RedirectorStartError::before_scope(format!(
                "unexpected Redirector bridge readiness event: {event:?}"
            )));
        }
    };

    if cancel.is_cancelled() {
        terminate_bridge_child(&mut child).await;
        return Err(RedirectorStartError::before_scope(
            "SocksCap activation cancelled",
        ));
    }
    // After writing Apply, finish the handshake so the caller can stop any
    // active scope using the confirmed session or keep its recovery journal.
    let session_id = session_id.to_string();
    if let Err(error) = write_bridge_command(
        &mut input,
        &BridgeCommand::Apply {
            version: BRIDGE_PROTOCOL_VERSION,
            request_id: 1,
            session_id: session_id.clone(),
            generation: 1,
            actions: actions.to_vec(),
        },
    )
    .await
    {
        terminate_bridge_child(&mut child).await;
        return Err(RedirectorStartError::after_apply(error));
    }
    let applied = match tokio::time::timeout(STOP_TIMEOUT, read_bridge_event(&mut output)).await {
        Ok(Ok(event)) => event,
        Ok(Err(error)) => {
            terminate_bridge_child(&mut child).await;
            return Err(RedirectorStartError::after_apply(error));
        }
        Err(_) => {
            terminate_bridge_child(&mut child).await;
            return Err(RedirectorStartError::after_apply(
                "timed out waiting for Redirector bridge scope apply",
            ));
        }
    };
    match applied {
        BridgeEvent::Applied {
            version,
            request_id,
            session_id: applied_session,
            generation,
        } if version == BRIDGE_PROTOCOL_VERSION
            && request_id == 1
            && applied_session == session_id
            && generation == 1 => {}
        BridgeEvent::Error { message, .. } => {
            terminate_bridge_child(&mut child).await;
            return Err(RedirectorStartError::after_apply(message));
        }
        event => {
            terminate_bridge_child(&mut child).await;
            return Err(RedirectorStartError::after_apply(format!(
                "unexpected Redirector bridge apply event: {event:?}"
            )));
        }
    }

    Ok(BridgeSession {
        child,
        input,
        output,
        session_id,
        provider_pid,
        module_host_pid,
        generation: 1,
        next_request_id: 2,
    })
}

pub(super) async fn wait_for_bridge_exit(
    child: &mut Child,
    timeout: std::time::Duration,
) -> Result<String, String> {
    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(status) => status,
        Err(_) => {
            // The bridge was given its normal exit window (or received SIGTERM
            // first). Reap the child even if kill races with its natural exit.
            let _ = child.start_kill();
            child.wait().await
        }
    }
    .map_err(|error| format!("reap Redirector bridge: {error}"))?;
    Ok(status.to_string())
}

pub(super) async fn terminate_bridge_child_status(child: &mut Child) -> Result<String, String> {
    if let Some(pid) = child.id() {
        // SIGTERM gives the bridge a chance to install the inert scope. If it
        // is still in early startup, termination is safe because no business
        // scope has been applied yet.
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGTERM);
        }
    }
    wait_for_bridge_exit(child, STOP_TIMEOUT).await
}

pub(super) async fn terminate_bridge_child(child: &mut Child) {
    if let Err(error) = terminate_bridge_child_status(child).await {
        tracing::warn!("sockscap: {error}");
    }
}

pub(super) async fn write_bridge_command<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    command: &BridgeCommand,
) -> Result<(), String> {
    writer
        .write_all(encode_line(command)?.as_bytes())
        .await
        .map_err(|error| format!("write Redirector bridge command: {error}"))?;
    writer
        .flush()
        .await
        .map_err(|error| format!("flush Redirector bridge command: {error}"))
}

pub(super) async fn read_bridge_event<R: tokio::io::AsyncBufRead + Unpin>(
    reader: &mut ManagementReader<R>,
) -> Result<BridgeEvent, String> {
    let line = reader
        .next_line()
        .await
        .map_err(|error| format!("read Redirector bridge event: {error}"))?
        .ok_or_else(|| "Redirector bridge event channel closed".to_string())?;
    decode_line(&line).map_err(|error| format!("decode Redirector bridge event: {error}"))
}
