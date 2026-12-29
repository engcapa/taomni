//! Observe direct local names only. Stay relative to the open common Git
//! directory. Packed remote and tag names are never part of the projection.
use super::super::{
    File, PACKED_LIMIT, Path, SMALL, Target, identity, oid, one_line, open_path, read, root,
};
use super::{Result, changed, fingerprint};
use crate::orchestration::{executor::EphemeralSecretFilter, search_projection};
use rustix::fs::{AtFlags, Dir, FileType, statat};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::MetadataExt,
    time::Instant,
};

const MAX_NAMES: usize = 1024;
const MAX_VISITS: usize = 2048;
const MAX_DEPTH: usize = 16;

#[derive(PartialEq, Eq)]
pub(super) struct Refs {
    pub names: Vec<String>,
    pub revision: String,
}

type Stamp = (u64, u64, i64, i64, i64, i64, u64);

fn stamp(file: &File, device: u64, directory: bool) -> Result<Stamp> {
    let m = file.metadata().map_err(|_| changed())?;
    if m.dev() != device
        || m.ino() == 0
        || m.nlink() == 0
        || if directory {
            !m.is_dir()
        } else {
            !m.is_file() || m.nlink() != 1
        }
    {
        return Err(changed());
    }
    Ok((
        m.dev(),
        m.ino(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
        m.len(),
    ))
}

fn missing(dir: &File, name: &str) -> bool {
    matches!(
        statat(dir, name, AtFlags::SYMLINK_NOFOLLOW),
        Err(rustix::io::Errno::NOENT)
    )
}

// Support a deliberately small, portable subset for disclosure. Unsupported
// or sensitive names never appear in totals or continuation parameters.
fn safe(name: &str, current: &str, filter: &EphemeralSecretFilter) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with('-')
        && !name.contains("..")
        && lower != "head"
        && (!lower.starts_with("taomni/") || name == current)
        && name.split('/').count() <= MAX_DEPTH
        && name.split('/').all(|part| {
            !part.is_empty()
                && part.len() <= 128
                && !part.starts_with('.')
                && !part.ends_with('.')
                && !part.to_ascii_lowercase().ends_with(".lock")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        })
        && !lower.split(['/', '.', '-', '_']).any(|v| {
            matches!(
                v,
                "secret"
                    | "secrets"
                    | "password"
                    | "credential"
                    | "credentials"
                    | "cookie"
                    | "bearer"
                    | "token"
                    | "vault"
            )
        })
        && !search_projection::sensitive_name(name)
        && !search_projection::restricted(name, filter)
}

fn checked_file(
    dir: &File,
    name: &str,
    dev: u64,
    limit: usize,
    inode: Option<u64>,
) -> Result<(Stamp, String)> {
    let meta = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| changed())?;
    if FileType::from_raw_mode(meta.st_mode) != FileType::RegularFile
        || meta.st_nlink != 1
        || meta.st_dev as u64 != dev
    {
        return Err(changed());
    }
    let path = Path::new(name);
    let open = || open_path(dir, path, false).map_err(|_| changed());
    let original = open()?;
    let before = stamp(&original, dev, false)?;
    if meta.st_ino as u64 != before.1 || inode.is_some_and(|v| v != before.1) {
        return Err(changed());
    }
    let value = read(dir, path, limit).map_err(|_| changed())?;
    if stamp(&original, dev, false)? != before || stamp(&open()?, dev, false)? != before {
        return Err(changed());
    }
    Ok((before, value))
}

struct Tree {
    dev: u64,
    visits: usize,
    digest: Sha256,
    deadline: Instant,
}

impl Tree {
    fn check(&self) -> Result<()> {
        if self.visits > MAX_VISITS || Instant::now() > self.deadline {
            return Err(changed());
        }
        Ok(())
    }

