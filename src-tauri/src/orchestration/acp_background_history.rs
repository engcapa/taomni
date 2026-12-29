//! Optional, strictly shrinking background lists within the same accepted
//! root turn. Ended identities stay in RAM and never become live controls.
use super::*;

type DigestMark = [u8; 32];

#[derive(Clone, PartialEq, Eq)]
pub(super) enum End {
    Exit(u32),
    Signal(String),
    Tool(String),
    Child { message: DigestMark, reason: String },
}

impl End {
    fn kind(&self) -> Kind {
        match self {
            Self::Exit(_) | Self::Signal(_) => Kind::Terminal,
            Self::Tool(_) => Kind::Tool,
            Self::Child { .. } => Kind::Child,
        }
    }

    pub(super) fn terminal(status: &Value) -> Result<Self> {
        if !status.is_object() {
            return Err(invalid());
        }
        if status["signal"].is_null()
            && let Some(code) = status["exitCode"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
        {
            return Ok(Self::Exit(code));
        }
        if status["exitCode"].is_null()
            && let Some(signal) = status["signal"].as_str()
        {
            return Ok(Self::Signal(identity(signal)?.into()));
        }
        Err(invalid())
    }

    fn original(fact: &Fact) -> Result<Self> {
        if !fact.finished() || !fact.active {
            return Err(invalid());
        }
        match fact.kind {
            Kind::Child if fact.child_live => Ok(Self::Child {
                message: fact.message.ok_or_else(invalid)?,
                reason: fact.child_reason.clone().ok_or_else(invalid)?,
            }),
            Kind::Terminal | Kind::Tool => fact.outcome.clone().ok_or_else(invalid),
            _ => Err(invalid()),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Proof {
    pub(super) turn: DigestMark,
    pub(super) ended: BTreeMap<String, End>,
    pub(super) prior: Vec<AcpActivity>,
}

impl Proof {
    pub(super) fn counts(&self) -> AcpActivity {
        let members = self
            .ended
            .iter()
            .map(|(id, end)| (id.clone(), end.kind()))
            .collect();
        counts(&members)
    }

    pub(super) fn matches_initial(&self, live: AcpActivity) -> bool {
        let counts = self.counts();
        self.prior.first().is_some_and(|first| {
            first.reported
                && first.other == 0
                && live.terminals.checked_add(counts.terminals) == Some(first.terminals)
                && live.tool_calls.checked_add(counts.tool_calls) == Some(first.tool_calls)
                && live.subagents.checked_add(counts.subagents) == Some(first.subagents)
        })
    }

    pub(super) fn children(&self) -> usize {
        self.ended
            .values()
            .filter(|e| e.kind() == Kind::Child)
            .count()
    }

    // No old identity may be announced again, even on a later resident turn.
    pub(super) fn refuse_reuse(
        &self,
        retained: &Members,
        session: &str,
        update: &Value,
    ) -> Result<()> {
        let reserved = |id: &str| self.ended.contains_key(id) || retained.contains_key(id);
        let reused = |row: &Value| {
            [Kind::Terminal, Kind::Tool, Kind::Child]
                .into_iter()
                .any(|kind| row[kind.field()].as_str().is_some_and(reserved))
        };
        if reserved(session)
            || reused(update)
            || update["background"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(reused))
            || update["state"]["background"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(reused))
        {
            return Err(invalid());
        }
        Ok(())
    }
}

fn counts(list: &Members) -> AcpActivity {
    let mut data = AcpActivity {
        reported: true,
        ..Default::default()
    };
    for kind in list.values() {
        match kind {
            Kind::Terminal => data.terminals += 1,
            Kind::Tool => data.tool_calls += 1,
            Kind::Child => data.subagents += 1,
        }
    }
    data
}

#[derive(Default)]
pub(super) struct Archive {
    turn: Option<DigestMark>,
    eligible: bool,
    ended: BTreeMap<String, End>,
    prior: Vec<AcpActivity>,
    replay: BTreeMap<String, Fact>,
}

impl Archive {
    pub(super) fn permits_end(&self, id: &str, current: &Members) -> bool {
        self.eligible && current.contains_key(id) && !self.ended.contains_key(id)
    }

    // Accept a removal only from a complete and previously witnessed live
    // roster. Partial reports, additions and equal-count substitutions do
    // not constitute a history of the same set.
    pub(super) fn replace(
        &mut self,
        update: &Value,
        prior: &Members,
        next: &Members,
        facts: &BTreeMap<String, Fact>,
    ) -> Result<()> {
        let idle = update["state"] == "idle"
            && (update["stopReason"] == "end_turn"
                || self.eligible && update["stopReason"].is_null());
        if prior != next && !prior.is_empty() {
            if !self.eligible
                || !idle
                || next.is_empty()
                || next.len() >= prior.len()
                || next.iter().any(|(id, k)| prior.get(id) != Some(k))
                || facts.len() != prior.len() + self.ended.len()
                || self.prior.len() >= MAX_ACTIVE - 1
            {
                return Err(invalid());
            }
            for (id, kind) in prior.iter().filter(|(id, _)| !next.contains_key(*id)) {
                let fact = facts.get(id).ok_or_else(invalid)?;
                let end = End::original(fact)?;
                if end.kind() != *kind || self.ended.insert(id.clone(), end).is_some() {
                    return Err(invalid());
                }
            }
            self.prior.push(counts(prior));
        }
        self.eligible = idle
            && !next.is_empty()
            && self.turn.is_some()
            && next.len() + self.ended.len() <= MAX_ACTIVE
            && next.iter().all(|(id, kind)| {
                !self.ended.contains_key(id)
                    && facts.get(id).is_some_and(|fact| {
                        fact.kind == *kind
                            && fact.positive(false)
                            && (*kind != Kind::Child || fact.message.is_some())
                    })
            });
        if !self.ended.is_empty() && !self.eligible {
            return Err(invalid());
        }
        Ok(())
    }

    // During recovery, only the archived subset may supply terminal
    // history. Its state is deliberately disjoint from live Entity items.
    pub(super) fn intercept(
        &mut self,
        expected: Option<&Proof>,
        root: &str,
        session: &str,
        update: &Value,
        history: bool,
        root_replayed: bool,
    ) -> Result<bool> {
        let name = update["sessionUpdate"].as_str().ok_or_else(invalid)?;
        if name == "state_update"
            && (update.get("exitStatus").is_some()
                || update.get("status").is_some()
                || update["background"].as_array().is_some_and(|rows| {
                    rows.iter().any(|entry| {
                        entry.get("exitStatus").is_some()
                            || entry.get("status").is_some()
                            || entry.get("state").is_some()
                    })
                }))
        {
            return Err(invalid());
        }
        if root == session && matches!(name, "user_message" | "user_message_chunk") {
            let raw = super::super::id(&update["messageId"])?;
            let mark: DigestMark = Sha256::digest(raw.as_bytes()).into();
            if self.turn.is_some_and(|last| last != mark)
                && (self.eligible || !self.ended.is_empty() || !self.replay.is_empty())
            {
                return Err(invalid());
            }
            self.turn = Some(mark);
            return Ok(false);
        }
        if session != root {
            if self.ended.contains_key(session) {
                return Err(invalid());
            }
            if let Some(proof) = expected
                && let Some(end) = proof.ended.get(session)
            {
                self.child(session, name, update, history, root_replayed, end)?;
                return Ok(true);
            }
            return Ok(false);
        }
        let kind = match name {
            "terminal_update" => Kind::Terminal,
            "tool_call_update" => Kind::Tool,
            "subagent_update" => Kind::Child,
            "replay_complete" => {
                if let Some(proof) = expected
                    && (self.turn != Some(proof.turn)
                        || self.replay.len() != proof.ended.len()
                        || self.replay.values().any(|item| !item.ended))
                {
                    return Err(invalid());
                }
                return Ok(false);
            }
            _ => return Ok(false),
        };
        if kind != Kind::Terminal && update.get("exitStatus").is_some()
            || kind != Kind::Tool && update.get("status").is_some()
            || kind != Kind::Child && update.get("state").is_some()
            || update["exitStatus"].as_object().is_some_and(|exit| {
                exit.keys()
                    .any(|field| !matches!(field.as_str(), "exitCode" | "signal"))
            })
        {
            return Err(invalid());
        }
        let native = key(root, kind, update)?;
        if self.ended.contains_key(&native) {
            return Err(invalid());
        }
        let Some(proof) = expected else {
            return Ok(false);
        };
        let Some(end) = proof.ended.get(&native) else {
            return Ok(false);
        };
        if !history || root_replayed || end.kind() != kind || self.turn != Some(proof.turn) {
            return Err(invalid());
        }
        let fact = self.replay.entry(native).or_insert_with(|| Fact::new(kind));
        if !fact.active {
            fact.observe(update, false)?;
            if !fact.active || fact.ended {
                return Err(invalid());
            }
        } else {
            fact.observe(update, true)?;
            let matched = match end {
                End::Child { reason, .. } => fact.child_reason.as_ref() == Some(reason),
                _ => fact.outcome.as_ref() == Some(end),
            };
            if !fact.ended || !matched {
                return Err(invalid());
            }
        }
        Ok(true)
    }

    fn child(
        &mut self,
        id: &str,
        name: &str,
        update: &Value,
        history: bool,
        root_replayed: bool,
        end: &End,
    ) -> Result<()> {
        let End::Child { message, reason } = end else {
            return Err(invalid());
        };
        let fact = self.replay.get_mut(id).ok_or_else(invalid)?;
        if fact.child_ended {
            return Err(invalid());
        }
        match name {
            "user_message" | "user_message_chunk" if history && !fact.child_replayed => {
                let raw = identity(super::super::id(&update["messageId"])?)?;
                let mark: DigestMark = Sha256::digest(raw.as_bytes()).into();
                if mark != *message || fact.message.is_some() && name != "user_message_chunk" {
                    return Err(invalid());
                }
                fact.message = Some(mark);
            }
            "replay_complete"
                if history
                    && root_replayed
                    && fact.ended
                    && !fact.child_replayed
                    && fact.message == Some(*message) =>
            {
                fact.child_replayed = true;
            }
            "state_update"
                if !history
                    && root_replayed
                    && fact.child_replayed
                    && update["state"] == "idle"
                    && update["stopReason"].as_str() == Some(reason.as_str())
                    && update["background"].as_array().is_some_and(Vec::is_empty) =>
            {
                fact.child_ended = true;
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }

    pub(super) fn proof(&self, expected: Option<&Proof>) -> Result<Option<Proof>> {
        if let Some(expected) = expected {
            if self.turn != Some(expected.turn)
                || self.replay.len() != expected.ended.len()
                || expected.ended.iter().any(|(id, end)| {
                    !self
                        .replay
                        .get(id)
                        .is_some_and(|f| f.kind == end.kind() && f.finished())
                })
            {
                return Err(invalid());
            }
            Ok(Some(expected.clone()))
        } else if self.ended.is_empty() {
            Ok(None)
        } else if self.eligible && !self.prior.is_empty() {
            Ok(Some(Proof {
                turn: self.turn.ok_or_else(invalid)?,
                ended: self.ended.clone(),
                prior: self.prior.clone(),
            }))
        } else {
            Err(invalid())
        }
    }
}

impl Entities {
    pub(super) fn check_archived(&self, proof: &Proof, trace: &Tracker) -> Result<()> {
        for (id, end) in &proof.ended {
            let key = Key {
                owner: self.root.clone(),
                native: id.clone(),
                kind: end.kind(),
            };
            if trace.listed.contains_key(id)
                || (end.kind() == Kind::Child
                    && (self.parents.get(id) != Some(&key)
                        || !self.lists.get(id).is_some_and(Vec::is_empty)
                        || self.resume && !self.replayed.contains(id)))
            {
                return Err(invalid());
            }
            if self.resume {
                if self.items.contains_key(&key) || trace.facts.contains_key(id) {
                    return Err(invalid());
                }
            } else {
                let item = self.items.get(&key).ok_or_else(invalid)?;
                if item.phase != Phase::Ended
                    || item.attempted
                    || End::original(trace.facts.get(id).ok_or_else(invalid)?)? != *end
                {
                    return Err(invalid());
                }
            }
        }
        Ok(())
    }
}
