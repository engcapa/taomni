//! Completed items are replay obligations, never cancellable entities.
//! Their native IDs, messages and exact outcomes remain actor-local.
use super::*;
use crate::orchestration::acp_activity::AcpTreeArchive;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Closed {
    pub(super) ended: BTreeMap<String, history::End>,
    pub(super) prior: Vec<AcpActivity>,
}

fn add(counts: &mut AcpActivity, kind: Kind) {
    counts.reported = true;
    match kind {
        Kind::Tool => counts.tool_calls += 1,
        Kind::Terminal => counts.terminals += 1,
        Kind::Child => counts.subagents += 1,
    }
}

pub(super) fn activity(members: &Members) -> AcpActivity {
    let mut data = AcpActivity::default();
    for kind in members.values() {
        add(&mut data, *kind);
    }
    data
}

fn completion(root: &str, session: &str, update: &Value) -> bool {
    match update["sessionUpdate"].as_str() {
        Some("terminal_update") => !update["exitStatus"].is_null(),
        Some("tool_call_update") => matches!(
            update["status"].as_str(),
            Some("completed" | "failed" | "cancelled")
        ),
        Some("subagent_update") => update["state"]["state"] == "idle",
        Some("state_update") => root != session && update["state"] == "idle",
        _ => false,
    }
}

impl Entities {
    // The instant before the first final event is the sole baseline. Require
    // the ordinary entity table, every direct report, all parent mirrors
    // and every capability to agree before permitting a single removal.
    pub(in crate::orchestration::acp_actor::v2::entities) fn seal_before_completion(
        &mut self,
        session: &str,
        update: &Value,
    ) {
        let Some(trace) = &self.tracker else { return };
        let Some(tree) = &trace.tree else { return };
        if trace.rejected
            || trace.expected.is_some()
            || !tree.mixed
            || tree.sealed
            || !completion(&self.root, session, update)
        {
            return;
        }
        let ready = tree.root_idle && tree.proof(self, activity(&tree.root_members)).is_ok();
        if let Some(track) = &mut self.tracker {
            if ready && let Some(topology) = &mut track.tree {
                topology.sealed = true;
            } else {
                // Continue normal transport, but never retain this graph.
                track.rejected = true;
            }
        }
    }
}

impl Node {
    fn outcome(&self, kind: Kind) -> Result<history::End> {
        if !self.finished(kind) {
            return Err(invalid());
        }
        if kind == Kind::Child {
            Ok(history::End::Child {
                message: self.message.ok_or_else(invalid)?,
                reason: self
                    .direct
                    .as_ref()
                    .and_then(|r| r.stopped.clone())
                    .ok_or_else(invalid)?,
            })
        } else {
            self.outcome
                .clone()
                .filter(|_| self.live)
                .ok_or_else(invalid)
        }
    }

    pub(super) fn replay_closed(
        &mut self,
        root: &str,
        shape: &Shape,
        id: &str,
        kind: Kind,
        end: &history::End,
        update: &Value,
    ) -> Result<()> {
        if self.historical {
            return Err(invalid());
        }
        match end {
            history::End::Child { reason, .. } if kind == Kind::Child => {
                let report = Report::read(root, &update["state"])?;
                if self.parent.is_none() {
                    if report.stopped.is_some() || report.members != shape.all(id) {
                        return Err(invalid());
                    }
                    self.parent = Some(report);
                    return Ok(());
                }
                if report.stopped.as_ref() != Some(reason) || !report.members.is_empty() {
                    return Err(invalid());
                }
                self.parent = Some(report);
            }
            history::End::Child { .. } => return Err(invalid()),
            _ if kind != Kind::Child => {
                // A terminal or tool must replay the original start followed
                // by exactly its recorded final outcome on the same owner.
                if !self.live {
                    self.leaf(kind, update, false)?;
                    return Ok(());
                }
                self.leaf(kind, update, true)?;
                if self.outcome(kind)? != *end {
                    return Err(invalid());
                }
            }
            _ => return Err(invalid()),
        }
        self.historical = true;
        Ok(())
    }

    pub(super) fn confirm_closed_child(
        &mut self,
        root: &str,
        end: &history::End,
        update: &Value,
    ) -> Result<()> {
        let history::End::Child { message, reason } = end else {
            return Err(invalid());
        };
        let report = Report::read(root, update)?;
        if !self.historical
            || !self.boundary
            || self.message != Some(*message)
            || self.direct.is_some()
            || report.stopped.as_ref() != Some(reason)
            || !report.members.is_empty()
            || self.parent.as_ref() != Some(&report)
        {
            return Err(invalid());
        }
        self.direct = Some(report);
        Ok(())
    }
}

impl Shape {
    pub(super) fn retired(&self, id: &str) -> Option<&history::End> {
        self.closed.as_ref()?.ended.get(id)
    }
}

impl Tree {
    pub(super) fn archive(&self, source: &Entities) -> Result<Option<Closed>> {
        if let Some(origin) = source
            .tracker
            .as_ref()
            .and_then(|trace| trace.expected.as_ref())
        {
            let shape = origin.tree.as_ref().ok_or_else(invalid)?;
            if shape.mixed != self.mixed || self.sealed || self.links != shape.links {
                return Err(invalid());
            }
            return Ok(shape.closed.clone());
        }
        if !self.sealed {
            return Ok(None);
        }
        let mut ended = BTreeMap::new();
        for (id, key) in &self.links {
            let node = self.nodes.get(id).ok_or_else(invalid)?;
            if node.finished(key.kind) {
                ended.insert(id.clone(), node.outcome(key.kind)?);
            }
        }
        if !self.mixed || ended.is_empty() {
            return Err(invalid());
        }
        Ok(Some(Closed {
            ended,
            prior: self.prior.clone(),
        }))
    }

    pub(super) fn validate_archive(
        &self,
        source: &Entities,
        closed: &Closed,
        messages: &mut BTreeMap<String, Mark>,
    ) -> Result<AcpTreeArchive> {
        let mut total = AcpActivity::default();
        let mut root = AcpActivity::default();
        let mut original_levels = 0;
        let replacement = source
            .tracker
            .as_ref()
            .is_some_and(|t| t.expected.is_some());
        for (id, key) in &self.links {
            if key.kind == Kind::Child {
                original_levels = original_levels.max(self.depth(&source.root, id)? as u8);
            }
            let Some(end) = closed.ended.get(id) else {
                continue;
            };
            let node = self.nodes.get(id).ok_or_else(invalid)?;
            if node.outcome(key.kind)? != *end
                || source.lists.values().any(|list| list.contains(key))
                || if replacement {
                    !node.historical || source.items.contains_key(key)
                } else {
                    source
                        .items
                        .get(key)
                        .is_none_or(|item| item.phase != Phase::Ended || item.attempted)
                }
            {
                return Err(invalid());
            }
            if let history::End::Child { message, .. } = end {
                if source.parents.get(id) != Some(key)
                    || source.lists.get(id).is_none_or(|list| !list.is_empty())
                    || replacement && (!node.boundary || !source.replayed.contains(id))
                    || messages.insert(id.to_owned(), *message).is_some()
                {
                    return Err(invalid());
                }
            }
            add(&mut total, key.kind);
            if key.owner == source.root {
                add(&mut root, key.kind);
            }
        }
        if root.reported != (!closed.prior.is_empty()) {
            return Err(invalid());
        }
        Ok(AcpTreeArchive {
            original_levels,
            root,
            total,
        })
    }
}
