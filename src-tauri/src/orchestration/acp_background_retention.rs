//! An opted-in replacement may observe a retained ACP background. A count,
//! an old replay or the exit of a local process is never evidence that a
//! remote logical entity survived or completed. Keep identities in RAM.
use super::{Entities, Key, Kind, Phase, Result, Value, invalid};
use crate::orchestration::adapters::AcpActivity;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[path = "acp_background_history.rs"]
mod history;
#[path = "acp_retained_proof.rs"]
mod proof;
#[path = "acp_background_tree.rs"]
mod tree;

type Members = BTreeMap<String, Kind>;
const MAX_ACTIVE: usize = 32;
const MAX_OBSERVED: usize = 256;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::orchestration::acp_actor) struct Retained {
    session: String,
    archive: Option<history::Proof>,
    tree: Option<tree::Shape>,
    members: Members,
    messages: BTreeMap<String, [u8; 32]>,
    pub(in crate::orchestration::acp_actor) activity: AcpActivity,
}

impl Retained {
    pub(in crate::orchestration::acp_actor) fn belongs_to(&self, session: &str) -> bool {
        self.session == session
    }

    pub(in crate::orchestration::acp_actor) fn matches_turn(&self, message: &str) -> bool {
        let mark: [u8; 32] = Sha256::digest(message.as_bytes()).into();
        self.archive.as_ref().is_none_or(|proof| proof.turn == mark)
            && self.tree.as_ref().is_none_or(|proof| proof.turn == mark)
    }

    pub(in crate::orchestration::acp_actor) fn tree_summary(
        &self,
    ) -> Option<crate::orchestration::acp_activity::AcpTreeSummary> {
        self.tree.as_ref().map(|proof| proof.summary)
    }

    pub(in crate::orchestration::acp_actor) fn tree_history_enabled(&self) -> bool {
        self.tree.as_ref().is_some_and(|tree| tree.mixed)
    }

    pub(in crate::orchestration::acp_actor) fn prior_activity(&self) -> Vec<AcpActivity> {
        if let Some(tree) = &self.tree {
            return tree.prior();
        }
        self.archive
            .as_ref()
            .map(|proof| proof.prior.clone())
            .unwrap_or_default()
    }
}

fn identity(raw: &str) -> Result<&str> {
    if raw.is_empty() || raw.len() > 256 || raw != raw.trim() || raw.chars().any(char::is_control) {
        return Err(invalid());
    }
    Ok(raw)
}

fn key(root: &str, kind: Kind, row: &Value) -> Result<String> {
    let id = identity(super::id(&row[kind.field()])?)?;
    if id == root
        || [Kind::Child, Kind::Tool, Kind::Terminal]
            .into_iter()
            .any(|other| other != kind && row.get(other.field()).is_some())
    {
        return Err(invalid());
    }
    Ok(id.into())
}

fn roster(root: &str, data: &Value) -> Result<Members> {
    let rows = data
        .as_array()
        .filter(|v| v.len() <= MAX_ACTIVE)
        .ok_or_else(invalid)?;
    let mut keys = Members::new();
    for row in rows {
        let kind = match row["type"].as_str() {
            Some("terminal") => Kind::Terminal,
            Some("tool_call") => Kind::Tool,
            Some("subagent") => Kind::Child,
            _ => return Err(invalid()),
        };
        if keys.insert(key(root, kind, row)?, kind).is_some() {
            return Err(invalid());
        }
    }
    Ok(keys)
}

struct Fact {
    kind: Kind,
    outcome: Option<history::End>,
    active: bool,
    child_live: bool,
    ended: bool,
    child_ended: bool,
    child_replayed: bool,
    child_reason: Option<String>,
    message: Option<[u8; 32]>,
}

