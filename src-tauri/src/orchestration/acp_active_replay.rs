//! Reconnect only to a retained, already inserted user message. An idle
//! snapshot is not a receipt for the ending that the old connection missed.
use super::{Foreground, OrchestrationError, Retained, State, Turn, Value, invalid, nonempty};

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
    Disconnected(String, Option<Retained>, std::time::Instant),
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
    pub(in crate::orchestration::acp_actor) fn enable_background_resume(&mut self) {
        self.entities.enable_background();
    }

    pub(in crate::orchestration::acp_actor) fn enable_background_tree_history(&mut self) {
        self.entities.enable_background_tree_history();
    }

    pub(in crate::orchestration::acp_actor) fn enable_background_tree(&mut self) {
        self.entities.enable_background_tree();
    }

    pub(in crate::orchestration::acp_actor) fn recovered_tree(
        &self,
    ) -> Option<crate::orchestration::acp_activity::AcpTreeSummary> {
        self.entities.tree_summary()
    }

    pub(in crate::orchestration::acp_actor) fn enable_background_history(&mut self) {
        self.entities.enable_background_history();
    }

    pub(in crate::orchestration::acp_actor) fn recovered_history(
        &self,
    ) -> Option<crate::orchestration::adapters::AcpActivity> {
        self.entities.archived_activity()
    }

    pub(in crate::orchestration::acp_actor) fn protecting_background(&self) -> bool {
        self.entities.protecting_background()
    }

    fn retained_background(&self) -> Option<Retained> {
        let turn = self.turn.as_ref()?;
        if !self.reviewing()
            || !turn.running_sent
            || turn.interrupt.attempted()
            || turn.ended.as_deref() != Some("end_turn")
        {
            return None;
        }
        let message = turn.inserted.as_deref()?;
        self.entities
            .background_proof(self.background.held()?)
            .ok()
            .filter(|proof| proof.matches_turn(message))
    }

    pub(in crate::orchestration::acp_actor) fn retain_running(&mut self) {
        if !matches!(self.recovery, Replay::Ordinary) {
            return;
        }
        if let Ok(turn) = self.running_turn()
            && !turn.interrupt.attempted()
            && let Some(id) = turn.inserted.as_deref()
            && identity(id)
        {
            self.recovery = Replay::Disconnected(id.into(), None, std::time::Instant::now());
        } else if let Some(proof) = self.retained_background()
            && let Some(id) = self
                .turn
                .as_ref()
                .and_then(|t| t.inserted.as_deref())
                .filter(|id| identity(id))
        {
            self.recovery = Replay::Disconnected(id.into(), Some(proof), std::time::Instant::now());
        }
    }

    pub(in crate::orchestration::acp_actor) fn lost_at(&self) -> Option<std::time::Instant> {
        match &self.recovery {
            Replay::Disconnected(_, _, instant) if self.failed => Some(*instant),
            _ => None,
        }
    }

    pub(in crate::orchestration::acp_actor) fn lost_background(&self) -> Option<Retained> {
        match &self.recovery {
            Replay::Disconnected(_, Some(proof), _) if self.failed => Some(proof.clone()),
            _ => None,
        }
    }

    pub(in crate::orchestration::acp_actor) fn matches_replacement(
        &self,
        background: Option<&Retained>,
    ) -> bool {
        self.attached()
            && match background {
                None => !self.entities.protecting_background(),
                Some(expected) => {
                    self.entities.protecting_background()
                        && self.retained_background().as_ref() == Some(expected)
                }
            }
    }

    pub(in crate::orchestration::acp_actor) fn lost_message(&self) -> Option<String> {
        match &self.recovery {
            Replay::Disconnected(id, _, _) if self.failed => Some(id.clone()),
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
        let Replay::Disconnected(message, _, _) = &self.recovery else {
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

    pub(in crate::orchestration::acp_actor) fn expect_background(
        &mut self,
        proof: Retained,
    ) -> Result<()> {
        let Replay::Waiting { message, chain, .. } = &mut self.recovery else {
            return Err(invalid());
        };
        if !proof.matches_turn(message) {
            return Err(invalid());
        }
        if chain.expected.is_empty() {
            chain.expected.push(mark(message));
        }
        self.entities.expect_background(proof)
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
        if !seen || !chain.complete() || !snapshot || self.turn.is_some() {
            self.failed = true;
            return Err(invalid());
        }
        let held = self.entities.protecting_background();
        if held {
            if self.foreground != Foreground::Idle
                || self
                    .background
                    .current()
                    .is_none_or(|a| self.entities.confirm_background(a).is_err())
            {
                self.failed = true;
                return Err(invalid());
            }
        } else if self.foreground != Foreground::Running || !self.background.quiet() {
            self.failed = true;
            return Err(invalid());
        }
        self.turn = Some(Turn {
            running_sent: held,
            ended: held.then(|| "end_turn".to_string()),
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
    pub(super) fn observe(
        &mut self,
        history: bool,
        kind: &str,
        update: &Value,
        background: bool,
    ) -> Result<()> {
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
                    || (background
                        && (update["state"] != "idle"
                            || update["stopReason"] != "end_turn"
                            || !update["background"]
                                .as_array()
                                .is_some_and(|v| !v.is_empty())))
                    || (!background
                        && (update["state"] != "running"
                            || !update["background"].as_array().is_some_and(Vec::is_empty)
                            || update.get("stopReason").is_some_and(|v| !v.is_null())))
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

#[cfg(test)]
#[path = "acp_background_replay_tests.rs"]
mod background_tests;

#[cfg(test)]
#[path = "acp_tree_replay_tests.rs"]
mod tree_tests;
