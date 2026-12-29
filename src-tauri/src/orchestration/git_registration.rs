//! Confirm the absence of one original checkout *name* while its exact
//! registered directory still exists. No checkout content, hooks or Git
//! process. Never infer global absence, successful removal or free ownership.
use super::super::listing::registration_packed;
use super::*;
use std::collections::BTreeMap;

#[path = "git_registration_refs.rs"]
mod heads;
#[path = "git_registration_presence.rs"]
mod presence;
pub(in crate::orchestration) use presence::{Available, Compared, Linked};

const LIMIT: usize = 512;

pub(in crate::orchestration) struct Registration {
    parent: File,
    common: File,
    dirs: File,
    local: File,
    target: String,
    original_inode: u64,
    branch_dir: Option<File>,
    pub stamp: String,
    pub locked: bool,
}

pub(in crate::orchestration) struct Witness {
    peers: BTreeMap<String, String>,
    heads: BTreeMap<String, String>,
    pub stamp: String,
}

fn component(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 255
        && !label.starts_with('.')
        && !label.contains("..")
        && !label.ends_with('.')
        && !label.to_ascii_lowercase().ends_with(".lock")
        && label
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

fn reference(head: &str, branch: &str) -> Result<()> {
    if oid(head) {
        return Ok(());
    }
    let value = head
        .strip_prefix("ref: refs/heads/")
        .ok_or(Issue::Unsupported)?;
    if value.len() > 256 || value.split('/').count() > 16 || !value.split('/').all(component) {
        return Err(Issue::Unsupported);
    }
    if value.eq_ignore_ascii_case(branch) {
        return Err(Issue::Conflict);
    }
    Ok(())
}

fn absence(parent: &File, leaf: &str, original_inode: u64) -> Result<()> {
    match statat(parent, leaf, AtFlags::SYMLINK_NOFOLLOW) {
        Err(rustix::io::Errno::NOENT) => Ok(()),
        Ok(v)
            if FileType::from_raw_mode(v.st_mode) == FileType::Directory
                && v.st_ino as u64 == original_inode
                && v.st_dev as u64 == stamp(parent, true)?.0 =>
        {
            Err(Issue::Partial)
        }
        Ok(_) => Err(Issue::Identity),
        Err(_) => Err(Issue::Offline),
    }
}

fn same_device(file: &File, dev: u64) -> Result<Stamp> {
    let meta = stamp(file, true)?;
    if meta.0 != dev || meta.7 & 0o002 != 0 {
        return Err(Issue::Identity);
    }
    Ok(meta)
}

fn member(dir: &File, name: &str, dev: u64) -> Result<Option<Stamp>> {
    let info = regular(dir, name)?;
    if info.is_some_and(|m| m.0 != dev || m.7 & 0o002 != 0) {
        return Err(Issue::UnsafeEntry);
    }
    Ok(info)
}

fn required(dir: &File, name: &str, dev: u64) -> Result<Stamp> {
    member(dir, name, dev)?.ok_or(Issue::Linkage)
}

fn admin(dir: &File, dev: u64) -> Result<String> {
    for key in [
        "index.lock",
        "HEAD.lock",
        "gitdir.lock",
        "commondir.lock",
        "locked.lock",
    ] {
        idle(dir, key)?;
    }
    hash(&(
        same_device(dir, dev)?,
        required(dir, "HEAD", dev)?,
        required(dir, "gitdir", dev)?,
        required(dir, "commondir", dev)?,
        member(dir, "locked", dev)?,
        member(dir, "index", dev)?,
    ))
}

// No replacement object may stand at the authorized name. The retired
// object itself cannot be opened. Its original device must still match
// the original parent, including for a checkout on a separate volume.
fn missing_inode(value: &str, parent: Stamp) -> Result<u64> {
    let (dev, id) = value.split_once(':').ok_or(Issue::Identity)?;
    let inode = id.parse::<u64>().map_err(|_| Issue::Identity)?;
    if inode == 0 || inode == parent.1 || dev != parent.0.to_string() || inode.to_string() != id {
        return Err(Issue::Identity);
    }
    Ok(inode)
}

fn branch_path(common: &File, branch: &str, dev: u64) -> Result<(Option<File>, String)> {
    let (path, name) = branch.rsplit_once('/').unwrap_or(("", branch));
    let mut dirs = Vec::new();
    let mut folder = common.try_clone().map_err(|_| Issue::Identity)?;
    for part in ["refs", "heads"]
        .into_iter()
        .chain(path.split('/').filter(|s| !s.is_empty()))
    {
        let Some(child) = subdir(&folder, part)? else {
            return Ok((None, hash(&dirs)?));
        };
        dirs.push(same_device(&child, dev)?);
        folder = child;
    }
    idle(&folder, &format!("{name}.lock"))?;
    let value = member(&folder, name, dev)?;
    Ok((Some(folder), hash(&(dirs, value))?))
}

impl Anchor<'_> {
    fn local_tip(&self, common: &File, branch_dir: Option<&File>) -> Result<()> {
        let packed = registration_packed(common, self.branch).map_err(|_| Issue::Linkage)?;
        if packed.as_ref().is_some_and(|value| value != self.head) {
            return Err(Issue::Identity);
        }
        let leaf = self.branch.rsplit('/').next().ok_or(Issue::Unsupported)?;
        let loose = match branch_dir {
            Some(folder) if regular(folder, leaf)?.is_some() => Some(link(folder, leaf)?.0),
            _ => None,
        };
        if loose.or(packed).as_deref() != Some(self.head) {
            return Err(Issue::Identity);
        }
        Ok(())
    }

    fn registration_shape(&self) -> Result<Registration> {
        absolute(self.repo)?;
        absolute(self.checkout)?;
        if self.common != self.repo.join(".git")
            || self.repo.starts_with(self.checkout)
            || self.checkout.starts_with(self.repo)
            || !oid(self.head)
            || !component(self.admin)
            || self.branch.split('/').count() > 16
            || !self.branch.split('/').all(component)
            || !(self.branch.starts_with("taomni/") || self.branch.starts_with("race/"))
        {
            return Err(Issue::Unsupported);
        }
        let parent =
            root(self.checkout.parent().ok_or(Issue::Unsupported)?).map_err(|_| Issue::Offline)?;
        let repo = root(self.repo).map_err(|_| Issue::Offline)?;
        let common = subdir(&repo, ".git")?.ok_or(Issue::Offline)?;
        let leaf = self
            .checkout
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| component(s))
            .ok_or(Issue::Unsupported)?;
        if object(&repo)? != self.repo_id
            || object(&parent)? != self.parent_id
            || hash(&(self.common, object(&common)?))? != self.common_digest
        {
            return Err(Issue::Identity);
        }
        let parent_stamp = stamp(&parent, true)?;
        if parent_stamp.7 & 0o002 != 0 {
            return Err(Issue::UnsafeEntry);
        }
        let original_inode = missing_inode(self.checkout_id, parent_stamp)?;
        absence(&parent, leaf, original_inode)?;
        let dirs = subdir(&common, "worktrees")?.ok_or(Issue::Missing)?;
        let local = subdir(&dirs, self.admin)?.ok_or(Issue::Missing)?;
        let dev = stamp(&common, true)?.0;
        if object(&local)? != self.admin_id
            || [self.repo_id, self.admin_id, self.parent_id].contains(&self.checkout_id)
            || [object(&common)?, object(&dirs)?]
                .iter()
                .any(|id| id == self.checkout_id)
        {
            return Err(Issue::Identity);
        }
        idle(&common, "reftable").map_err(|_| Issue::Unsupported)?;
        for name in [
            "HEAD.lock",
            "packed-refs.lock",
            "index.lock",
            "worktrees.lock",
        ] {
            idle(&common, name)?;
        }
        let (branch_dir, reference) = branch_path(&common, self.branch, dev)?;
        let locked = member(&local, "locked", dev)?.is_some();
        let proof = hash(&(
            "taomni.git.registration.v1",
            self.repo,
            self.checkout,
            self.checkout_id,
            parent_stamp,
            same_device(&repo, dev)?,
            same_device(&common, dev)?,
            same_device(&dirs, dev)?,
            required(&common, "HEAD", dev)?,
            member(&common, "packed-refs", dev)?,
            self.admin,
            admin(&local, dev)?,
            self.branch,
            self.head,
            reference,
            locked,
        ))?;
        Ok(Registration {
            parent,
            common,
            dirs,
            local,
            original_inode,
            target: leaf.to_owned(),
            branch_dir,
            stamp: proof,
            locked,
        })
    }

    pub fn registration(&self) -> Result<Registration> {
        let evidence = self.registration_shape()?;
        reference(&link(&evidence.common, "HEAD")?.0, self.branch)?;
        let reverse = format!("{}/.git", absolute(self.checkout)?);
        if link(&evidence.local, "gitdir")?.0 != reverse
            || link(&evidence.local, "commondir")?.0 != "../.."
            || link(&evidence.local, "HEAD")?.0 != format!("ref: refs/heads/{}", self.branch)
        {
            return Err(Issue::Linkage);
        }
        self.local_tip(&evidence.common, evidence.branch_dir.as_ref())?;
        evidence.current(self)?;
        Ok(evidence)
    }
}