impl Fact {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            outcome: None,
            active: false,
            child_live: false,
            ended: false,
            child_ended: false,
            child_replayed: false,
            child_reason: None,
            message: None,
        }
    }

    fn positive(&self, replacing: bool) -> bool {
        self.active
            && !self.ended
            && (self.kind != Kind::Child
                || (self.child_live && !self.child_ended && (!replacing || self.child_replayed)))
    }

    fn finished(&self) -> bool {
        self.ended && (self.kind != Kind::Child || self.child_ended)
    }

    // A child requires both its own live session report and the parent's
    // mirror. Only a direct foreground with no further descendants qualifies.
    fn child(&mut self, state: &Value, own: bool, attached: bool) -> Result<()> {
        if self.kind != Kind::Child || !state["background"].as_array().is_some_and(Vec::is_empty) {
            return Err(invalid());
        }
        let stopping = self.ended || self.child_ended;
        let (live, ended) = if own {
            (&mut self.child_live, &mut self.child_ended)
        } else {
            (&mut self.active, &mut self.ended)
        };
        match state["state"].as_str() {
            Some("running") if !stopping && state["stopReason"].is_null() => *live = true,
            Some("idle")
                if attached
                    && *live
                    && matches!(state["stopReason"].as_str(), Some("end_turn" | "cancelled")) =>
            {
                let reason = state["stopReason"].as_str().ok_or_else(invalid)?;
                if *ended
                    || self
                        .child_reason
                        .as_deref()
                        .is_some_and(|old| old != reason)
                {
                    return Err(invalid());
                }
                self.child_reason = Some(reason.into());
                *ended = true;
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }

    fn observe(&mut self, update: &Value, attached: bool) -> Result<()> {
        if self.ended {
            return Err(invalid());
        }
        match self.kind {
            Kind::Terminal => {
                if let Some(status) = update.get("exitStatus").filter(|s| !s.is_null()) {
                    if !attached || !self.active {
                        return Err(invalid());
                    }
                    self.outcome = Some(history::End::terminal(status)?);
                    self.ended = true;
                } else {
                    self.active = true;
                }
            }
            Kind::Tool => {
                if let Some(status) = update.get("status") {
                    match status.as_str() {
                        Some("in_progress") => self.active = true,
                        Some("pending" | "paused") if !attached => self.active = false,
                        Some(status @ ("completed" | "failed" | "cancelled"))
                            if attached && self.active =>
                        {
                            self.outcome = Some(history::End::Tool(status.into()));
                            self.ended = true
                        }
                        _ => return Err(invalid()),
                    }
                }
            }
            Kind::Child => {
                if let Some(state) = update.get("state") {
                    self.child(state, false, attached)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Tracker {
    tree: Option<tree::Tree>,
    archive: Option<history::Archive>,
    facts: BTreeMap<String, Fact>,
    listed: Members,
    expected: Option<Retained>,
    rejected: bool,
    attached: bool,
    released: bool,
    root_replayed: bool,
}

impl Tracker {
    fn protecting(&self) -> bool {
        self.expected.is_some() && !self.released
    }

    pub(super) fn observe(
        &mut self,
        root: &str,
        session: &str,
        update: &Value,
        history: bool,
    ) -> Result<()> {
        if self.released {
            if let Some(shape) = self.expected.as_ref().and_then(|v| v.tree.as_ref()) {
                shape.refuse_reuse(session, update)?;
            }
            if let Some(expected) = &self.expected
                && let Some(proof) = &expected.archive
            {
                proof.refuse_reuse(&expected.members, session, update)?;
            }
            return Ok(());
        }
        if self.rejected || self.record(root, session, update, history).is_err() {
            self.rejected = true;
            // The original transport continues under the ordinary rules.
            // Only the optional recovery path is unavailable.
            if self.protecting() {
                return Err(invalid());
            }
        }
        Ok(())
    }

    fn record(&mut self, root: &str, session: &str, update: &Value, history: bool) -> Result<()> {
        if self
            .expected
            .as_ref()
            .is_some_and(|original| !original.belongs_to(root))
        {
            return Err(invalid());
        }
        if let Some(tree) = &mut self.tree {
            self.released = tree.record(
                root,
                session,
                update,
                history,
                self.expected.as_ref(),
                self.attached,
            )?;
            return Ok(());
        }
        let name = update["sessionUpdate"].as_str().ok_or_else(invalid)?;
        if let Some(archive) = &mut self.archive
            && archive.intercept(
                self.expected.as_ref().and_then(|v| v.archive.as_ref()),
                root,
                session,
                update,
                history,
                self.root_replayed,
            )?
        {
            return Ok(());
        }
        if session != root {
            let fact = self.facts.get_mut(session).ok_or_else(invalid)?;
            if fact.kind != Kind::Child {
                return Err(invalid());
            }
            if matches!(name, "user_message" | "user_message_chunk") {
                // A reused session ID is not enough. Accept a single observed
                // child turn, and require that precise identity during replay.
                let raw = identity(super::id(&update["messageId"])?)?;
                let id: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
                if fact.child_live
                    || fact.child_ended
                    || fact.ended
                    || fact
                        .message
                        .is_some_and(|old| old != id || name != "user_message_chunk")
                    || self.expected.as_ref().is_some_and(|original| {
                        !history || original.messages.get(session) != Some(&id)
                    })
                {
                    return Err(invalid());
                }
                fact.message = Some(id);
                return Ok(());
            }
            if name == "replay_complete" && history && self.root_replayed && !fact.child_replayed {
                if fact.message.is_none() {
                    return Err(invalid());
                }
                fact.child_replayed = true;
                return Ok(());
            }
            if name == "state_update" {
                if history || self.expected.is_some() && !fact.child_replayed {
                    return Err(invalid());
                }
                let close = self.attached
                    || self.expected.is_none()
                        && self
                            .archive
                            .as_ref()
                            .is_some_and(|a| a.permits_end(session, &self.listed));
                fact.child(update, true, close)?;
            } else if matches!(
                name,
                "terminal_update" | "tool_call_update" | "subagent_update" | "replay_complete"
            ) {
                return Err(invalid());
            }
            return Ok(());
        }

        let kind = match name {
            "user_message" | "user_message_chunk" if self.expected.is_some() && !history => {
                return Err(invalid());
            }
            "terminal_update" => Kind::Terminal,
            "tool_call_update" => Kind::Tool,
            "subagent_update" => Kind::Child,
            "replay_complete" => {
                if !history || self.root_replayed {
                    return Err(invalid());
                }
                self.root_replayed = true;
                return Ok(());
            }
            "state_update" if !history => return self.snapshot(root, update),
            _ => return Ok(()),
        };
        let native = key(root, kind, update)?;
        if let Some(expected) = &self.expected {
            if expected.members.get(&native) != Some(&kind)
                || self.attached && !self.listed.contains_key(&native)
            {
                return Err(invalid());
            }
        }
        if self.facts.len() >= MAX_OBSERVED && !self.facts.contains_key(&native) {
            return Err(invalid());
        }
        let close = self.attached
            || self.expected.is_none()
                && self
                    .archive
                    .as_ref()
                    .is_some_and(|a| a.permits_end(&native, &self.listed));
        let fact = self.facts.entry(native).or_insert_with(|| Fact::new(kind));
        if fact.kind != kind {
            return Err(invalid());
        }
        if history {
            // A history frame cannot grant live authority. A completed
            // historical object cannot subsequently identify active work.
            if !update["exitStatus"].is_null()
                || matches!(
                    update["status"].as_str(),
                    Some("completed" | "failed" | "cancelled")
                )
                || update["state"]["state"] == "idle"
            {
                return Err(invalid());
            }
            return Ok(());
        }
        fact.observe(update, close)
    }

    fn snapshot(&mut self, root: &str, update: &Value) -> Result<()> {
        let next = roster(root, &update["background"])?;
        if let Some(original) = &self.expected {
            if update["state"] != "idle" || !self.root_replayed {
                return Err(invalid());
            }
            if !self.attached {
                if update["stopReason"] != "end_turn" || next != original.members {
                    return Err(invalid());
                }
            } else {
                if !update["stopReason"].is_null() && update["stopReason"] != "end_turn" {
                    return Err(invalid());
                }
                if next
                    .iter()
                    .any(|(id, kind)| self.listed.get(id) != Some(kind))
                    || self.listed.keys().any(|id| {
                        !next.contains_key(id) && !self.facts.get(id).is_some_and(Fact::finished)
                    })
                {
                    return Err(invalid());
                }
                self.released = next.is_empty();
            }
        }
        if self.expected.is_none()
            && let Some(archive) = &mut self.archive
        {
            archive.replace(update, &self.listed, &next, &self.facts)?;
        }
        self.listed = next;
        Ok(())
    }
}
