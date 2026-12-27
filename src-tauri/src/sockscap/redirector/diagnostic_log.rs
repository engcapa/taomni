//! Release diagnostics from the trusted Core/Bridge lifecycle, not flow data.
use super::runtime::RedirectorTelemetrySnapshot;
use crate::runtime::diagnostic_log::append_json_line;
use serde_json::{Value, json};
use std::path::PathBuf;
use tauri::Manager;

#[derive(Clone)]
pub(crate) struct DiagnosticLog {
    path: PathBuf,
}

impl DiagnosticLog {
    pub(crate) fn for_app(app: &tauri::AppHandle) -> Option<Self> {
        let state = app.try_state::<crate::state::AppState>()?;
        Some(Self {
            path: state
                .core
                .paths
                .data
                .join("cache/diagnostics/sockscap-redirector-runtime.jsonl"),
        })
    }

    pub(crate) fn record(&self, event: &'static str, snapshot: &RedirectorTelemetrySnapshot) {
        if let Err(error) = append_json_line(&self.path, &record_data(event, snapshot)) {
            // This must never prevent inert cleanup or force a needless restart.
            tracing::warn!(kind = ?error.kind(), "sockscap: release diagnostic log unavailable");
        }
    }
}

fn record_data(event: &'static str, snapshot: &RedirectorTelemetrySnapshot) -> Value {
    let recorded_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or_default();
    json!({
        "recordedAtMs": recorded_at_ms,
        "event": event,
        "corePid": std::process::id(),
        "sessionId": uuid::Uuid::parse_str(&snapshot.session_id).ok(),
        "moduleHostPid": snapshot.module_host_pid,
        "bridgePid": snapshot.bridge_pid,
        "providerPid": snapshot.provider_pid,
        "startedAt": snapshot.started_at,
        "lastHeartbeatAt": snapshot.last_heartbeat_at,
        "firstErrorCode": error_code(snapshot.first_error.as_deref().or(snapshot.last_error.as_deref())),
        "cleanupErrorCode": error_code(snapshot.cleanup_error.as_deref()),
        "bridgeStopReasonCode": error_code(snapshot.bridge_stop_reason.as_deref()),
        "bridgeExitStatus": safe_exit_status(snapshot.bridge_exit_status.as_deref()),
        "inertCleanupConfirmed": snapshot.inert_cleanup_confirmed,
        "fileDescriptorLimit": snapshot.file_descriptor_limit,
        "flowCapacity": snapshot.flow_capacity,
    })
}

/// Only emit known categories. Protocol and IO error text may contain paths,
/// unknown message fields, or other private data: never persist that text.
fn error_code(error: Option<&str>) -> Option<&'static str> {
    let lower = error?.to_ascii_lowercase();
    let rules = [
        ("module host pid", "module_host_exited"),
        ("taomni parent pid", "core_exited"),
        (
            "provider closed the control channel",
            "provider_control_closed",
        ),
        (
            "unexpected control data",
            "provider_control_unexpected_data",
        ),
        ("control channel failed", "provider_control_failed"),
        (
            "management heartbeat timed out",
            "management_heartbeat_timeout",
        ),
        ("missed", "core_heartbeat_timeout"),
        ("heartbeat session", "heartbeat_session_mismatch"),
        ("heartbeat failed", "heartbeat_write_failed"),
        ("parent management pipe closed", "management_pipe_closed"),
        ("event channel closed", "event_channel_closed"),
        ("invalid management command", "management_decode_failed"),
        ("decode redirector bridge event", "event_decode_failed"),
        ("unterminated", "management_frame_invalid"),
        ("exceeds", "management_frame_too_large"),
        ("protocol version", "protocol_version_mismatch"),
        ("too many open files", "file_descriptor_exhaustion"),
        ("broken pipe", "broken_pipe"),
        ("connection reset", "connection_reset"),
        (
            "timed out waiting for redirector bridge inert stop",
            "inert_stop_timeout",
        ),
        ("disable redirector interception", "inert_write_failed"),
        ("unexpected bridge stop event", "unexpected_stop_event"),
        ("stopped unexpectedly", "bridge_stopped_unexpectedly"),
        ("event channel failed", "event_channel_failed"),
        ("accept redirector flow", "flow_accept_failed"),
        ("sigterm", "sigterm"),
        ("sigint", "sigint"),
        ("sighup", "sighup"),
        ("sigkill", "sigkill"),
        ("launcher", "launcher_failed"),
        ("management stop", "management_stop"),
    ];
    Some(
        rules
            .iter()
            .find_map(|(needle, code)| lower.contains(needle).then_some(*code))
            .unwrap_or("unclassified"),
    )
}