impl Registration {
    pub fn current(&self, anchor: &Anchor<'_>) -> Result<()> {
        if anchor.registration_shape()?.stamp != self.stamp {
            return Err(Issue::Identity);
        }
        absence(&self.parent, &self.target, self.original_inode)
    }

    // Only direct names and inodes of this Run's parent are needed.
    // Never open a sibling checkout or follow any of its links.
    fn parent_entries(&self, check: &mut impl FnMut() -> bool) -> Result<()> {
        let mut count = 0;
        for entry in Dir::read_from(&self.parent).map_err(|_| Issue::Offline)? {
            let entry = entry.map_err(|_| Issue::Offline)?;
            let label = entry.file_name();
            if matches!(label.to_bytes(), b"." | b"..") {
                continue;
            }
            if !check() {
                return Err(Issue::Interrupted);
            }
            count += 1;
            if count > LIMIT {
                return Err(Issue::Limit);
            }
            if entry.ino() == 0
                || entry.ino() == self.original_inode
                || label
                    .to_bytes()
                    .eq_ignore_ascii_case(self.target.as_bytes())
            {
                return Err(Issue::Conflict);
            }
        }
        Ok(())
    }

    pub fn verify(&self, anchor: &Anchor<'_>, check: &mut impl FnMut() -> bool) -> Result<Witness> {
        self.current(anchor)?;
        self.parent_entries(check)?;
        let witness = Witness::capture(
            anchor,
            &self.common,
            Some(&self.dirs),
            &self.stamp,
            true,
            check,
        )?;
        witness.recheck(anchor, self)?;
        Ok(witness)
    }
}

