//! A tree proof starts with one active turn per session. Parent mirrors
//! and child reports must agree. An old message or list never grants a
//! live capability. Keep every provider identifier in this actor only.
use super::*;
use crate::orchestration::acp_activity::AcpTreeSummary;
type Mark = [u8; 32];
const MAX_LEVELS: usize = 4;

#[path = "acp_background_tree_view.rs"]
mod view;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) turn: Mark,
    links: BTreeMap<String, Key>,
    pub(super) summary: AcpTreeSummary,
}

impl Shape {
    pub(super) fn refuse_reuse(&self, session: &str, update: &Value) -> Result<()> {
        let reserved = |id: &str| self.links.contains_key(id);
        let reused = |row: &Value| {
            [Kind::Child, Kind::Tool, Kind::Terminal]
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

    fn list(&self, owner: &str) -> Members {
        self.links
            .iter()
            .filter(|(_, key)| key.owner == owner)
            .map(|(id, key)| (id.clone(), key.kind))
            .collect()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Report {
    members: Members,
    stopped: Option<String>,
}

impl Report {
    fn members(root: &str, raw: &Value) -> Result<Members> {
        let members = roster(root, &raw["background"])?;
        if raw.get("status").is_some()
            || raw.get("exitStatus").is_some()
            || raw["background"].as_array().is_some_and(|rows| {
                rows.iter().any(|r| {
                    r.get("status").is_some()
                        || r.get("exitStatus").is_some()
                        || r.get("state").is_some()
                })
            })
        {
            return Err(invalid());
        }
        Ok(members)
    }

    fn read(root: &str, raw: &Value) -> Result<Self> {
        let stopped = match raw["state"].as_str() {
            Some("running") if raw["stopReason"].is_null() => None,
            Some("idle") => match raw["stopReason"].as_str() {
                Some(reason @ ("end_turn" | "cancelled")) => Some(reason.to_owned()),
                _ => return Err(invalid()),
            },
            _ => return Err(invalid()),
        };
        let members = Self::members(root, raw)?;
        Ok(Self { members, stopped })
    }
}

#[derive(Default)]
struct Node {
    historical: bool,
    live: bool,
    ended: bool,
    message: Option<Mark>,
    boundary: bool,
    parent: Option<Report>,
    direct: Option<Report>,
}

impl Node {
    fn finished(&self, kind: Kind) -> bool {
        match kind {
            Kind::Terminal | Kind::Tool => self.ended,
            Kind::Child => {
                self.direct == self.parent
                    && self
                        .direct
                        .as_ref()
                        .is_some_and(|view| view.stopped.is_some() && view.members.is_empty())
            }
        }
    }

    fn leaf(&mut self, kind: Kind, update: &Value, attached: bool) -> Result<()> {
        if self.ended || update.get("state").is_some() {
            return Err(invalid());
        }
        match kind {
            Kind::Terminal if update.get("status").is_none() => {
                if let Some(status) = update.get("exitStatus").filter(|v| !v.is_null()) {
                    if !attached
                        || !self.live
                        || status.as_object().is_some_and(|o| {
                            o.keys()
                                .any(|k| !matches!(k.as_str(), "signal" | "exitCode"))
                        })
                    {
                        return Err(invalid());
                    }
                    history::End::terminal(status)?;
                    self.ended = true;
                } else {
                    self.live = true;
                }
            }
            Kind::Tool if update.get("exitStatus").is_none() => match update["status"].as_str() {
                Some("in_progress") => self.live = true,
                Some("completed" | "failed" | "cancelled") if self.live && attached => {
                    self.ended = true
                }
                None if self.live && update.get("status").is_none() => {}
                _ => return Err(invalid()),
            },
            _ => return Err(invalid()),
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Tree {
    turn: Option<Mark>,
    root_barrier: bool,
    root_members: Members,
    links: BTreeMap<String, Key>,
    nodes: BTreeMap<String, Node>,
}

struct Context<'a> {
    root: &'a str,
    original: Option<&'a Retained>,
    attached: bool,
}

impl Context<'_> {
    fn shape(&self) -> Option<&Shape> {
        self.original.and_then(|r| r.tree.as_ref())
    }
}

impl Tree {
    fn depth<'a>(&'a self, root: &str, mut owner: &'a str) -> Result<usize> {
        let mut levels = 0;
        while owner != root {
            let key = self.links.get(owner).ok_or_else(invalid)?;
            if key.kind != Kind::Child || levels >= MAX_LEVELS {
                return Err(invalid());
            }
            owner = &key.owner;
            levels += 1;
        }
        Ok(levels)
    }

    fn ready(&self, root: &str, session: &str) -> bool {
        if session == root {
            self.root_barrier
        } else {
            self.nodes.get(session).is_some_and(|node| node.boundary)
        }
    }

    fn register(&mut self, ctx: &Context<'_>, owner: &str, kind: Kind, id: &str) -> Result<()> {
        let link = Key {
            owner: owner.to_owned(),
            kind,
            native: id.to_owned(),
        };
        if id == ctx.root
            || id == owner
            || self.depth(ctx.root, owner)? + usize::from(kind == Kind::Child) > MAX_LEVELS
            || self.links.get(id).is_some_and(|prior| prior != &link)
            || ctx
                .shape()
                .is_some_and(|shape| shape.links.get(id) != Some(&link))
            || !self.links.contains_key(id) && self.links.len() >= MAX_ACTIVE
        {
            return Err(invalid());
        }
        self.links.insert(id.to_owned(), link);
        Ok(())
    }

    fn validate_list(
        &mut self,
        ctx: &Context<'_>,
        owner: &str,
        prior: &Members,
        next: &Members,
    ) -> Result<()> {
        if ctx.attached {
            if next.iter().any(|(id, kind)| prior.get(id) != Some(kind))
                || prior.iter().any(|(id, kind)| {
                    !next.contains_key(id) && !self.nodes.get(id).is_some_and(|n| n.finished(*kind))
                })
            {
                return Err(invalid());
            }
        } else if prior.iter().any(|(id, kind)| next.get(id) != Some(kind))
            || ctx.shape().is_some_and(|shape| shape.list(owner) != *next)
        {
            return Err(invalid());
        }
        for (id, kind) in next {
            self.register(ctx, owner, *kind, id)?;
        }
        Ok(())
    }

    fn child_state(
        &mut self,
        ctx: &Context<'_>,
        session: &str,
        raw: &Value,
        direct: bool,
    ) -> Result<()> {
        let next = Report::read(ctx.root, raw)?;
        let node = self.nodes.get(session).ok_or_else(invalid)?;
        if node.finished(Kind::Child)
            || direct && node.message.is_none()
            || next.stopped.is_some() && !ctx.attached
        {
            return Err(invalid());
        }
        let (prior, other) = if direct {
            (&node.direct, &node.parent)
        } else {
            (&node.parent, &node.direct)
        };
        for witness in [prior, other].into_iter().flatten() {
            if witness.stopped.is_some() && witness.stopped != next.stopped {
                return Err(invalid());
            }
        }
        if ctx.attached && prior.is_none() {
            return Err(invalid());
        }
        let prior = prior
            .as_ref()
            .map(|v| v.members.clone())
            .unwrap_or_default();
        self.validate_list(ctx, session, &prior, &next.members)?;
        let node = self.nodes.get_mut(session).ok_or_else(invalid)?;
        if direct {
            node.direct = Some(next)
        } else {
            node.parent = Some(next)
        }
        Ok(())
    }

    fn root_state(&mut self, ctx: &Context<'_>, raw: &Value) -> Result<bool> {
        let next = Report::members(ctx.root, raw)?;
        if ctx.original.is_some() {
            if raw["state"] != "idle"
                || !self.root_barrier
                || raw["stopReason"] != "end_turn" && !(ctx.attached && raw["stopReason"].is_null())
            {
                return Err(invalid());
            }
        } else if !matches!(raw["state"].as_str(), Some("running" | "idle"))
            || raw["state"] == "idle" && !next.is_empty() && raw["stopReason"] != "end_turn"
        {
            return Err(invalid());
        }
        let prior = self.root_members.clone();
        self.validate_list(ctx, ctx.root, &prior, &next)?;
        self.root_members = next;
        Ok(ctx.attached && self.root_members.is_empty())
    }

    fn message(
        &mut self,
        ctx: &Context<'_>,
        session: &str,
        update: &Value,
        history: bool,
    ) -> Result<()> {
        if ctx.original.is_some() && !history {
            return Err(invalid());
        }
        let raw = super::super::id(&update["messageId"])?;
        let mark: Mark = Sha256::digest(raw.as_bytes()).into();
        let chunk = update["sessionUpdate"] == "user_message_chunk";
        if session == ctx.root {
            if self.turn.is_some_and(|previous| {
                previous != mark && !self.nodes.is_empty() || previous == mark && !chunk
            }) {
                return Err(invalid());
            }
            self.turn = Some(mark);
        } else {
            identity(raw)?;
            let node = self.nodes.get_mut(session).ok_or_else(invalid)?;
            if node.boundary
                || node.direct.is_some()
                || node
                    .message
                    .is_some_and(|previous| previous != mark || !chunk)
                || ctx
                    .original
                    .is_some_and(|r| r.messages.get(session) != Some(&mark))
            {
                return Err(invalid());
            }
            node.message = Some(mark);
        }
        Ok(())
    }

    pub(super) fn record(
        &mut self,
        root: &str,
        session: &str,
        update: &Value,
        history: bool,
        original: Option<&Retained>,
        attached: bool,
    ) -> Result<bool> {
        let ctx = Context {
            root,
            original,
            attached,
        };
        let name = update["sessionUpdate"].as_str().ok_or_else(invalid)?;
        if session != root {
            let link = self.links.get(session).ok_or_else(invalid)?;
            if link.kind != Kind::Child
                || !self.nodes.contains_key(session)
                || original.is_some() && !self.ready(root, &link.owner)
            {
                return Err(invalid());
            }
        }
        match name {
            "user_message" | "user_message_chunk" => {
                self.message(&ctx, session, update, history)?;
                return Ok(false);
            }
            "replay_complete" => {
                if !history || original.is_none() || self.ready(root, session) {
                    return Err(invalid());
                }
                let shape = ctx.shape().ok_or_else(invalid)?;
                if shape
                    .list(session)
                    .keys()
                    .any(|id| !self.nodes.get(id).is_some_and(|n| n.historical))
                {
                    return Err(invalid());
                }
                if session == root {
                    if self.turn != ctx.shape().map(|proof| proof.turn) {
                        return Err(invalid());
                    }
                    self.root_barrier = true;
                } else {
                    let node = self.nodes.get_mut(session).ok_or_else(invalid)?;
                    if node.message.is_none() {
                        return Err(invalid());
                    }
                    node.boundary = true;
                }
                return Ok(false);
            }
            "state_update" => {
                if history || original.is_some() && !self.ready(root, session) {
                    return Err(invalid());
                }
                if session == root {
                    return self.root_state(&ctx, update);
                }
                self.child_state(&ctx, session, update, true)?;
                return Ok(false);
            }
            _ => {}
        }
        let kind = match name {
            "terminal_update" => Kind::Terminal,
            "tool_call_update" => Kind::Tool,
            "subagent_update" => Kind::Child,
            _ => return Ok(false),
        };
        // A historical identity must be announced on its own owner's
        // stream, after that owner's original user message and before that
        // owner's barrier. Capabilities and phase must then arrive live.
        if session == root && self.turn.is_none()
            || session != root && !self.nodes.get(session).is_some_and(|n| n.message.is_some())
            || history && session == root && self.turn != ctx.shape().map(|v| v.turn)
            || kind != Kind::Tool && update.get("status").is_some()
            || kind != Kind::Child && update.get("state").is_some()
            || kind != Kind::Terminal && update.get("exitStatus").is_some()
        {
            return Err(invalid());
        }
        let id = key(root, kind, update)?;
        self.register(&ctx, session, kind, &id)?;
        let node = self.nodes.entry(id.clone()).or_default();
        if history {
            if original.is_none()
                || !update["exitStatus"].is_null()
                || matches!(
                    update["status"].as_str(),
                    Some("completed" | "cancelled" | "failed")
                )
                || update["state"]["state"] == "idle"
            {
                return Err(invalid());
            }
            if let Some(state) = update.get("state") {
                let report = Report::read(root, state)?;
                let expected = ctx.shape().ok_or_else(invalid)?.list(&id);
                if report.stopped.is_some()
                    || report
                        .members
                        .iter()
                        .any(|(id, kind)| expected.get(id) != Some(kind))
                {
                    return Err(invalid());
                }
            }
            node.historical = true;
            return Ok(false);
        }
        if original.is_some() && !node.historical {
            return Err(invalid());
        }
        if kind == Kind::Child {
            if update.get("status").is_some()
                || update.get("exitStatus").is_some()
                || node.finished(kind)
            {
                return Err(invalid());
            }
            if let Some(report) = update.get("state") {
                self.child_state(&ctx, &id, report, false)?;
            }
        } else {
            node.leaf(kind, update, attached)?;
        }
        Ok(false)
    }
}
