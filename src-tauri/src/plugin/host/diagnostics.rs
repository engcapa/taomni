//! Redacted host retirement evidence. The desktop registry provides the
//! profile-local persistence sink; host-gates can exercise the same adapter
//! without desktop logging dependencies or writing into a signed package.

use super::{HostProcess, HostProcessError, HostState};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) type FailureSink = Box<dyn Fn(&HostFailure) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFailure {
    pub timestamp_ms: u64,
    pub plugin_id: String,
    pub slug: String,
    pub pid: Option<u32>,
    pub state: HostState,
    pub reason: HostFailureReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HostFailureReason {
    TransportMissing,
    ProcessExited {
        code: Option<i32>,
        signal: Option<i32>,
    },
    ProcessWaitFailed,
    ControlChannelClosed,
    ControlChannelIo,
    ControlQueueFull,
    InvalidFrame,
    UnexpectedResponse,
    HeartbeatTimeout {
        elapsed_ms: u64,
    },
    RequestAuthorityExpired,
    RequestTimeout,
    CancellationNotAcknowledged,
    RpcRejection,
    HandshakeRejected,
    SpawnFailed,
    SnapshotAborted,
    StaleRuntime,
    UntrustedPackage,
}

impl HostProcessError {
    /// Do not serialize raw RPC errors, invalid frames, tokens, or paths.
    pub(super) fn failure_reason(&self) -> HostFailureReason {
        match self {
            Self::Spawn(_) | Self::NoExec(_) => HostFailureReason::SpawnFailed,
            Self::Io(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                HostFailureReason::ControlQueueFull
            }
            Self::Io(_) => HostFailureReason::ControlChannelIo,
            Self::Frame(_) => HostFailureReason::InvalidFrame,
            Self::Rpc { .. } => HostFailureReason::RpcRejection,
            Self::Handshake(_) => HostFailureReason::HandshakeRejected,
            Self::Timeout => HostFailureReason::RequestTimeout,
            Self::Cancelled => HostFailureReason::CancellationNotAcknowledged,
            Self::Crashed => HostFailureReason::ControlChannelClosed,
            Self::UnexpectedResponse => HostFailureReason::UnexpectedResponse,
        }
    }
}

impl HostProcess {
    pub fn set_failure_sink(&mut self, sink: impl Fn(&HostFailure) + Send + Sync + 'static) {
        self.failure_sink = Some(Box::new(sink));
    }

    pub fn last_failure(&self) -> Option<&HostFailure> {
        self.last_failure.as_ref()
    }

    pub(super) fn failure_event(&self, reason: HostFailureReason) -> HostFailure {
        HostFailure {
            timestamp_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                .min(u128::from(u64::MAX)) as u64,
            plugin_id: self.launch.plugin_id.clone(),
            slug: self
                .launch
                .plugin_id
                .strip_prefix("taomni-plugin-")
                .unwrap_or(&self.launch.plugin_id)
                .to_owned(),
            pid: self.transport.as_ref().map(super::Transport::pid),
            state: self.supervisor.state(),
            reason,
        }
    }

    pub(super) fn record_failure(&mut self, failure: HostFailure) {
        if let Some(sink) = &self.failure_sink {
            sink(&failure);
        }
        // A replacement can fail before spawning; keep the last concrete
        // process retirement visible while persisting both events.
        if failure.pid.is_some()
            || self
                .last_failure
                .as_ref()
                .and_then(|last| last.pid)
                .is_none()
        {
            self.last_failure = Some(failure);
        }
    }
}
