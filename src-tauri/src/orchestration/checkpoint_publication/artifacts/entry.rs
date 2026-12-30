//! Retirement provenance is local to the publishing checkout. The path,
//! reference name and old object ID always come from the writer's ledger.
use super::*;
use std::io::ErrorKind;

#[derive(Debug, Serialize, PartialEq, Eq)]
pub(super) struct Entry {
    pub worktree: String,
    pub task: String,
    pub dispatch: String,
    pub reference: String,
    pub tree: String,
    pub dirty: bool,
    pub preserved: i64,
    pub root: String,
    pub checkout: String,
    pub fingerprint: String,
    pub run: String,
    pub snapshot: Option<String>,
    pub branch: String,
    pub base: String,
    pub setup: Option<String>,
    pub created: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cleanup {
    state: String,
    dispatch: String,
    generation: String,
    fingerprint: String,
    id: String,
}

impl Entry {
    pub(super) fn read(s: &OrchestrationStore, id: &str) -> Result<Self> {
        Self::read_in(s, id, false)
    }

    #[cfg(unix)]
    pub(super) fn retained(s: &OrchestrationStore, id: &str) -> Result<Self> {
        Self::read_in(s, id, true)
    }

    fn read_in(s: &OrchestrationStore, id: &str, quarantined: bool) -> Result<Self> {
        let row=s.conn.query_row(
            "SELECT w.id,w.task_id,w.owner_dispatch_id,a.artifact_ref,a.tree_oid,a.dirty_preserved,
                    a.preserved_at_ms,w.repo_root,w.worktree_path,a.status_fingerprint,
                    w.run_id,a.snapshot_id,w.branch,w.base_commit,w.setup_digest,w.created_at
             FROM worktrees w JOIN worktree_artifacts a ON a.worktree_id=w.id
               AND a.dispatch_id=w.owner_dispatch_id AND w.task_id=a.task_id
             WHERE w.id=?1 AND w.quarantined=?2 AND a.completeness='complete'
               AND json(a.skipped_json)='[]' AND a.dirty_preserved IN (0,1)",
            params![id,quarantined], |r|Ok(Self{
                worktree:r.get(0)?,task:r.get(1)?,dispatch:r.get(2)?,reference:r.get(3)?,
                tree:r.get(4)?,dirty:r.get(5)?,preserved:r.get(6)?,root:r.get(7)?,
                checkout:r.get(8)?,fingerprint:r.get(9)?,run:r.get(10)?,snapshot:r.get(11)?,
                branch:r.get(12)?,base:r.get(13)?,setup:r.get(14)?,created:r.get(15)?,
            })
        ).map_err(|_|changed())?;
        Ok(row)
    }

    pub(super) fn seal(&self, s: &OrchestrationStore, repo: &Repo) -> Result<Value> {
        Ok(json!({"scope":digest(&("artifact.owned.v1",s.generation(),self,repo))?}))
    }

    pub(super) fn owned_key(&self) -> String {
        format!("artifact.retire.v1.owned.{}", self.worktree)
    }
    pub(super) fn intent_key(&self) -> String {
        format!("artifact.retire.v1.intent.{}", self.worktree)
    }

