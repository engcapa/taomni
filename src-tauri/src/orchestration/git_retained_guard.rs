//! Porcelain can omit a skip-worktree entry even if a different copy is
//! on disk. This short negative check runs before ordinary cleanup. It
//! cannot authorize removal and never substitutes for the full proof.
use super::*;
use std::io::Read;

#[derive(PartialEq, Eq)]
pub(in crate::orchestration) struct IndexGuard {
    identity: String,
    version: u32,
    pending: bool,
}

impl IndexGuard {
    pub fn hold(&self) -> bool {
        self.pending || self.version != 2
    }

    // Read only the fixed header through a linked worktree's own validated
    // administrative directory. Never follow a path supplied by the index.
    pub fn inspect(repo: &Path, checkout: &Path) -> Result<Self> {
        let base = absolute(repo)?;
        let target = absolute(checkout)?;
        let root_dir = root(repo).map_err(|_| Issue::Identity)?;
        let worktree = root(checkout).map_err(|_| Issue::Identity)?;
        let common = subdir(&root_dir, ".git")?.ok_or(Issue::Linkage)?;
        let members = subdir(&common, "worktrees")?.ok_or(Issue::Linkage)?;
        let (forward, front) = link(&worktree, ".git")?;
        let prefix = format!("gitdir: {base}/.git/worktrees/");
        let name = forward.strip_prefix(&prefix).ok_or(Issue::Linkage)?;
        if name.is_empty() || name.len() > 255 || name.contains('/') || matches!(name, "." | "..") {
            return Err(Issue::Linkage);
        }
        let local = subdir(&members, name)?.ok_or(Issue::Linkage)?;
        let (reverse, back) = link(&local, "gitdir")?;
        let (parent, pointer) = link(&local, "commondir")?;
        if reverse != format!("{target}/.git") || parent != "../.." {
            return Err(Issue::Linkage);
        }
        idle(&local, "index.lock")?;
        let initial = regular(&local, "index")?.ok_or(Issue::Identity)?;
        if initial.2 < 32 || initial.0 != stamp(&local, true)?.0 {
            return Err(Issue::Identity);
        }
        let mut index =
            open_path(&local, Path::new("index"), false).map_err(|_| Issue::Identity)?;
        let mut header = [0u8; 12];
        if stamp(&index, false)? != initial {
            return Err(Issue::Identity);
        }
        index.read_exact(&mut header).map_err(|_| Issue::Identity)?;
        if &header[..4] != b"DIRC"
            || stamp(&index, false)? != initial
            || regular(&local, "index")? != Some(initial)
            || regular(&worktree, ".git")? != Some(front)
            || regular(&local, "gitdir")? != Some(back)
            || regular(&local, "commondir")? != Some(pointer)
        {
            return Err(Issue::Identity);
        }
        idle(&local, "index.lock")?;
        let version = u32::from_be_bytes(header[4..8].try_into().map_err(|_| Issue::Identity)?);
        let identity = hash(&(
            "worktree.index.guard.v1",
            base,
            target,
            name,
            object(&root_dir)?,
            object(&worktree)?,
            object(&common)?,
            object(&members)?,
            object(&local)?,
            front,
            back,
            pointer,
            initial,
            header,
        ))?;
        Ok(Self {
            identity,
            version,
            pending: pending_operation(&local)?,
        })
    }
}

// A resolved or deliberately reset index can look clean while Git still
// owns operation-specific metadata. Include this in every guard read,
// including the final check immediately before removal. Do not open files.
fn pending_operation(local: &File) -> Result<bool> {
    let before = stamp(local, true)?;
    for (n, item) in Dir::read_from(local)
        .map_err(|_| Issue::Linkage)?
        .enumerate()
    {
        if n >= 514 {
            return Err(Issue::Limit);
        }
        let item = item.map_err(|_| Issue::Linkage)?;
        let name = item
            .file_name()
            .to_str()
            .map_err(|_| Issue::Unsupported)?
            .to_ascii_uppercase();
        if name.ends_with(".LOCK")
            || name == "SEQUENCER"
            || name == "AUTO_MERGE"
            || [
                "CHERRY_PICK_",
                "REVERT_",
                "REBASE_",
                "REBASE-",
                "MERGE_",
                "BISECT_",
            ]
            .iter()
            .any(|prefix| name.starts_with(*prefix))
        {
            return Ok(true);
        }
    }
    if stamp(local, true)? != before {
        return Err(Issue::Identity);
    }
    Ok(false)
}
