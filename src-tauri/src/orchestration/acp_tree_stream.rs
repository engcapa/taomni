//! Validate the complete per-owner message and replay sequence. Archived
//! events are consumed privately and never authorize live controls.
use super::*;

impl Tree {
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
        let raw = super::super::super::id(&update["messageId"])?;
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

    pub(in super::super) fn record(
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
                || self
                    .nodes
                    .get(session)
                    .is_some_and(|node| node.finished(Kind::Child))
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
                    .all(session)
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
                if let Some(end) = ctx.shape().and_then(|shape| shape.retired(session)) {
                    self.nodes
                        .get_mut(session)
                        .ok_or_else(invalid)?
                        .confirm_closed_child(root, end, update)?;
                } else {
                    self.child_state(&ctx, session, update, true)?;
                }
                return Ok(false);
            }
            _ => {}
        }
        let kind = match name {
            "terminal_update" => Kind::Terminal,
            "tool_call_update" => Kind::Tool,
            "subagent_update" => Kind::Child,
            _ if ctx
                .shape()
                .is_some_and(|shape| shape.retired(session).is_some()) =>
            {
                return Err(invalid());
            }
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
        if let Some(shape) = ctx.shape()
            && let Some(end) = shape.retired(&id)
        {
            if !history {
                return Err(invalid());
            }
            node.replay_closed(root, shape, &id, kind, end, update)?;
            return Ok(false);
        }
        if history {
            let shape = ctx.shape().ok_or_else(invalid)?;
            if shape.closed.is_some()
                && (node.historical
                    || kind == Kind::Child && update.get("state").is_none()
                    || kind == Kind::Tool && update["status"] != "in_progress")
            {
                return Err(invalid());
            }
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
                let expected = shape.all(&id);
                if report.stopped.is_some()
                    || shape.closed.is_some() && report.members != expected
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
            node.leaf(kind, update, attached || self.sealed)?;
        }
        Ok(false)
    }
}
