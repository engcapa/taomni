//! Terminal events and conservative inert-scope shutdown of an active bridge.

use super::bridge::{
    BridgeSession, read_bridge_event, terminate_bridge_child_status, wait_for_bridge_exit,
    write_bridge_command,
};
use super::limits::{BRIDGE_EXIT_TIMEOUT, STOP_TIMEOUT};
use crate::sockscap::redirector::bridge_protocol::{
    BRIDGE_PROTOCOL_VERSION, BridgeCommand, BridgeEvent,
};
use tokio::io::AsyncWriteExt;

#[derive(Debug)]
pub(super) enum BridgeTerminal {
    Inert {
        reason: Option<String>,
    },
    Failed {
        reason: String,
        cleanup_error: String,
    },
}

/// Match only the current authenticated session. A zero request ID means the
/// bridge initiated its own stop, including on older protocol-v1 modules.
pub(super) fn terminal_event(
    event: &BridgeEvent,
    session: &str,
    expected_generation: u64,
    expected_stop: Option<u64>,
) -> Option<BridgeTerminal> {
    match event {
        BridgeEvent::Stopped {
            version,
            request_id,
            session_id,
            generation,
            reason,
        } if *version == BRIDGE_PROTOCOL_VERSION
            && session_id == session
            && *generation == expected_generation
            && (*request_id == 0 || expected_stop == Some(*request_id)) =>
        {
            Some(BridgeTerminal::Inert {
                reason: reason.clone().or_else(|| {
                    (*request_id == 0).then(|| "Redirector bridge stopped unexpectedly".into())
                }),
            })
        }
        BridgeEvent::Error {
            version,
            request_id,
            message,
            cleanup_error: Some(cleanup_error),
        } if *version == BRIDGE_PROTOCOL_VERSION
            && (request_id.is_none() || *request_id == expected_stop) =>
        {
            Some(BridgeTerminal::Failed {
                reason: message.clone(),
                cleanup_error: cleanup_error.clone(),
            })
        }
        _ => None,
    }
}

#[derive(Debug, Default)]
pub(super) struct BridgeCleanup {
    /// The current bridge reports completion of the inert-frame write. This is
    /// the existing stop boundary, not a Provider-level applied acknowledgment.
    pub(super) inert_cleanup_confirmed: bool,
    pub(super) bridge_stop_reason: Option<String>,
    pub(super) cleanup_error: Option<String>,
    pub(super) bridge_exit_status: Option<String>,
}

impl BridgeCleanup {
    fn record_terminal(&mut self, terminal: BridgeTerminal) {
        match terminal {
            BridgeTerminal::Inert { reason } => {
                self.inert_cleanup_confirmed = true;
                self.bridge_stop_reason = reason;
            }
            BridgeTerminal::Failed {
                reason,
                cleanup_error,
            } => {
                self.bridge_stop_reason = Some(reason);
                self.cleanup_error = Some(cleanup_error);
            }
        }
    }

    fn record_cleanup_error(&mut self, error: String) {
        if let Some(first) = &mut self.cleanup_error {
            first.push_str("; ");
            first.push_str(&error);
        } else {
            self.cleanup_error = Some(error);
        }
    }
}

pub(super) async fn stop_bridge(
    bridge: &mut BridgeSession,
    terminal: Option<BridgeTerminal>,
) -> BridgeCleanup {
    let mut report = BridgeCleanup::default();
    let terminal_received = if let Some(terminal) = terminal {
        // The bridge already sent its terminal report. A second Stop can race
        // with child exit and mask this report with a redundant pipe EOF.
        report.record_terminal(terminal);
        true
    } else {
        let request_id = bridge.next_request_id;
        bridge.next_request_id = bridge.next_request_id.saturating_add(1);
        let mut send_error = None;
        let mut bridge_error = None;
        let stopped = tokio::time::timeout(STOP_TIMEOUT, async {
            send_error = write_bridge_command(
                &mut bridge.input,
                &BridgeCommand::Stop {
                    version: BRIDGE_PROTOCOL_VERSION,
                    request_id,
                    session_id: bridge.session_id.clone(),
                    generation: bridge.generation,
                },
            )
            .await
            .err();
            // A failed Stop write can race with a terminal report already
            // buffered on stdout. Read that report before treating the scope
            // as uncertain or terminating the child.
            loop {
                let event = read_bridge_event(&mut bridge.output).await?;
                if let Some(mut terminal) = terminal_event(
                    &event,
                    &bridge.session_id,
                    bridge.generation,
                    Some(request_id),
                ) {
                    // Legacy v1 bridges can emit an Error before completing
                    // inert cleanup and then send Stopped. Do not lose the
                    // first error or mistake that terminal event for success.
                    if let BridgeTerminal::Inert { reason } = &mut terminal {
                        if bridge_error.is_some() {
                            *reason = bridge_error.take();
                        }
                    }
                    return Ok(terminal);
                }
                match event {
                    BridgeEvent::Pong {
                        version,
                        session_id,
                        generation,
                        ..
                    } if version == BRIDGE_PROTOCOL_VERSION
                        && session_id == bridge.session_id
                        && generation == bridge.generation =>
                    {
                        continue;
                    }
                    BridgeEvent::Error {
                        version, message, ..
                    } if version == BRIDGE_PROTOCOL_VERSION => {
                        bridge_error.get_or_insert(message);
                    }
                    event => return Err(format!("unexpected bridge stop event: {event:?}")),
                }
            }
        })
        .await;
        match stopped {
            Ok(Ok(terminal)) => {
                report.record_terminal(terminal);
                true
            }
            Ok(Err(error)) => {
                report.bridge_stop_reason = bridge_error;
                if let Some(error) = send_error {
                    report.record_cleanup_error(error);
                }
                report.record_cleanup_error(error);
                false
            }
            Err(_) => {
                report.bridge_stop_reason = bridge_error;
                if let Some(error) = send_error {
                    report.record_cleanup_error(error);
                }
                report.record_cleanup_error(
                    "timed out waiting for Redirector bridge inert stop".into(),
                );
                false
            }
        }
    };

    let exit = if terminal_received {
        wait_for_bridge_exit(&mut bridge.child, BRIDGE_EXIT_TIMEOUT).await
    } else {
        // A failed exchange leaves the scope uncertain. Close the management
        // pipe and give the signed bridge a chance to run its own inert cleanup.
        // Keep the close, Stop exchange and SIGTERM grace within the capture
        // task's outer shutdown deadline, even with a wedged child pipe.
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            bridge.input.shutdown(),
        )
        .await;
        terminate_bridge_child_status(&mut bridge.child).await
    };
    match exit {
        Ok(status) => report.bridge_exit_status = Some(status),
        Err(error) => report.record_cleanup_error(error),
    }
    if !report.inert_cleanup_confirmed && report.cleanup_error.is_none() {
        report.record_cleanup_error("Redirector bridge inert cleanup was not confirmed".into());
    }
    report
}
