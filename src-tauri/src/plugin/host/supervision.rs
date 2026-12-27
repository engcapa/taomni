//! Nonblocking supervision, restart budget and confirmed retirement.

use super::*;

impl HostProcess {
    /// Drain ready messages, detect exit/liveness failures and send an active
    /// heartbeat. This never waits on a pipe or a response and may run from a
    /// registry monitor using try_lock, including while no command is active.
    pub fn tick(&mut self) -> HostTick {
        match self.supervisor.state() {
            HostState::Stopped | HostState::Stopping => return HostTick::Stopped,
            HostState::RestartExhausted => return HostTick::RestartExhausted,
            _ => {}
        }
        if let Some((due, attempt)) = self.restart_due {
            let after = due.saturating_duration_since(Instant::now());
            return if after.is_zero() {
                HostTick::RestartReady { attempt }
            } else {
                HostTick::RestartScheduled { attempt, after }
            };
        }
        match self.transport.as_mut().map(Transport::exit_status) {
            None => return self.schedule_restart(HostFailureReason::TransportMissing),
            Some(Err(_)) => return self.schedule_restart(HostFailureReason::ProcessWaitFailed),
            Some(Ok(Some(status))) => {
                #[cfg(unix)]
                use std::os::unix::process::ExitStatusExt;
                return self.schedule_restart(HostFailureReason::ProcessExited {
                    code: status.code(),
                    #[cfg(unix)]
                    signal: status.signal(),
                    #[cfg(not(unix))]
                    signal: None,
                });
            }
            Some(Ok(None)) => {}
        }
        // Bound work per tick even if a host floods stdout.
        for _ in 0..128 {
            match self.pump_one(None, None) {
                Ok(PumpOutcome::Idle) => break,
                Ok(PumpOutcome::Handled) => {}
                Ok(PumpOutcome::Response(_)) => {
                    return self.schedule_restart(HostFailureReason::UnexpectedResponse);
                }
                Err(error) => return self.schedule_restart(error.failure_reason()),
            }
        }
        let now_ms = self.elapsed_ms();
        for event in self.supervisor.poll(now_ms) {
            if let SupervisorEvent::HeartbeatTimeout { elapsed_ms } = event {
                return self.schedule_restart(HostFailureReason::HeartbeatTimeout { elapsed_ms });
            }
        }
        if let Err(error) = self.send_heartbeat() {
            return self.schedule_restart(error.failure_reason());
        }
        HostTick::Healthy
    }

    /// Spawn after the scheduled backoff. The same supervisor owns the budget
    /// across replacements; failed handshakes consume the next attempt too.
    /// In-flight requests are failed, never replayed against a new process.
    pub fn restart(&mut self) -> Result<(), HostProcessError> {
        if !matches!(self.tick(), HostTick::RestartReady { .. }) {
            return Err(HostProcessError::Rpc {
                code: ErrorCode::InvalidState.as_i32(),
                message: "plugin restart is not due".into(),
            });
        }
        self.confirm_retired(Instant::now() + Duration::from_secs(5))?;
        self.restart_due.take();
        self.supervisor.mark_restarted(self.elapsed_ms());
        if let Err(error) = self.spawn_and_activate() {
            self.schedule_restart(error.failure_reason());
            return Err(error);
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        self.discard_services();
        self.supervisor.stop();
        self.restart_due.take();
        self.transport.take();
        self.retired_transports.clear();
    }

    pub fn stop_confirmed(&mut self, deadline: Instant) -> Result<(), HostProcessError> {
        self.discard_services();
        self.supervisor.stop();
        self.restart_due.take();
        self.confirm_retired(deadline)?;
        if let Some(transport) = self.transport.as_mut() {
            transport.terminate_confirmed(deadline)?;
        }
        self.transport.take();
        Ok(())
    }

    pub(super) fn confirm_retired(&mut self, deadline: Instant) -> Result<(), HostProcessError> {
        for transport in &mut self.retired_transports {
            transport.terminate_confirmed(deadline)?;
        }
        self.retired_transports.clear();
        Ok(())
    }

    pub(crate) fn stop_invalid_runtime(
        &mut self,
        deadline: Instant,
        reason: HostFailureReason,
    ) -> Result<(), HostProcessError> {
        let failure =
            (self.supervisor.state() != HostState::Stopped).then(|| self.failure_event(reason));
        let result = self.stop_confirmed(deadline);
        if let Some(failure) = failure {
            self.record_failure(failure);
        }
        result
    }

    pub(super) fn schedule_restart(&mut self, reason: HostFailureReason) -> HostTick {
        let already_retired =
            self.restart_due.is_some() || self.supervisor.state() == HostState::RestartExhausted;
        let failure = (!already_retired).then(|| self.failure_event(reason));
        self.discard_services();
        if let Some(mut transport) = self.transport.take() {
            transport.begin_termination();
            self.retired_transports.push(transport);
        }
        // Revoke service authority and begin process containment before any
        // diagnostic sink can perform file I/O.
        if let Some(failure) = failure {
            self.record_failure(failure);
        }
        if already_retired {
            return self.tick();
        }
        let now_ms = self.elapsed_ms();
        match self.supervisor.host_exited(now_ms) {
            RestartAction::Restart { attempt, after } => {
                self.restart_due = Some((Instant::now() + after, attempt));
                HostTick::RestartScheduled { attempt, after }
            }
            RestartAction::Exhausted => HostTick::RestartExhausted,
        }
    }
}
