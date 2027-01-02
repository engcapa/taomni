//! Read the registered identity of a quarantined linked checkout. No Git
//! executable, hooks, filters, index refresh, config parsing or pruning.
//! Every short read stays relative to an already verified directory.
use super::{File, Path, SMALL, exact_ref, identity, oid, one_line, open_path, read, root};
use rustix::fs::{AtFlags, Dir, FileType, statat};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{io, os::unix::fs::MetadataExt};

#[path = "git_registration.rs"]
mod registration;
pub(in crate::orchestration) use registration::{
    Available, Compared, Linked, Registration, Witness,
};

#[path = "git_retained_files.rs"]
mod files;
#[path = "git_retained_guard.rs"]
mod guard;
pub(in crate::orchestration) use guard::IndexGuard;
#[path = "git_retained_index.rs"]
mod index;
#[path = "git_retained_staging.rs"]
mod staging;
pub(in crate::orchestration) use index::MAX_INDEX_BYTES;
pub(in crate::orchestration) use staging::{
    CheckedOfsOrigin, CheckedRefOrigin, ConflictSide, Index, IndexWitness, RecoveryBlob,
    VerifiedConflicts,
};
#[path = "git_retained_tree.rs"]
mod tree;
pub(in crate::orchestration) use files::{MAX_BYTES, MAX_ENTRIES, Sample};

#[derive(Debug, Copy, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration) enum Issue {
    Offline,
    Missing,
    Partial,
    Identity,
    Busy,
    Linkage,
    Unsupported,
    Conflict,
    UnsafeEntry,
    Limit,
    Interrupted,
}

type Result<T> = std::result::Result<T, Issue>;
type Stamp = (u64, u64, u64, i64, i64, i64, i64, u32);

#[derive(Serialize)]
pub(in crate::orchestration) struct Anchor<'a> {
    pub repo: &'a Path,
    pub common: &'a Path,
    pub checkout: &'a Path,
    pub repo_id: &'a str,
    pub common_digest: &'a str,
    pub parent_id: &'a str,
    pub checkout_id: &'a str,
    pub admin: &'a str,
    pub admin_id: &'a str,
    pub branch: &'a str,
    pub head: &'a str,
}

pub(in crate::orchestration) struct Probe {
    checkout: File,
    common: File,
    worktrees: File,
    local: File,
    pub stamp: String,
    pub locked: bool,
    pub linked: Linked,
}

fn hash(input: &impl Serialize) -> Result<String> {
    let raw = serde_json::to_vec(input).map_err(|_| Issue::Unsupported)?;
    Ok(hex::encode(Sha256::digest(raw)))
}

fn stamp(file: &File, dir: bool) -> Result<Stamp> {
    let m = file.metadata().map_err(|_| Issue::Identity)?;
    if m.uid() != unsafe { libc::geteuid() }
        || m.ino() == 0
        || m.nlink() == 0
        || if dir {
            !m.is_dir()
        } else {
            !m.is_file() || m.nlink() != 1
        }
    {
        return Err(Issue::UnsafeEntry);
    }
    Ok((
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
        m.mode(),
    ))
}

fn object(file: &File) -> Result<String> {
    let (dev, ino) = identity(file).map_err(|_| Issue::Identity)?;
    Ok(format!("{dev}:{ino}"))
}

fn absolute(path: &Path) -> Result<&str> {
    let value = path.to_str().ok_or(Issue::Unsupported)?;
    if value.len()>4096 || !path.is_absolute() || value.ends_with('/') || value.contains('\\')
        || value.split('/').skip(1).any(|s|matches!(s,""|"."|".."))
        || value.chars().any(|c| c.is_control() || matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}')) {
        return Err(Issue::Unsupported);
    }
    Ok(value)
}

