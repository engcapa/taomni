//! Supervise the authenticated Provider and put its scope back to inert on exit.

use super::{HEARTBEAT_CHECK, Options, ShutdownSignals, proxy_flow, write_event};
use std::time::Duration;
use taomni_redirector::{
    bridge_protocol::{
        BRIDGE_PROTOCOL_VERSION, BridgeCommand, BridgeEvent, ManagementReader, decode_line,
    },
    identity::redirector_peer_pid,
    inert_actions,
    ipc::send_intercept_config,
};
use tokio::{
    io::{AsyncBufRead, AsyncWrite, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    process::Child,
    task::JoinSet,
    time::Instant,
};

const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(10);
const DISABLE_DRAIN: Duration = Duration::from_millis(300);
const CONTROL_WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const FLOW_ACCEPT_RETRY: Duration = Duration::from_millis(100);
const MAX_BRIDGE_FLOWS: usize = 512;

fn bridge_flow_capacity(file_descriptor_limit: u64) -> usize {
    // Each forwarded flow holds two sockets. Keep a separate bridge-side
    // budget in addition to the core semaphore, including waiting connects.
    usize::try_from(file_descriptor_limit.saturating_sub(128) / 2)
        .unwrap_or(MAX_BRIDGE_FLOWS)
        .clamp(1, MAX_BRIDGE_FLOWS)
}

fn retryable_accept_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::WouldBlock
    ) || matches!(error.raw_os_error(), Some(libc::EMFILE | libc::ENFILE))
}

async fn write_scope(
    control: &mut UnixStream,
    actions: &[String],
    operation: &str,
) -> Result<(), String> {
    tokio::time::timeout(
        CONTROL_WRITE_TIMEOUT,
        send_intercept_config(control, actions),
    )
    .await
    .map_err(|_| format!("{operation}: timed out writing Redirector control frame"))?
    .map_err(|error| format!("{operation}: {error}"))
}

