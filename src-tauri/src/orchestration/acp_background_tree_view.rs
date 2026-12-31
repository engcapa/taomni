//! Inspect both the private protocol tracker and the ordinary entity table.
//! A partial topology or stale parent mirror never grants cancellation.
use super::*;
use serde_json::json;
use std::collections::BTreeSet;

fn add(counts: &mut AcpActivity, kind: Kind) {
    match kind {
        Kind::Terminal => counts.terminals += 1,
        Kind::Tool => counts.tool_calls += 1,
        Kind::Child => counts.subagents += 1,
    }
}

struct View {
    summary: AcpTreeSummary,
    messages: BTreeMap<String, Mark>,
    rows: BTreeMap<usize, Value>,
    closed: Option<Closed>,
}

impl Tree {
    fn scan(&self, source: &Entities, initial: bool) -> Result<View> {
        let mut summary = AcpTreeSummary::default();
        let mut messages = BTreeMap::new();
        let mut rows = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let closed = self.archive(source)?;
        let historical = if source
            .tracker
            .as_ref()
            .is_some_and(|t| t.expected.is_some())
        {
            closed.as_ref().map_or(0, |v| v.ended.len())
        } else {
            0
        };
        if self.turn.is_none()
            || self.root_members.is_empty()
            || self.links.len() > MAX_ACTIVE
            || self.links.len() != self.nodes.len()
            || self.links.len() != source.items.len() + historical
            || source.parents.len()
                != self
                    .links
                    .values()
                    .filter(|key| key.kind == Kind::Child)
                    .count()
            || source.lists.len() != source.parents.len() + 1
            || source.resume && (!self.root_barrier || !source.replayed.contains(&source.root))
        {
            return Err(invalid());
        }
        let mut stack = vec![(source.root.clone(), 0usize, 0u8, self.root_members.clone())];
        while let Some((owner, parent, level, listed)) = stack.pop() {
            let actual = source.lists.get(&owner).ok_or_else(invalid)?;
            if actual.len() != listed.len() {
                return Err(invalid());
            }
            for (id, kind) in listed {
                let key = self.links.get(&id).ok_or_else(invalid)?;
                let node = self.nodes.get(&id).ok_or_else(invalid)?;
                let item = source.items.get(key).ok_or_else(invalid)?;
                if !seen.insert(id.clone())
                    || key.owner != owner
                    || key.kind != kind
                    || key.native != id
                    || !actual.contains(key)
                    || node.finished(kind)
                    || initial && (!item.cancel || item.attempted)
                {
                    return Err(invalid());
                }
                if parent == 0 {
                    add(&mut summary.root, kind);
                }
                add(&mut summary.total, kind);
                let waiting = if kind == Kind::Child {
                    let report = node.direct.as_ref().ok_or_else(invalid)?;
                    if node.parent.as_ref() != Some(report)
                        || source.parents.get(&id) != Some(key)
                        || source.resume && (!node.boundary || !source.replayed.contains(&id))
                        || level as usize >= MAX_LEVELS
                        || initial && report.stopped.is_some()
                    {
                        return Err(invalid());
                    }
                    summary.levels = summary.levels.max(level + 1);
                    messages.insert(id.clone(), node.message.ok_or_else(invalid)?);
                    stack.push((id, item.ordinal, level + 1, report.members.clone()));
                    report.stopped.is_some()
                } else {
                    if !node.live || node.ended {
                        return Err(invalid());
                    }
                    false
                };
                let phase = if waiting {
                    Phase::Ended
                } else {
                    Phase::Running
                };
                if item.phase != phase || !(1..=MAX_ACTIVE).contains(&item.ordinal) {
                    return Err(invalid());
                }
                let mode = if waiting {
                    "waiting"
                } else if !item.cancel {
                    "unavailable"
                } else if item.attempted {
                    "requested"
                } else {
                    "ready"
                };
                let row =
                    json!({"ordinal":item.ordinal,"kind":kind.name(),"parent":parent,"mode":mode});
                if rows.insert(item.ordinal, row).is_some() {
                    return Err(invalid());
                }
            }
        }
        if let Some(record) = &closed {
            let counts = self.validate_archive(source, record, &mut messages)?;
            if initial {
                // Never collapse a formerly nested tree into an unmarked
                // direct-only recovery. Every removed owner still owes a
                // message, a barrier and an exact terminal outcome.
                summary.version = if summary.levels == 0 { 3 } else { 2 };
                summary.closed = Some(counts);
            }
        }
        if !summary.valid()
            || source.listed != seen.len()
            || self.links.iter().any(|(id, key)| {
                !seen.contains(id)
                    && closed.as_ref().is_none_or(|a| !a.ended.contains_key(id))
                    && (initial
                        || !self
                            .nodes
                            .get(id)
                            .is_some_and(|node| node.finished(key.kind)))
            })
        {
            return Err(invalid());
        }
        Ok(View {
            summary,
            messages,
            rows,
            closed,
        })
    }

    pub(in crate::orchestration::acp_actor::v2::entities::retention) fn proof(
        &self,
        source: &Entities,
        activity: AcpActivity,
    ) -> Result<Retained> {
        let snapshot = self.scan(source, true)?;
        if activity != snapshot.summary.root {
            return Err(invalid());
        }
        Ok(Retained {
            session: source.root.clone(),
            archive: None,
            members: self.root_members.clone(),
            messages: snapshot.messages,
            tree: Some(Shape {
                turn: self.turn.ok_or_else(invalid)?,
                mixed: self.mixed,
                closed: snapshot.closed,
                links: self.links.clone(),
                summary: snapshot.summary,
            }),
            activity,
        })
    }
}

impl Entities {
    pub(in crate::orchestration::acp_actor::v2::entities) fn tree_review(
        &self,
    ) -> Result<Option<Value>> {
        let Some(trace) = &self.tracker else {
            return Ok(None);
        };
        let Some(expected) = trace.expected.as_ref().and_then(|v| v.tree.as_ref()) else {
            return Ok(None);
        };
        if trace.released {
            return Ok(None);
        }
        let tree = trace.tree.as_ref().ok_or_else(invalid)?;
        if trace.rejected
            || !trace.attached
            || expected.links != tree.links
            || tree.turn != Some(expected.turn)
        {
            return Err(invalid());
        }
        let view = tree.scan(self, false)?;
        // Refuse to combine the descriptive tree and a different set of
        // real actions. Non-running or non-cancellable ancestors stay visible.
        let visible = self.visible();
        let selectable = view
            .rows
            .values()
            .filter(|row| matches!(row["mode"].as_str(), Some("ready" | "requested")))
            .count();
        if visible.len() != selectable
            || visible.iter().any(|(key, item, parent)| {
                let Some(row) = view.rows.get(&item.ordinal) else {
                    return true;
                };
                row["kind"] != key.kind.name()
                    || row["parent"].as_u64() != Some(*parent as u64)
                    || row["mode"] != if item.attempted { "requested" } else { "ready" }
            })
        {
            return Err(invalid());
        }
        let mut reply = json!({"version":expected.summary.version,"nodes":view.rows.into_values().collect::<Vec<_>>()});
        if let Some(closed) = expected.summary.closed {
            reply["closed"] = json!(closed);
        }
        Ok(Some(reply))
    }
}