fn regular(dir: &File, name: &str) -> Result<Option<Stamp>> {
    let meta = match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(m) => m,
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(_) => return Err(Issue::Linkage),
    };
    if FileType::from_raw_mode(meta.st_mode) != FileType::RegularFile || meta.st_nlink != 1 {
        return Err(Issue::Linkage);
    }
    let target = open_path(dir, Path::new(name), false).map_err(|_| Issue::Linkage)?;
    let value = stamp(&target, false)?;
    if value.0 != meta.st_dev as u64 || value.1 != meta.st_ino as u64 {
        return Err(Issue::Identity);
    }
    Ok(Some(value))
}

fn link(dir: &File, name: &str) -> Result<(String, Stamp)> {
    let original = regular(dir, name)?.ok_or(Issue::Linkage)?;
    let raw = read(dir, Path::new(name), SMALL).map_err(|_| Issue::Linkage)?;
    let value = one_line(&raw).ok_or(Issue::Linkage)?.to_owned();
    if regular(dir, name)? != Some(original) {
        return Err(Issue::Identity);
    }
    Ok((value, original))
}

fn idle(dir: &File, name: &str) -> Result<()> {
    match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => Ok(()),
        _ => Err(Issue::Busy),
    }
}

fn subdir(dir: &File, name: &str) -> Result<Option<File>> {
    match open_path(dir, Path::new(name), true) {
        Ok(child) => Ok(Some(child)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        _ => Err(Issue::Identity),
    }
}

impl Anchor<'_> {
    pub fn open(&self) -> Result<Probe> {
        let repo = absolute(self.repo)?;
        let checkout = absolute(self.checkout)?;
        if self.common != self.repo.join(".git")
            || self.checkout.starts_with(self.repo)
            || self.repo.starts_with(self.checkout)
            || !oid(self.head)
            || !self.branch.starts_with("taomni/") && !self.branch.starts_with("race/")
        {
            return Err(Issue::Unsupported);
        }
        let repository = root(self.repo).map_err(|_| Issue::Offline)?;
        let common = subdir(&repository, ".git")?.ok_or(Issue::Offline)?;
        let parent =
            root(self.checkout.parent().ok_or(Issue::Unsupported)?).map_err(|_| Issue::Offline)?;
        let target = self
            .checkout
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(Issue::Unsupported)?;
        if object(&repository)? != self.repo_id
            || object(&parent)? != self.parent_id
            || hash(&(self.common, object(&common)?))? != self.common_digest
        {
            return Err(Issue::Identity);
        }
        let tree = subdir(&parent, target)?;
        let worktrees = subdir(&common, "worktrees")?;
        let local = worktrees
            .as_ref()
            .map(|dir| subdir(dir, self.admin))
            .transpose()?
            .flatten();
        if tree.is_none() && local.is_none() {
            return Err(Issue::Missing);
        }
        let (Some(tree), Some(worktrees), Some(local)) = (tree, worktrees, local) else {
            return Err(Issue::Partial);
        };
        if object(&tree)? != self.checkout_id || object(&local)? != self.admin_id {
            return Err(Issue::Identity);
        }
        let device = stamp(&common, true)?.0;
        if stamp(&repository, true)?.0 != device
            || stamp(&worktrees, true)?.0 != device
            || stamp(&local, true)?.0 != device
            || stamp(&tree, true)?.0 != stamp(&parent, true)?.0
        {
            return Err(Issue::Unsupported);
        }
        idle(&common, "reftable").map_err(|_| Issue::Unsupported)?;
        idle(&common, "packed-refs.lock")?;
        idle(&common, "HEAD.lock")?;
        let (primary, primary_head) = link(&common, "HEAD")?;
        let branch = format!("refs/heads/{}", self.branch);
        if primary.eq_ignore_ascii_case(&format!("ref: {branch}")) {
            return Err(Issue::Conflict);
        }
        if !primary.starts_with("ref: refs/heads/") && !oid(&primary) {
            return Err(Issue::Unsupported);
        }
        for path in ["index.lock", "HEAD.lock", "gitdir.lock", "commondir.lock"] {
            idle(&local, path)?;
        }
        let lock = regular(&local, "locked")?;
        let (forward, a) = link(&tree, ".git")?;
        let (reverse, b) = link(&local, "gitdir")?;
        let (back, c) = link(&local, "commondir")?;
        let (head, d) = link(&local, "HEAD")?;
        if forward != format!("gitdir: {repo}/.git/worktrees/{}", self.admin)
            || reverse != format!("{checkout}/.git")
            || back != "../.."
            || head != format!("ref: {branch}")
        {
            return Err(Issue::Linkage);
        }
        let branch_path = Path::new(&branch);
        let loose = match open_path(
            &common,
            branch_path.parent().ok_or(Issue::Unsupported)?,
            true,
        ) {
            Ok(dir) => {
                let leaf = branch_path
                    .file_name()
                    .and_then(|v| v.to_str())
                    .ok_or(Issue::Unsupported)?;
                idle(&dir, &format!("{leaf}.lock"))?;
                regular(&dir, leaf)?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return Err(Issue::Linkage),
        };
        let packed = regular(&common, "packed-refs")?;
        if exact_ref(&common, &branch).map_err(|_| Issue::Linkage)? != self.head {
            return Err(Issue::Identity);
        }
        let stamp = hash(&(
            "taomni.retained.checkout.v1",
            a,
            b,
            c,
            d,
            lock,
            loose,
            packed,
            primary_head,
            stamp(&tree, true)?,
            stamp(&worktrees, true)?,
            stamp(&local, true)?,
            regular(&local, "index")?,
            self.head,
            self.branch,
        ))?;
        let linked = Linked::capture(&worktrees, &tree, a)?;
        Ok(Probe {
            linked,
            checkout: tree,
            common,
            worktrees,
            local,
            stamp,
            locked: lock.is_some(),
        })
    }

    // Only the original registration may point here or hold the branch.
    // Sibling locations are never opened or projected to the client.
    pub fn verify(&self, check: &mut impl FnMut() -> bool) -> Result<Probe> {
        let probe = self.open()?;
        let target = absolute(self.checkout)?.to_lowercase() + "/.git";
        let reference = format!("ref: refs/heads/{}", self.branch).to_lowercase();
        let mut found = false;
        let mut visits = 0;
        let root_dev = stamp(&probe.common, true)?.0;
        for raw in Dir::read_from(&probe.worktrees).map_err(|_| Issue::Linkage)? {
            let entry = raw.map_err(|_| Issue::Linkage)?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            if !check() {
                return Err(Issue::Interrupted);
            }
            visits += 1;
            if visits > 512 {
                return Err(Issue::Limit);
            }
            let label = name.to_str().map_err(|_| Issue::Linkage)?;
            let admin = subdir(&probe.worktrees, label)?.ok_or(Issue::Identity)?;
            let current = stamp(&admin, true)?;
            if current.0 != root_dev || current.1 != entry.ino() {
                return Err(Issue::Identity);
            }
            if label == self.admin {
                if found || object(&admin)? != self.admin_id {
                    return Err(Issue::Identity);
                }
                found = true;
                continue;
            }
            idle(&admin, "gitdir.lock")?;
            idle(&admin, "HEAD.lock")?;
            let (path, _) = link(&admin, "gitdir")?;
            let (head, _) = link(&admin, "HEAD")?;
            if !head.starts_with("ref: refs/heads/") && !oid(&head) {
                return Err(Issue::Unsupported);
            }
            if !path.ends_with("/.git")
                || absolute(Path::new(&path))?.to_lowercase() == target
                || head.to_lowercase() == reference
                || stamp(&admin, true)? != current
            {
                return Err(Issue::Conflict);
            }
        }
        if !found || self.open()?.stamp != probe.stamp {
            return Err(Issue::Identity);
        }
        Ok(probe)
    }
}

#[cfg(test)]
pub(in crate::orchestration) use staging::mixed_test_pair;
