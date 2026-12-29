//! An opted-in replacement may observe a retained ACP background. A count,
//! an old replay or the exit of a local process is never evidence that a
//! remote logical entity survived or completed. Keep identities in RAM.
use super::{Entities, Key, Kind, Phase, Result, Value, invalid};
use crate::orchestration::adapters::AcpActivity;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

type Members = BTreeMap<String, Kind>;
const MAX_ACTIVE: usize = 32;
const MAX_OBSERVED: usize = 256;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::orchestration::acp_actor) struct Retained {
    session: String,
    members: Members,
    messages: BTreeMap<String, [u8; 32]>,
    pub(in crate::orchestration::acp_actor) activity: AcpActivity,
}

impl Retained {
    pub(in crate::orchestration::acp_actor) fn belongs_to(&self, session: &str) -> bool {
        self.session == session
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
                    if !attached
                        || !self.active
                        || !status.is_object()
                        || !(status["exitCode"]
                            .as_u64()
                            .is_some_and(|v| u32::try_from(v).is_ok())
                            && status["signal"].is_null()
                            || status["exitCode"].is_null()
                                && status["signal"]
                                    .as_str()
                                    .is_some_and(|v| identity(v).is_ok()))
                    {
                        return Err(invalid());
                    }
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
                        Some("completed" | "failed" | "cancelled") if attached && self.active => {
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
        let name = update["sessionUpdate"].as_str().ok_or_else(invalid)?;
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
                fact.child(update, true, self.attached)?;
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
        fact.observe(update, self.attached)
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
        self.listed = next;
        Ok(())
    }
}

impl Entities {
    pub(in crate::orchestration::acp_actor::v2) fn enable_background(&mut self) {
        self.tracker = Some(Tracker::default());
    }

    pub(in crate::orchestration::acp_actor::v2) fn protecting_background(&self) -> bool {
        self.tracker.as_ref().is_some_and(Tracker::protecting)
    }

    pub(in crate::orchestration::acp_actor::v2) fn foreign_session(&mut self) -> Result<()> {
        if let Some(trace) = self.tracker.as_mut() {
            trace.rejected = true;
            if trace.protecting() {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub(in crate::orchestration::acp_actor::v2) fn expect_background(
        &mut self,
        proof: Retained,
    ) -> Result<()> {
        let trace = self.tracker.as_mut().ok_or_else(invalid)?;
        if !self.root.is_empty() || trace.expected.is_some() || trace.rejected {
            return Err(invalid());
        }
        trace.expected = Some(proof);
        Ok(())
    }

    pub(in crate::orchestration::acp_actor::v2) fn background_proof(
        &self,
        activity: AcpActivity,
    ) -> Result<Retained> {
        let trace = self.tracker.as_ref().ok_or_else(invalid)?;
        let root = identity(&self.root)?;
        let set = &trace.listed;
        if trace.rejected
            || trace.released
            || set.is_empty()
            || set.len() > MAX_ACTIVE
            || self.listed != set.len()
            || self.items.len() != set.len()
            || self.parents.len() != activity.subagents as usize
            || !self.lists.get(root).is_some_and(|v| v.len() == set.len())
            || trace.facts.len() != set.len()
        {
            return Err(invalid());
        }
        let mut actual = AcpActivity {
            reported: true,
            ..Default::default()
        };
        let mut messages = BTreeMap::new();
        for (native, kind) in set {
            let key = Key {
                owner: root.into(),
                native: native.clone(),
                kind: *kind,
            };
            let item = self.items.get(&key).ok_or_else(invalid)?;
            let fact = trace.facts.get(native).ok_or_else(invalid)?;
            if item.phase != Phase::Running
                || !item.cancel
                || item.attempted
                || fact.kind != *kind
                || !fact.positive(self.resume)
                || !self.lists[root].contains(&key)
            {
                return Err(invalid());
            }
            match kind {
                Kind::Terminal => actual.terminals += 1,
                Kind::Tool => actual.tool_calls += 1,
                Kind::Child => {
                    if self.parents.get(native) != Some(&key)
                        || !self.lists.get(native).is_some_and(Vec::is_empty)
                        || self.resume && !self.replayed.contains(native)
                    {
                        return Err(invalid());
                    }
                    actual.subagents += 1;
                    messages.insert(native.clone(), fact.message.ok_or_else(invalid)?);
                }
            }
        }
        if activity != actual {
            return Err(invalid());
        }
        Ok(Retained {
            session: root.into(),
            members: set.clone(),
            messages,
            activity,
        })
    }

    pub(in crate::orchestration::acp_actor::v2) fn confirm_background(
        &mut self,
        activity: AcpActivity,
    ) -> Result<()> {
        let current = self.background_proof(activity)?;
        let trace = self.tracker.as_mut().ok_or_else(invalid)?;
        if trace.attached || trace.expected.as_ref() != Some(&current) {
            return Err(invalid());
        }
        trace.attached = true;
        Ok(())
    }
}
