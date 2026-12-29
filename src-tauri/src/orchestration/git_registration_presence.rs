//! Observe a retained checkout whose original Git management entry is
//! missing. An intact prior owner review is required before any file read.
//! No Git invocation, repair, removal, publication or lock interpretation.
use super::*;
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::orchestration) struct Linked {
    directory: String,
    checkout: String,
}

fn tree_binding(tree: &File, pointer: Stamp) -> Result<String> {
    hash(&(
        "taomni.git.retained.pointer.v1",
        stamp(tree, true)?,
        pointer,
    ))
}

impl Linked {
    // Captured only when the original directory, forward pointer, reverse
    // pointer, branch and approved file contents were all present together.
    pub(in super::super) fn capture(dirs: &File, tree: &File, pointer: Stamp) -> Result<Self> {
        Ok(Self {
            directory: object(dirs)?,
            checkout: tree_binding(tree, pointer)?,
        })
    }
}

pub(in crate::orchestration) struct Available {
    tree: File,
    parent: File,
    common: File,
    dirs: Option<File>,
    branch_dir: Option<File>,
    linked: Linked,
    pub stamp: String,
}

pub(in crate::orchestration) struct Compared {
    witnesses: Witness,
    pub sample: Sample,
    pub stamp: String,
}

fn private(dir: &File, dev: u64) -> Result<Stamp> {
    let state = same_device(dir, dev)?;
    if state.7 & 0o022 != 0 {
        return Err(Issue::UnsafeEntry);
    }
    Ok(state)
}

// Check aliases and same-directory renames. Names and inodes only. Never
// descend into another checkout or inspect an unrelated directory's bytes.
fn names(
    dir: &File,
    key: &str,
    original: u64,
    expected: bool,
    retired: Option<u64>,
    check: &mut impl FnMut() -> bool,
) -> Result<()> {
    let mut seen = false;
    let mut count = 0;
    for raw in Dir::read_from(dir).map_err(|_| Issue::Offline)? {
        let entry = raw.map_err(|_| Issue::Identity)?;
        let name = entry.file_name().to_bytes();
        if matches!(name, b"." | b"..") {
            continue;
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        count += 1;
        if count > LIMIT {
            return Err(Issue::Limit);
        }
        if entry.ino() == 0 || retired == Some(entry.ino()) {
            return Err(Issue::Conflict);
        }
        if name == key.as_bytes() {
            if !expected || seen || entry.ino() != original {
                return Err(Issue::Identity);
            }
            seen = true;
        } else if name.eq_ignore_ascii_case(key.as_bytes()) || entry.ino() == original {
            return Err(Issue::Conflict);
        }
    }
    if seen != expected {
        return Err(Issue::Identity);
    }
    Ok(())
}

impl Anchor<'_> {
    fn presence_shape(&self, linked: &Linked) -> Result<Available> {
        absolute(self.repo)?;
        absolute(self.checkout)?;
        if self.common != self.repo.join(".git")
            || self.repo.starts_with(self.checkout)
            || self.checkout.starts_with(self.repo)
            || !component(self.admin)
            || !oid(self.head)
            || self.branch.len() > 256
            || self.branch.split('/').count() > 16
            || !self.branch.split('/').all(component)
            || !(self.branch.starts_with("taomni/") || self.branch.starts_with("race/"))
        {
            return Err(Issue::Unsupported);
        }
        let leaf = self
            .checkout
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| component(s))
            .ok_or(Issue::Unsupported)?;
        let parent =
            root(self.checkout.parent().ok_or(Issue::Unsupported)?).map_err(|_| Issue::Offline)?;
        let tree = subdir(&parent, leaf)?.ok_or(Issue::Missing)?;
        let repo = root(self.repo).map_err(|_| Issue::Offline)?;
        let common = subdir(&repo, ".git")?.ok_or(Issue::Offline)?;
        let common_id = object(&common)?;
        let objects = [
            self.repo_id,
            self.parent_id,
            self.checkout_id,
            self.admin_id,
            common_id.as_str(),
            linked.directory.as_str(),
        ];
        if object(&repo)? != self.repo_id
            || object(&parent)? != self.parent_id
            || object(&tree)? != self.checkout_id
            || hash(&(self.common, &common_id))? != self.common_digest
            || objects
                .iter()
                .enumerate()
                .any(|(i, id)| objects[..i].contains(id))
        {
            return Err(Issue::Identity);
        }
        let files_dev = stamp(&parent, true)?.0;
        let git_dev = stamp(&common, true)?.0;
        let info = private(&common, git_dev)?;
        let expected = missing_inode(&linked.directory, info)?;
        let retired = missing_inode(self.admin_id, info)?;
        let dirs = subdir(&common, "worktrees")?;
        let directory = match &dirs {
            Some(entries) => {
                let mark = private(entries, git_dev)?;
                if mark.1 != expected {
                    return Err(Issue::Identity);
                }
                absence(entries, self.admin, retired)?;
                Some(mark)
            }
            None => {
                absence(&common, "worktrees", expected)?;
                None
            }
        };
        let pointer = required(&tree, ".git", files_dev)?;
        if pointer.7 & 0o022 != 0 || tree_binding(&tree, pointer)? != linked.checkout {
            return Err(Issue::Identity);
        }
        idle(&tree, ".git.lock")?;
        idle(&common, "reftable").map_err(|_| Issue::Unsupported)?;
        for path in [
            "HEAD.lock",
            "packed-refs.lock",
            "index.lock",
            "worktrees.lock",
        ] {
            idle(&common, path)?;
        }
        let (branch_dir, reference) = branch_path(&common, self.branch, git_dev)?;
        let proof = hash(&(
            "taomni.git.unregistered.v1",
            linked,
            private(&parent, files_dev)?,
            private(&tree, files_dev)?,
            private(&repo, git_dev)?,
            info,
            directory,
            required(&common, "HEAD", git_dev)?,
            member(&common, "packed-refs", git_dev)?,
            self.admin,
            self.admin_id,
            self.branch,
            self.head,
            reference,
        ))?;
        Ok(Available {
            tree,
            parent,
            common,
            dirs,
            branch_dir,
            linked: linked.clone(),
            stamp: proof,
        })
    }

    pub fn unregistered(&self, linked: &Linked) -> Result<Available> {
        let probe = self.presence_shape(linked)?;
        let expected = format!(
            "gitdir: {}/.git/worktrees/{}",
            absolute(self.repo)?,
            self.admin
        );
        if link(&probe.tree, ".git")?.0 != expected {
            return Err(Issue::Linkage);
        }
        reference(&link(&probe.common, "HEAD")?.0, self.branch)?;
        self.local_tip(&probe.common, probe.branch_dir.as_ref())?;
        probe.current(self)?;
        Ok(probe)
    }
}

