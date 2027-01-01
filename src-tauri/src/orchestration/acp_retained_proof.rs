//! A reconnect must account for every native identity, including any
//! conclusively closed objects excluded from the live control list.
use super::*;

impl Entities {
    // A direct survivor can lose cancellation or finish before the next
    // complete root report. Account for those entries under the same actor
    // lock as visible(), without exposing their IDs, ordinals or outcomes.
    pub(in crate::orchestration::acp_actor::v2::entities) fn unavailable_direct(
        &self,
    ) -> Result<Option<AcpActivity>> {
        let Some(trace) = self.tracker.as_ref().filter(|v| !v.released) else {
            return Ok(None);
        };
        let Some(expected) = trace.expected.as_ref().filter(|v| v.archive.is_some()) else {
            return Ok(None);
        };
        let root = self.lists.get(&self.root).ok_or_else(invalid)?;
        if !trace.attached
            || trace.rejected
            || trace.tree.is_some()
            || !self.resume
            || !expected.belongs_to(&self.root)
            || root.is_empty()
            || root.len() != trace.listed.len()
            || root.len() != self.listed
            || root.len() > MAX_ACTIVE
        {
            return Err(invalid());
        }
        let mut missing = AcpActivity::default();
        for key in root {
            if key.owner != self.root
                || trace.listed.get(&key.native) != Some(&key.kind)
                || expected.members.get(&key.native) != Some(&key.kind)
            {
                return Err(invalid());
            }
            let item = self.items.get(key).ok_or_else(invalid)?;
            if !item.control_visible() {
                missing.reported = true;
                match key.kind {
                    Kind::Terminal => missing.terminals += 1,
                    Kind::Tool => missing.tool_calls += 1,
                    Kind::Child => missing.subagents += 1,
                }
            }
        }
        Ok(missing.reported.then_some(missing))
    }

    pub(in crate::orchestration::acp_actor::v2) fn enable_background(&mut self) {
        self.tracker = Some(Tracker::default());
    }

    pub(in crate::orchestration::acp_actor::v2) fn enable_background_tree_history(&mut self) {
        self.tracker = Some(Tracker {
            tree: Some(tree::Tree::with_history()),
            ..Default::default()
        });
    }

    pub(in crate::orchestration::acp_actor::v2) fn enable_background_tree(&mut self) {
        self.tracker = Some(Tracker {
            tree: Some(tree::Tree::default()),
            ..Default::default()
        });
    }

    pub(in crate::orchestration::acp_actor::v2) fn tree_summary(
        &self,
    ) -> Option<crate::orchestration::acp_activity::AcpTreeSummary> {
        let trace = self
            .tracker
            .as_ref()
            .filter(|v| v.attached && !v.rejected && !v.released)?;
        trace.expected.as_ref()?.tree_summary()
    }

    pub(in crate::orchestration::acp_actor::v2) fn enable_background_history(&mut self) {
        self.tracker = Some(Tracker {
            archive: Some(history::Archive::default()),
            ..Default::default()
        });
    }

    pub(in crate::orchestration::acp_actor::v2) fn archived_activity(&self) -> Option<AcpActivity> {
        let tracker = self
            .tracker
            .as_ref()
            .filter(|v| v.attached && !v.released && !v.rejected)?;
        tracker
            .expected
            .as_ref()?
            .archive
            .as_ref()
            .map(history::Proof::counts)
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
        if !self.root.is_empty()
            || trace.expected.is_some()
            || trace.rejected
            || proof.archive.is_some() && trace.archive.is_none()
            || trace.tree.is_some() != proof.tree.is_some()
            || trace
                .tree
                .as_ref()
                .is_some_and(|tree| tree.with_closed() != proof.tree_history_enabled())
        {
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
        if let Some(tree) = &trace.tree {
            if trace.rejected || trace.released || trace.archive.is_some() {
                return Err(invalid());
            }
            return tree.proof(self, activity);
        }
        let set = &trace.listed;
        let expected = trace
            .expected
            .as_ref()
            .and_then(|original| original.archive.as_ref());
        let archive = match &trace.archive {
            Some(archive) => archive.proof(expected)?,
            None if expected.is_none() => None,
            None => return Err(invalid()),
        };
        let archived = archive.as_ref().map_or(0, |v| v.ended.len());
        let historic = if self.resume { 0 } else { archived };
        let children = archive.as_ref().map_or(0, history::Proof::children);
        if let Some(closed) = &archive {
            if !closed.matches_initial(activity) {
                return Err(invalid());
            }
            self.check_archived(closed, trace)?;
        }

        if trace.rejected
            || trace.released
            || set.is_empty()
            || set.len() + archived > MAX_ACTIVE
            || self.listed != set.len()
            || self.items.len() != set.len() + historic
            || self.parents.len() != activity.subagents as usize + children
            || !self.lists.get(root).is_some_and(|v| v.len() == set.len())
            || trace.facts.len() != set.len() + historic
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
            archive,
            tree: None,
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
