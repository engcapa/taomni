//! A tree proof starts with one active turn per session. Parent mirrors
//! and child reports must agree. An old message or list never grants a
//! live capability. Keep every provider identifier in this actor only.
use super::*;
use crate::orchestration::acp_activity::AcpTreeSummary;
type Mark = [u8; 32];
const MAX_LEVELS: usize = 4;

#[path = "acp_tree_archive.rs"]
mod archive;
#[path = "acp_tree_stream.rs"]
mod stream;
#[path = "acp_background_tree_view.rs"]
mod view;
use archive::Closed;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) turn: Mark,
    pub(super) mixed: bool,
    closed: Option<Closed>,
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

    pub(super) fn prior(&self) -> Vec<AcpActivity> {
        self.closed
            .as_ref()
            .map(|v| v.prior.clone())
            .unwrap_or_default()
    }

    fn list(&self, owner: &str) -> Members {
        let mut live = self.all(owner);
        if let Some(closed) = &self.closed {
            live.retain(|id, _| !closed.ended.contains_key(id));
        }
        live
    }

    fn all(&self, owner: &str) -> Members {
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
    outcome: Option<history::End>,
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
                    self.outcome = Some(history::End::terminal(status)?);
                    self.ended = true;
                } else {
                    self.live = true;
                }
            }
            Kind::Tool if update.get("exitStatus").is_none() => match update["status"].as_str() {
                Some("in_progress") => self.live = true,
                Some(status @ ("completed" | "failed" | "cancelled")) if self.live && attached => {
                    self.outcome = Some(history::End::Tool(status.into()));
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
    mixed: bool,
    sealed: bool,
    root_idle: bool,
    prior: Vec<AcpActivity>,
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
    pub(super) fn with_history() -> Self {
        Self {
            mixed: true,
            ..Self::default()
        }
    }
    pub(super) fn with_closed(&self) -> bool {
        self.mixed
    }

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
            || self.sealed && !self.links.contains_key(id)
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
        if ctx.attached || self.sealed {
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
            || next.stopped.is_some() && !ctx.attached && !self.sealed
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
        if self.sealed
            && prior
                .as_ref()
                .is_some_and(|report| report.stopped.is_some() && report.members.is_empty())
        {
            return Err(invalid());
        }
        if (ctx.attached || self.sealed) && prior.is_none() {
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
        } else if self.sealed {
            if raw["state"] != "idle"
                || !raw["stopReason"].is_null() && raw["stopReason"] != "end_turn"
                || next.is_empty()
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
        if self.sealed && next != prior {
            if self.prior.len() >= MAX_ACTIVE - 1 {
                return Err(invalid());
            }
            self.prior.push(archive::activity(&prior));
        }
        self.root_idle =
            raw["state"] == "idle" && raw["stopReason"] == "end_turn" && !next.is_empty();
        self.root_members = next;
        Ok(ctx.attached && self.root_members.is_empty())
    }
}