impl Available {
    pub fn directory(&self) -> bool {
        self.dirs.is_some()
    }

    pub fn current(&self, anchor: &Anchor<'_>) -> Result<()> {
        if anchor.presence_shape(&self.linked)?.stamp != self.stamp {
            return Err(Issue::Identity);
        }
        Ok(())
    }

    pub fn verify(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Compared> {
        self.current(anchor)?;
        let leaf = anchor
            .checkout
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(Issue::Unsupported)?;
        names(
            &self.parent,
            leaf,
            stamp(&self.tree, true)?.1,
            true,
            None,
            check,
        )?;
        let git = stamp(&self.common, true)?;
        names(
            &self.common,
            "worktrees",
            missing_inode(&self.linked.directory, git)?,
            self.directory(),
            Some(missing_inode(anchor.admin_id, git)?),
            check,
        )?;
        let witnesses = Witness::capture(
            anchor,
            &self.common,
            self.dirs.as_ref(),
            &self.stamp,
            false,
            check,
        )?;
        self.current(anchor)?;
        let sample = files::sample(&self.tree, anchor.head, check)?;
        let result = Compared {
            stamp: hash(&(
                "taomni.git.unregistered.files.v1",
                &witnesses.stamp,
                &sample.content,
                &sample.metadata,
                sample.files,
                sample.bytes,
            ))?,
            sample,
            witnesses,
        };
        if !check() {
            return Err(Issue::Interrupted);
        }
        result.recheck(anchor, self)?;
        Ok(result)
    }
}

impl Compared {
    // At publication only metadata is checked. Do not re-read payloads or
    // enumerate siblings while holding the SQLite writer or Vault gate.
    pub fn recheck(&self, anchor: &Anchor<'_>, source: &Available) -> Result<()> {
        let started = Instant::now();
        source.current(anchor)?;
        self.witnesses
            .stable(&source.common, source.dirs.as_ref(), started)?;
        self.sample.stable(&source.tree, &mut || {
            started.elapsed() < Duration::from_secs(2)
        })?;
        source.current(anchor)?;
        if started.elapsed() >= Duration::from_secs(2) {
            return Err(Issue::Limit);
        }
        Ok(())
    }
}