impl Witness {
    fn capture(
        anchor: &Anchor<'_>,
        common: &File,
        locations: Option<&File>,
        proof: &str,
        registered: bool,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let target = absolute(anchor.checkout)?.to_lowercase() + "/.git";
        let dev = stamp(common, true)?.0;
        let mut found = false;
        let mut peers = BTreeMap::new();
        let mut reverse = BTreeMap::new();
        let mut heads = BTreeMap::new();
        heads::aliases(common, anchor.branch, check)?;
        heads::inspect(
            &mut heads,
            common,
            dev,
            &link(common, "HEAD")?.0,
            anchor.branch,
        )?;
        if let Some(dirs) = locations {
            for raw in Dir::read_from(dirs).map_err(|_| Issue::Linkage)? {
                let item = raw.map_err(|_| Issue::Linkage)?;
                let name = item.file_name();
                if matches!(name.to_bytes(), b"." | b"..") {
                    continue;
                }
                if !check() {
                    return Err(Issue::Interrupted);
                }
                if peers.len() + usize::from(found) >= LIMIT {
                    return Err(Issue::Limit);
                }
                let name = name.to_str().map_err(|_| Issue::Unsupported)?;
                if !component(name) {
                    return Err(Issue::Unsupported);
                }
                let dir = subdir(dirs, name)?.ok_or(Issue::Identity)?;
                let before = same_device(&dir, dev)?;
                if item.ino() != before.1 {
                    return Err(Issue::Identity);
                }
                if !registered
                    && (name.eq_ignore_ascii_case(anchor.admin) || object(&dir)? == anchor.admin_id)
                {
                    return Err(Issue::Conflict);
                }
                if name == anchor.admin {
                    if found || object(&dir)? != anchor.admin_id {
                        return Err(Issue::Identity);
                    }
                    found = true;
                    continue;
                }
                if name.eq_ignore_ascii_case(anchor.admin) {
                    return Err(Issue::Conflict);
                }
                let prior = admin(&dir, dev)?;
                let path = link(&dir, "gitdir")?.0;
                if link(&dir, "commondir")?.0 != "../.." || !path.ends_with("/.git") {
                    return Err(Issue::Linkage);
                }
                heads::inspect(
                    &mut heads,
                    common,
                    dev,
                    &link(&dir, "HEAD")?.0,
                    anchor.branch,
                )?;
                let folded = absolute(Path::new(&path))?.to_lowercase();
                if folded == target || reverse.insert(folded, ()).is_some() {
                    return Err(Issue::Conflict);
                }
                if admin(&dir, dev)? != prior || peers.insert(name.to_owned(), prior).is_some() {
                    return Err(Issue::Identity);
                }
            }
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        if registered != found {
            return Err(Issue::Identity);
        }
        let witness = Witness {
            stamp: hash(&("taomni.registration.peers.v1", proof, &peers, &heads))?,
            heads,
            peers,
        };
        Ok(witness)
    }

    // Metadata only at publication. A peer HEAD can change in place
    // without changing the timestamp of its containing directory.
    pub fn recheck(&self, anchor: &Anchor<'_>, source: &Registration) -> Result<()> {
        source.current(anchor)?;
        self.stable(
            &source.common,
            Some(&source.dirs),
            std::time::Instant::now(),
        )?;
        source.current(anchor)
    }

    fn stable(
        &self,
        common: &File,
        locations: Option<&File>,
        started: std::time::Instant,
    ) -> Result<()> {
        let dev = stamp(common, true)?.0;
        // Bound repeated metadata walks in the last writer transaction as
        // well as the preflight. No progress is committed on interruption.
        let budget = || {
            if started.elapsed() >= std::time::Duration::from_secs(2) {
                Err(Issue::Limit)
            } else {
                Ok(())
            }
        };
        for (name, prior) in &self.peers {
            budget()?;
            let dir = subdir(locations.ok_or(Issue::Identity)?, name)?.ok_or(Issue::Identity)?;
            if admin(&dir, dev)? != *prior {
                return Err(Issue::Identity);
            }
        }
        for (branch, prior) in &self.heads {
            budget()?;
            if branch_path(common, branch, dev)?.1 != *prior {
                return Err(Issue::Identity);
            }
        }
        budget()
    }
}
