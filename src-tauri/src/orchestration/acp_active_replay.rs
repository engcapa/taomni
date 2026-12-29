//! Reconnect only to a retained, already inserted user message. An idle
//! snapshot is not a receipt for the ending that the old connection missed.
use super::{Foreground, OrchestrationError, State, Turn, Value, invalid, nonempty};

use sha2::{Digest, Sha256};

const MAX_PRIOR: usize = 127;
type Mark = [u8; 32];

#[derive(Default)]
pub(super) struct History {
    messages: Vec<Mark>,
    incomplete: bool,
}

fn mark(id: &str) -> Mark {
    Sha256::digest(id.as_bytes()).into()
}

impl History {
    pub(super) fn complete(&mut self, prior: Option<&str>, interrupted: bool) {
        if self.incomplete {
            return;
        }
        let Some(id) = prior.filter(|v| identity(v)) else {
            self.incomplete = true;
            return;
        };
        let current = mark(id);
        if interrupted || self.messages.len() >= MAX_PRIOR || self.messages.contains(&current) {
            self.incomplete = true;
            return;
        }
        self.messages.push(current);
    }
}

#[derive(Default)]
pub(super) struct Chain {
    expected: Vec<Mark>,
    pos: usize,
}

impl Chain {
    // A resumed turn must replay the preceding acknowledged user messages,
    // in order, exactly once. A chunk can repeat only the current identity.
    fn observe(&mut self, id: &str, chunk: bool) -> Result<()> {
        if self.expected.is_empty() {
            return Ok(());
        }
        let current = mark(id);
        if chunk && self.pos > 0 && self.expected[self.pos - 1] == current {
            return Ok(());
        }
        if self.expected.get(self.pos) != Some(&current) {
            return Err(invalid());
        }
        self.pos += 1;
        Ok(())
    }

    fn complete(&self) -> bool {
        self.pos == self.expected.len()
    }
}

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Default)]
pub(super) enum Replay {
    #[default]
    Ordinary,
    Disconnected(String),
    Waiting {
        message: String,
        chain: Chain,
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
            chain: Chain::default(),
            seen: false,
            snapshot: false,
        };
        Ok(())
    }

    pub(in crate::orchestration::acp_actor) fn prior_messages(
        &self,
        epoch: i64,
        current: &str,
    ) -> Result<Vec<Mark>> {
        let Replay::Disconnected(message) = &self.recovery else {
            return Err(invalid());
        };
        let h = &self.history;
        if !self.failed
            || !identity(current)
            || message != current
            || h.incomplete
            || epoch != h.messages.len() as i64 + 1
            || h.messages.contains(&mark(current))
        {
            return Err(invalid());
        }
        Ok(h.messages.clone())
    }

    pub(in crate::orchestration::acp_actor) fn expect_ordered(
        &mut self,
        id: &str,
        prior: &[Mark],
    ) -> Result<()> {
        if prior.len() > MAX_PRIOR
            || prior.contains(&mark(id))
            || prior
                .iter()
                .enumerate()
                .any(|(i, v)| prior[..i].contains(v))
        {
            return Err(invalid());
        }
        self.expect_message(id)?;
        if !prior.is_empty() {
            let Replay::Waiting { chain, .. } = &mut self.recovery else {
                return Err(invalid());
            };
            chain.expected.extend_from_slice(prior);
            chain.expected.push(mark(id));
        }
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
            chain,
        } = &self.recovery
        else {
            return Ok(());
        };
        if !seen
            || !chain.complete()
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
            chain,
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
                chain.observe(id, kind == "user_message_chunk")?;
                *seen = id == message.as_str();
            }
            "replay_complete" if !history || !*seen || !chain.complete() => return Err(invalid()),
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