    pub(super) fn check(
        &self,
        s: &OrchestrationStore,
        window: &Window,
        run: &str,
        now: i64,
    ) -> Result<String> {
        if self.run != run
            || !refs::segment(&self.task)
            || !refs::segment(&self.dispatch)
            || self.worktree != format!("wt-{}", self.dispatch)
            || self.reference != format!("{}{}/{}", refs::ARTIFACTS, self.task, self.dispatch)
            || !refs::oid(&self.tree)
            || !refs::oid(&self.base)
            || self.tree.len() != self.base.len()
            || self.fingerprint.len() != 64
            || !refs::oid(&self.fingerprint)
            || ![&self.root, &self.checkout].iter().all(|dir| {
                Path::new(dir).is_absolute()
                    && dir.len() <= 4096
                    && !dir.chars().any(char::is_control)
            })
            || self.preserved < self.created
            || self.created < 0
        {
            return Err(changed());
        }
        let raw = s
            .conn
            .query_row(
                "SELECT c.value_json,c.updated_at FROM settings c
             JOIN dispatches d ON d.id=?1 AND d.task_id=?2
             JOIN tasks t ON t.id=d.task_id AND t.run_id=?3
             JOIN runs r ON r.id=t.run_id
             WHERE c.key='worktree.cleanup.v1.'||?4 AND t.active_dispatch_id IS NULL
               AND d.state='settled' AND d.settled_at IS NOT NULL AND d.slot_held=0
               AND (r.pinned_repo_root IS NULL OR r.pinned_repo_root=?5)
               AND (r.pinned_base_commit IS NULL OR r.pinned_base_commit=?6)",
                params![
                    self.dispatch,
                    self.task,
                    self.run,
                    self.worktree,
                    self.root,
                    self.base
                ],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .map_err(|_| changed())?;
        let cleanup: Cleanup = serde_json::from_str(&raw.0).map_err(|_| changed())?;
        if cleanup.state != "removed"
            || cleanup.dispatch != self.dispatch
            || cleanup.generation != s.generation()
            || !valid_token(&cleanup.id)
            || cleanup.fingerprint != self.fingerprint
            || raw.1 < self.preserved
        {
            return Err(changed());
        }
        let age = now
            .checked_sub(window.days.checked_mul(DAY).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        if raw.1.max(window.archived) > age
            || inventory::artifact_pinned(
                s,
                &self.task,
                &self.reference,
                &self.tree,
                &self.worktree,
            )?
        {
            return Err(full());
        }
        digest(&(self, raw))
    }

    pub(super) fn repository(&self) -> Result<Repo> {
        self.check_absent()?;
        let repo = Repo::open(Path::new(&self.root))?;
        if checked_path(&repo.root)? != self.root {
            return Err(changed());
        }
        Ok(repo)
    }

    pub(super) fn check_absent(&self) -> Result<()> {
        if !matches!(Path::new(&self.checkout).symlink_metadata(),Err(e) if e.kind()==ErrorKind::NotFound)
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn present(&self, repo: &Repo) -> Result<bool> {
        self.check_absent()?;
        repo.check()?;
        // Enumerate direct refs and every symbolic alias. A symbolic ref
        // to this artifact is a separate consumer even when its name differs.
        let refs = WorktreeManager::run_safe_git_raw(
            &repo.root,
            &[
                "for-each-ref",
                "--count=8193",
                "--format=%(refname)%09%(symref)",
            ],
        )
        .map_err(|_| changed())?;
        let exists = classify(&refs, &self.reference)?;
        if exists {
            verify_tree(&repo.root, &self.reference, &self.tree)?;
        } else if !matches!(repo.common.join(&self.reference).symlink_metadata(),Err(e) if e.kind()==ErrorKind::NotFound)
        {
            // A broken or dangling loose ref does not prove absence.
            return Err(changed());
        }
        Ok(exists)
    }
}

pub(super) fn classify(raw: &str, reference: &str) -> Result<bool> {
    let mut found = false;
    for (i, line) in raw.lines().enumerate() {
        let (name, target) = line.split_once('\t').ok_or_else(changed)?;
        if i >= 8192
            || name.is_empty()
            || target.contains('\t')
            || target == reference
            || name
                .strip_prefix(reference)
                .is_some_and(|suffix| suffix.starts_with('/'))
        {
            return Err(changed());
        }
        if name == reference {
            if found || !target.is_empty() {
                return Err(changed());
            }
            found = true;
        }
    }
    Ok(found)
}

pub(in crate::orchestration) struct Publication {
    repo: Repo,
    reference: String,
    tree: String,
}

impl Publication {
    pub(in crate::orchestration::checkpoint_publication) fn new(
        repo: Repo,
        reference: String,
        tree: String,
    ) -> Self {
        Self {
            repo,
            reference,
            tree,
        }
    }

    pub(in crate::orchestration) fn record(
        &self,
        s: &OrchestrationStore,
        id: &str,
        now: i64,
    ) -> Result<()> {
        let row = Entry::read(s, id)?;
        if row.reference != self.reference
            || row.tree != self.tree
            || row.root != checked_path(&self.repo.root)?
            || row.preserved != now
            || read(s, &row.owned_key())?.is_some()
        {
            return Err(changed());
        }
        self.repo.check()?;
        verify_tree(&self.repo.root, &self.reference, &self.tree)?;
        write(s, &row.owned_key(), &row.seal(s, &self.repo)?, now)
    }
}
