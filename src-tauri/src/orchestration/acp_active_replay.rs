//! Reconnect only to a retained, already inserted user message. An idle
//! snapshot is not a receipt for the ending that the old connection missed.
use super::{Foreground, OrchestrationError, State, Turn, Value, invalid, nonempty};

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Default)]
pub(super) enum Replay {
    #[default]
    Ordinary,
    Disconnected(String),
    Waiting {
        message: String,
        seen: bool,
        snapshot: bool,
    },
    Attached,
}

fn identity(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= 1024 && raw.trim() == raw && !raw.chars().any(char::is_control)
}

impl State {
    pub(in crate::orchestration::acp_actor) fn retain_running(&mut self) {
        if !matches!(self.recovery, Replay::Ordinary) {
            return;
        }
        if let Ok(turn) = self.running_turn()
            && !turn.interrupt.attempted()
            && let Some(id) = turn.inserted.as_deref()
            && identity(id)
        {
            self.recovery = Replay::Disconnected(id.into());
        }
    }

    pub(in crate::orchestration::acp_actor) fn lost_message(&self) -> Option<String> {
        match &self.recovery {
            Replay::Disconnected(id) if self.failed => Some(id.clone()),
            _ => None,
        }
    }

    pub(in crate::orchestration::acp_actor) fn expect_message(&mut self, id: &str) -> Result<()> {
        if !identity(id)
            || self.failed
            || self.turn.is_some()
            || self.opening.is_some()
            || self.closing.is_some()
            || self.closed
            || !matches!(self.recovery, Replay::Ordinary)
        {
            return Err(invalid());
        }
        self.recovery = Replay::Waiting {
            message: id.into(),
            seen: false,
            snapshot: false,
        };
        Ok(())
    }

    pub(in crate::orchestration::acp_actor) fn attached(&self) -> bool {
        matches!(self.recovery, Replay::Attached)
            && !self.failed
            && !self.closed
            && self.closing.is_none()
    }

    pub(super) fn validate_open(&self, method: &str, params: &Value) -> Result<()> {
        if matches!(self.recovery, Replay::Waiting { .. })
            && (method != "session/resume"
                || params["replayFrom"]["type"] != "start"
                || !params["mcpServers"].as_array().is_some_and(Vec::is_empty))
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn complete_recovery(&mut self) -> Result<()> {
        let Replay::Waiting {
            message,
            seen,
            snapshot,
        } = &self.recovery
        else {
            return Ok(());
        };
        if !seen
            || !snapshot
            || self.foreground != Foreground::Running
            || !self.background.quiet()
            || self.turn.is_some()
        {
            self.failed = true;
            return Err(invalid());
        }
        self.turn = Some(Turn {
            inserted: Some(message.clone()),
            observed: Some(message.clone()),
            started: true,
            ..Default::default()
        });
        self.recovery = Replay::Attached;
        Ok(())
    }
}

impl Replay {
    pub(super) fn observe(&mut self, history: bool, kind: &str, update: &Value) -> Result<()> {
        let Self::Waiting {
            message,
            seen,
            snapshot,
        } = self
        else {
            return Ok(());
        };
        match kind {
            "user_message" | "user_message_chunk" => {
                let id = nonempty(&update["messageId"])
                    .filter(|id| identity(id))
                    .ok_or_else(invalid)?;
                // Earlier messages can be unrelated. A different subsequent
                // user message makes attribution of current activity ambiguous.
                if !history || (*seen && id != message.as_str()) {
                    return Err(invalid());
                }
                *seen = id == message.as_str();
            }
            "replay_complete" if !history || !*seen => return Err(invalid()),
            "state_update" => {
                if history
                    || !*seen
                    || *snapshot
                    || update["state"] != "running"
                    || !update["background"].as_array().is_some_and(Vec::is_empty)
                    || update.get("stopReason").is_some_and(|v| !v.is_null())
                {
                    return Err(invalid());
                }
                *snapshot = true;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "acp_active_replay_tests.rs"]
mod tests;
