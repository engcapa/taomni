//! A stored Git file tree is a separate comparison target. Neither
//! agreement nor a kept observation proves the original index, current
//! Git status, availability of object data, or permission to remove it.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Basis {
    Fingerprint,
    Checkpoint,
    Index,
    IndexV3,
    IndexV4,
    Conflicts,
    PackedConflicts,
    PackedOfsConflicts,
    PackedRefConflicts,
}

impl Basis {
    pub(super) fn staging(self) -> bool {
        matches!(
            self,
            Self::Index
                | Self::IndexV3
                | Self::IndexV4
                | Self::Conflicts
                | Self::PackedConflicts
                | Self::PackedOfsConflicts
                | Self::PackedRefConflicts
        )
    }
    pub(super) fn target(self, ctx: &Context<'_>) -> Result<String> {
        match self {
            Self::Fingerprint => ctx.target(),
            Self::Checkpoint => digest(&("retained.checkpoint.v1", ctx.target()?)),
            Self::Index => digest(&("retained.index.v1", ctx.target()?)),
            Self::IndexV3
            | Self::IndexV4
            | Self::Conflicts
            | Self::PackedConflicts
            | Self::PackedOfsConflicts
            | Self::PackedRefConflicts => {
                let sub = ctx.index_owner.ok_or_else(changed)?;
                ctx.service.with_owner_subscription(sub, || Ok(()))?;
                let scope = if self == Self::Conflicts {
                    "retained.conflict.compare.v1"
                } else if self == Self::PackedConflicts {
                    "retained.conflict.pack.compare.v1"
                } else if self == Self::PackedOfsConflicts {
                    "retained.conflict.ofs-pack.compare.v1"
                } else if self == Self::PackedRefConflicts {
                    "retained.conflict.ref-pack.compare.v1"
                } else if self == Self::IndexV4 {
                    "retained.index.v4"
                } else {
                    "retained.index.v3"
                };
                digest(&(scope, ctx.target()?, sub))
            }
        }
    }
}

pub(super) fn original(
    s: &OrchestrationStore,
    run: &str,
    item: &mut Item,
    fingerprint: &str,
) -> Result<Entry> {
    let row = Entry::retained(s, &item.key)?;
    let source = &item.receipt.origin;
    if !row.dirty
        || row.run != run
        || row.task != item.task
        || row.dispatch != item.dispatch
        || row.reference != format!("{}{}/{}", refs::ARTIFACTS, item.task, item.dispatch)
        || row.tree.len() != 40
        || row.base.len() != 40
        || !refs::oid(&row.tree)
        || !refs::oid(&row.base)
        || row.fingerprint != fingerprint
        || !refs::oid(fingerprint)
        || row.created < 0
        || !(row.created..=item.created).contains(&row.preserved)
        || read(s, &row.intent_key())?.is_some()
    {
        return Err(changed());
    }
    let seal = row.seal(s, &source.repo)?;
    let original: bool = s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings p
         WHERE p.key=?1 AND p.value_json=?2 AND p.updated_at=?3
           AND NOT EXISTS (SELECT 1 FROM worktree_artifacts a
              WHERE a.worktree_id<>?4 AND (a.dispatch_id=?5 OR a.artifact_ref=?6 COLLATE NOCASE))
           AND NOT EXISTS (SELECT 1 FROM worktrees w WHERE w.id<>?4 AND
              (w.worktree_path=?7 COLLATE NOCASE OR
              (w.repo_root=?8 COLLATE NOCASE AND w.branch=?9 COLLATE NOCASE)))
           AND NOT EXISTS (SELECT 1 FROM settings x WHERE x.key GLOB 'artifact.retire.v1.checkout.*'
              AND x.key<>'artifact.retire.v1.checkout.'||?4 AND CASE WHEN json_valid(x.value_json) THEN
              json_extract(x.value_json,'$.origin.object')=?10 OR json_extract(x.value_json,'$.origin.adminId')=?11
              ELSE 0 END))",
        params![row.owned_key(),seal.to_string(),row.preserved,row.worktree,row.dispatch,
            row.reference,row.checkout,row.root,row.branch,source.object,source.admin_id],
        |r| r.get(0),
    ).map_err(|_| changed())?;
    if !original {
        return Err(changed());
    }
    // Both modes use the same single-use retention slot. Distinct stamps
    // prevent a tree observation from becoming a file or link baseline.
    item.stamp = digest(&("retained.original.tree.v1", &item.stamp, &seal, &row))?;
    Ok(row)
}

impl Candidate {
    pub(super) fn basis(&self) -> Basis {
        if let Some(index) = &self.index {
            index.basis()
        } else if self.artifact.is_some() {
            Basis::Checkpoint
        } else {
            Basis::Fingerprint
        }
    }

    pub(super) fn witness(&self, probe: &Probe) -> std::result::Result<Option<String>, Issue> {
        self.artifact
            .as_ref()
            .map(|entry| probe.artifact(&entry.reference, &entry.tree))
            .transpose()
    }

    pub(super) fn project(&self, mut view: Value, omitted: Option<usize>) -> Value {
        if let Some(index) = &self.index {
            view["indexScope"] = index.scope();
        }
        if let Some(row) = &self.artifact {
            view["checkpointAtMs"] = json!(row.preserved);
            view["gitStatusChecked"] = json!(false);
            if let Some(dirs) = omitted {
                view["omittedDirectories"] = json!(dirs);
            }
        }
        view
    }

    pub(super) fn matches(&self, sample: &Sample) -> Result<bool> {
        match (&self.artifact, &sample.tree) {
            (Some(entry), Some(tree)) => Ok(entry.tree == *tree && sample.omitted == 0),
            (None, None) => Ok(self.fingerprint == sample.content),
            _ => Err(changed()),
        }
    }
}