fn safe_exit_status(status: Option<&str>) -> Option<&str> {
    let status = status?;
    if let Some(code) = status.strip_prefix("exit status: ") {
        return code.parse::<i32>().ok().map(|_| status);
    }
    let signal = status.strip_prefix("signal: ")?;
    // Rust's Unix ExitStatus display may include the standard signal name.
    let (number, name) = signal.split_once(" (").unwrap_or((signal, ""));
    number.parse::<i32>().ok()?;
    let standard_signal = name.is_empty()
        || name.strip_suffix(')').is_some_and(|name| {
            name.starts_with("SIG")
                && name.len() <= 16
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        });
    standard_signal.then_some(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_lifecycle_reason_but_never_persists_error_payloads() {
        assert_eq!(
            error_code(Some(
                "Redirector bridge stopped unexpectedly: SocksCap module host pid 123 exited"
            )),
            Some("module_host_exited")
        );
        assert_eq!(
            error_code(Some("Redirector bridge event channel closed")),
            Some("event_channel_closed")
        );
        assert_eq!(
            error_code(Some("private-target.example secret")),
            Some("unclassified")
        );
        assert_eq!(error_code(None), None);
        assert_eq!(
            safe_exit_status(Some("exit status: 0")),
            Some("exit status: 0")
        );
        assert_eq!(
            safe_exit_status(Some("signal: 15 (SIGTERM)")),
            Some("signal: 15 (SIGTERM)")
        );
        assert_eq!(safe_exit_status(Some("exit status: user/file")), None);
    }

    #[test]
    fn records_correlatable_processes_and_separate_failure_categories() {
        let snapshot = RedirectorTelemetrySnapshot {
            session_id: "3156104d-907f-43d1-94b3-9a3e79771ee4".into(),
            scope_hash: "private-scope-identifier".into(),
            bridge_pid: 6746,
            provider_pid: 6748,
            module_host_pid: 6745,
            bridge_healthy: false,
            started_at: 100,
            last_heartbeat_at: Some(120),
            last_error: Some("SocksCap module host pid 6745 exited".into()),
            first_error: Some("SocksCap module host pid 6745 exited".into()),
            cleanup_error: Some("Broken pipe: private.example/path".into()),
            bridge_stop_reason: Some("SocksCap module host pid 6745 exited".into()),
            bridge_exit_status: Some("exit status: 0".into()),
            inert_cleanup_confirmed: false,
            file_descriptor_limit: 4096,
            flow_capacity: 512,
        };
        let data = record_data("failed", &snapshot);
        assert_eq!(data["event"], "failed");
        assert_eq!(data["moduleHostPid"], 6745);
        assert_eq!(data["bridgePid"], 6746);
        assert_eq!(data["providerPid"], 6748);
        assert_eq!(data["lastHeartbeatAt"], 120);
        assert_eq!(data["firstErrorCode"], "module_host_exited");
        assert_eq!(data["cleanupErrorCode"], "broken_pipe");
        assert_eq!(data["bridgeStopReasonCode"], "module_host_exited");
        assert_eq!(data["inertCleanupConfirmed"], false);
        assert_eq!(data["bridgeExitStatus"], "exit status: 0");
        let encoded = serde_json::to_string(&data).unwrap();
        assert!(!encoded.contains("private"));
    }
}