    fn packed(&mut self, common: &File) -> Result<BTreeMap<String, String>> {
        let mut local = BTreeMap::new();
        if !missing(common, "packed-refs.lock") {
            return Err(changed());
        }
        if missing(common, "packed-refs") {
            return Ok(local);
        }
        let (time, packed) = checked_file(common, "packed-refs", self.dev, PACKED_LIMIT, None)?;
        self.digest.update(json!(time).to_string());
        self.digest.update(Sha256::digest(packed.as_bytes()));
        if (!packed.is_empty() && !packed.ends_with('\n')) || packed.contains(['\r', '\0']) {
            return Err(changed());
        }
        let mut peelable = false;
        for (index, line) in packed.lines().enumerate() {
            self.check()?;
            if index == 0 && line.starts_with("# pack-refs with:") {
                continue;
            }
            if let Some(value) = line.strip_prefix('^') {
                if !peelable || !oid(value) {
                    return Err(changed());
                }
                peelable = false;
                continue;
            }
            let (value, reference) = line.split_once(' ').ok_or_else(changed)?;
            if !oid(value)
                || !reference.starts_with("refs/")
                || reference.contains(char::is_whitespace)
            {
                return Err(changed());
            }
            peelable = !reference.starts_with("refs/heads/");
            if let Some(name) = reference.strip_prefix("refs/heads/") {
                if name.is_empty()
                    || name.ends_with(".lock")
                    || name.starts_with('/')
                    || name.contains("//")
                    || name.contains("..")
                    || name.ends_with('/')
                    || local.insert(name.into(), value.into()).is_some()
                    || local.len() > MAX_NAMES
                {
                    return Err(changed());
                }
            }
        }
        Ok(local)
    }

    fn walk(
        &mut self,
        dir: &File,
        parent: &str,
        depth: usize,
        loose: &mut BTreeMap<String, String>,
    ) -> Result<()> {
        self.check()?;
        if depth > MAX_DEPTH {
            return Err(changed());
        }
        let before = stamp(dir, self.dev, true)?;
        self.digest.update(json!([parent, before]).to_string());
        let mut seen = BTreeMap::new();
        for entry in Dir::read_from(dir).map_err(|_| changed())? {
            let entry = entry.map_err(|_| changed())?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            self.visits += 1;
            self.check()?;
            let label = name.to_str().map_err(|_| changed())?;
            if label.ends_with(".lock") || label.len() > 255 || label.is_empty() {
                return Err(changed());
            }
            let meta = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| changed())?;
            let inode = meta.st_ino as u64;
            if meta.st_dev as u64 != self.dev || entry.ino() != inode || inode == 0 {
                return Err(changed());
            }
            let folder = match FileType::from_raw_mode(meta.st_mode) {
                FileType::RegularFile if meta.st_nlink == 1 => false,
                FileType::Directory if meta.st_nlink > 0 => true,
                _ => return Err(changed()),
            };
            if seen.insert(label.to_owned(), (inode, folder)).is_some() {
                return Err(changed());
            }
        }
        for (leaf, (inode, folder)) in seen {
            self.check()?;
            let name = if parent.is_empty() {
                leaf.clone()
            } else {
                format!("{parent}/{leaf}")
            };
            if folder {
                let enter = || open_path(dir, Path::new(&leaf), true).map_err(|_| changed());
                let child = enter()?;
                if stamp(&child, self.dev, true)?.1 != inode {
                    return Err(changed());
                }
                self.walk(&child, &name, depth + 1, loose)?;
                if stamp(&enter()?, self.dev, true)? != stamp(&child, self.dev, true)? {
                    return Err(changed());
                }
            } else {
                let (time, raw) = checked_file(dir, &leaf, self.dev, SMALL, Some(inode))?;
                let value = one_line(&raw).filter(|s| oid(s)).ok_or_else(changed)?;
                self.digest.update(json!([name, time, value]).to_string());
                if loose.insert(name, value.into()).is_some() || loose.len() > MAX_NAMES {
                    return Err(changed());
                }
            }
        }
        if stamp(dir, self.dev, true)? != before {
            return Err(changed());
        }
        Ok(())
    }
}