pub(super) async fn manage(
    options: &Options,
    listener: &UnixListener,
    launcher: &mut Child,
    signals: &mut ShutdownSignals,
    (mut control, provider_pid): (UnixStream, u32),
    input: impl AsyncBufRead + Unpin,
    mut output: impl AsyncWrite + Unpin,
) -> Result<(), String> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(format!(
            "read Redirector bridge file descriptor limit: {}",
            std::io::Error::last_os_error()
        ));
    }
    let flow_capacity = bridge_flow_capacity(limit.rlim_cur);
    let mut input = ManagementReader::new(input);
    write_event(
        &mut output,
        &BridgeEvent::ControlReady {
            version: BRIDGE_PROTOCOL_VERSION,
            provider_pid,
        },
    )
    .await?;

    let mut heartbeat = tokio::time::interval(HEARTBEAT_CHECK);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_management = Instant::now();
    let mut session_id: Option<String> = None;
    let mut generation = 0u64;
    let mut requested_stop = None;
    let mut active = false;
    let mut flows = JoinSet::new();
    let mut stop_reason = None;
    let mut accept_retry_at = Instant::now();
    let mut launcher_running = launcher
        .try_wait()
        .map_err(|error| format!("inspect Redirector launcher: {error}"))?
        .is_none();

    let management_result: Result<(), String> = async {
        loop {
            tokio::select! {
            read = input.next_line() => {
                let Some(line) = read.map_err(|error| format!("read management command: {error}"))? else {
                    stop_reason = Some("parent management pipe closed".into());
                    break;
                };
                last_management = Instant::now();
                let command: BridgeCommand = match decode_line(&line) {
                    Ok(command) => command,
                    Err(error) => {
                        stop_reason = Some(format!("invalid management command: {error}"));
                        break;
                    }
                };
                if command.version() != BRIDGE_PROTOCOL_VERSION {
                    stop_reason = Some(format!(
                            "management protocol version {} is unsupported (expected {BRIDGE_PROTOCOL_VERSION})",
                            command.version()
                    ));
                    break;
                }
                match command {
                    BridgeCommand::Apply { request_id, session_id: requested, generation: requested_generation, actions, .. } => {
                        if active || requested.trim().is_empty() || requested_generation == 0 {
                            stop_reason = Some("invalid Apply command: duplicate, empty, or zero-generation bridge session".into());
                            break;
                        }
                        if let Some(reason) = options.exited_owner() {
                            stop_reason = Some(reason);
                            break;
                        }
                        write_scope(&mut control, &actions, "apply Redirector scope").await?;
                        session_id = Some(requested.clone());
                        generation = requested_generation;
                        active = true;
                        write_event(
                            &mut output,
                            &BridgeEvent::Applied {
                                version: BRIDGE_PROTOCOL_VERSION,
                                request_id,
                                session_id: requested,
                                generation,
                            },
                        )
                        .await?;
                    }
                    BridgeCommand::Ping { request_id, session_id: requested, generation: requested_generation, .. } => {
                        if session_id.as_deref() != Some(requested.as_str()) || generation != requested_generation {
                            stop_reason = Some("heartbeat session/generation mismatch".into());
                            break;
                        }
                        write_event(
                            &mut output,
                            &BridgeEvent::Pong {
                                version: BRIDGE_PROTOCOL_VERSION,
                                request_id,
                                session_id: requested,
                                generation,
                            },
                        )
                        .await?;
                    }
                    BridgeCommand::Stop { request_id, session_id: requested, generation: requested_generation, .. } => {
                        if request_id == 0 || session_id.as_deref() != Some(requested.as_str()) || generation != requested_generation {
                            stop_reason = Some("stop request/session/generation mismatch".into());
                        } else {
                            requested_stop = Some(request_id);
                        }
                        break;
                    }
                }
            }
            accepted = async {
                tokio::time::sleep_until(accept_retry_at).await;
                listener.accept().await
            }, if active && flows.len() < flow_capacity => {
                let (provider_flow, _) = match accepted {
                    Ok(accepted) => accepted,
                    Err(error) if retryable_accept_error(&error) => {
                        eprintln!("sockscap bridge: temporary Redirector flow accept failure: {error}");
                        accept_retry_at = Instant::now() + FLOW_ACCEPT_RETRY;
                        continue;
                    }
                    Err(error) => return Err(format!("accept Redirector flow: {error}")),
                };
                let flow_pid = match redirector_peer_pid(&provider_flow) {
                    Ok(pid) if pid == provider_pid => pid,
                    Ok(pid) => {
                        eprintln!(
                            "sockscap bridge: rejected flow from Redirector pid {pid}; control pid is {provider_pid}"
                        );
                        continue;
                    }
                    Err(error) => {
                        eprintln!("sockscap bridge: rejected unverified flow peer: {error}");
                        continue;
                    }
                };
                let flow_socket = options.flow_socket.clone();
                let parent_pid = options.parent_pid;
                flows.spawn(async move {
                    proxy_flow(provider_flow, &flow_socket, flow_pid, parent_pid).await
                });
            }
            ready = control.readable(), if active => {
                ready.map_err(|error| format!("monitor Redirector control channel: {error}"))?;
                let mut unexpected = [0u8; 1];
                match control.try_read(&mut unexpected) {
                    Ok(0) => {
                        stop_reason = Some("Redirector Provider closed the control channel".into());
                        break;
                    }
                    Ok(_) => {
                        stop_reason = Some("Redirector Provider sent unexpected control data".into());
                        break;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(error) => {
                        stop_reason = Some(format!("Redirector control channel failed: {error}"));
                        break;
                    }
                }
            }
            name = signals.recv() => {
                stop_reason = Some(format!("received {name}"));
                break;
            }
            _ = heartbeat.tick() => {
                if let Some(reason) = options.exited_owner() {
                    stop_reason = Some(reason);
                    break;
                }
                if last_management.elapsed() >= HEARTBEAT_TIMEOUT {
                    stop_reason = Some(format!(
                        "management heartbeat timed out after {}s",
                        HEARTBEAT_TIMEOUT.as_secs()
                    ));
                    break;
                }
            }
                status = launcher.wait(), if launcher_running => {
                    launcher_running = false;
                    match status {
                        Ok(status) if status.success() => {
                            eprintln!("sockscap bridge: Redirector launcher exited successfully");
                        }
                        Ok(status) => {
                            return Err(format!("Redirector launcher exited with {status}"));
                        }
                        Err(error) => {
                            return Err(format!("Redirector launcher wait failed: {error}"));
                        }
                    }
                }
                joined = flows.join_next(), if !flows.is_empty() => {
                    match joined {
                        Some(Ok(Err(error))) => eprintln!("sockscap bridge: flow forwarding failed: {error}"),
                        Some(Err(error)) => eprintln!("sockscap bridge: flow forwarding task failed: {error}"),
                        _ => {}
                    }
                }
            }
        }
        #[allow(unreachable_code)]
        Ok(())
    }
    .await;

    let stop_reason = management_result.err().or(stop_reason);
    eprintln!(
        "sockscap bridge: disabling interception ({})",
        stop_reason.as_deref().unwrap_or("management stop")
    );
    let disable_result = write_scope(
        &mut control,
        &inert_actions(),
        "disable Redirector interception",
    )
    .await;
    tokio::time::sleep(DISABLE_DRAIN).await;
    let _ = control.shutdown().await;
    flows.shutdown().await;

    if let Err(cleanup_error) = disable_result {
        let message =
            stop_reason.unwrap_or_else(|| "Redirector bridge failed to complete Stop".into());
        let _ = write_event(
            &mut output,
            &BridgeEvent::Error {
                version: BRIDGE_PROTOCOL_VERSION,
                request_id: requested_stop,
                message: message.clone(),
                cleanup_error: Some(cleanup_error.clone()),
            },
        )
        .await;
        return Err(format!("{message}; cleanup also failed: {cleanup_error}"));
    }
    if !active {
        let message = stop_reason
            .unwrap_or_else(|| "Redirector bridge stopped before applying capture".into());
        let _ = write_event(
            &mut output,
            &BridgeEvent::Error {
                version: BRIDGE_PROTOCOL_VERSION,
                request_id: requested_stop,
                message: message.clone(),
                cleanup_error: None,
            },
        )
        .await;
        return Err(message);
    }
    write_event(
        &mut output,
        &BridgeEvent::Stopped {
            version: BRIDGE_PROTOCOL_VERSION,
            request_id: requested_stop.unwrap_or(0),
            session_id: session_id.unwrap_or_default(),
            generation,
            reason: stop_reason,
        },
    )
    .await
}

#[cfg(test)]
mod tests;