// The archived-registration inspector gets a single named value. Reuse
// the bounded packed parser without granting a repository-wide listing.
pub(in crate::orchestration::git_branch_read) fn registration_packed(
    common: &File,
    name: &str,
) -> Result<Option<String>> {
    let mut tree = Tree {
        dev: identity(common).map_err(|_| changed())?.0,
        visits: 0,
        digest: Sha256::new(),
        deadline: Instant::now() + std::time::Duration::from_secs(2),
    };
    let mut packed = tree.packed(common)?;
    let target = name.to_ascii_lowercase();
    for entry in packed.keys() {
        let key = entry.to_ascii_lowercase();
        if (key == target && entry != name)
            || key
                .strip_prefix(target.as_str())
                .is_some_and(|s| s.starts_with('/'))
            || target
                .strip_prefix(key.as_str())
                .is_some_and(|s| s.starts_with('/'))
        {
            return Err(changed());
        }
    }
    Ok(packed.remove(name))
}

pub(super) fn repository(path: &Path, commit: &str) -> Result<(File, String)> {
    if !oid(commit) {
        return Err(changed());
    }
    let base = root(path).map_err(|_| changed())?;
    let root_id = identity(&base).map_err(|_| changed())?;
    let common = open_path(&base, Path::new(".git"), true).map_err(|_| changed())?;
    let common_id = identity(&common).map_err(|_| changed())?;
    if common_id.0 != root_id.0 || !missing(&common, "reftable") {
        return Err(changed());
    }
    let pin = fingerprint(&json!([
        "taomni.git.branch-repository.v1",
        path,
        commit,
        root_id,
        common_id
    ]));
    Ok((common, pin))
}

pub(super) fn observe(target: &Target, pin: &str, epoch: u64, deadline: Instant) -> Result<Refs> {
    let (common, current) = repository(&target.repo, &target.base)?;
    if current != pin {
        return Err(changed());
    }
    let dev = identity(&common).map_err(|_| changed())?.0;
    let mut walk = Tree {
        dev,
        visits: 0,
        digest: Sha256::new(),
        deadline,
    };
    let mut names = walk.packed(&common)?;
    let mut loose = BTreeMap::new();
    if !missing(&common, "refs") {
        let refs = open_path(&common, Path::new("refs"), true).map_err(|_| changed())?;
        let before = stamp(&refs, dev, true)?;
        walk.digest.update(json!(before).to_string());
        if !missing(&refs, "heads") {
            let folder = open_path(&refs, Path::new("heads"), true).map_err(|_| changed())?;
            walk.walk(&folder, "", 1, &mut loose)?;
        }
        if stamp(&refs, dev, true)? != before {
            return Err(changed());
        }
    }
    // Git resolves a direct ref before its older packed value. Both sources
    // are part of the revision, including a packed value hidden by an update.
    names.extend(loose);
    walk.check()?;
    if names.len() > MAX_NAMES || !missing(&common, "packed-refs.lock") {
        return Err(changed());
    }
    let head = super::super::snapshot(target).map_err(|_| changed())?;
    if names.get(&target.branch) != Some(&head.head)
        || head.common != identity(&common).map_err(|_| changed())?
    {
        return Err(changed());
    }
    let filter = EphemeralSecretFilter::new(epoch, vec![]);
    let mut folded = BTreeSet::new();
    let mut visible = Vec::new();
    for name in names.keys() {
        if name
            .match_indices('/')
            .any(|(pos, _)| names.contains_key(&name[..pos]))
        {
            return Err(changed());
        }
        if !safe(name, &target.branch, &filter) {
            continue;
        }
        if !folded.insert(name.to_ascii_lowercase()) {
            return Err(changed());
        }
        visible.push(name.clone());
    }
    if !visible.contains(&target.branch) {
        return Err(changed());
    }
    walk.check()?;
    walk.digest.update(json!(head).to_string());
    Ok(Refs {
        names: visible,
        revision: hex::encode(walk.digest.finalize()),
    })
}
