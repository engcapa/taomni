//! Only an explicit owner review can reach this bounded, read-only scan.
//! File names, contents, modes and device IDs stay out of all IPC responses.
use super::*;
use std::{collections::BTreeMap, io::Read};

pub(in crate::orchestration) const MAX_ENTRIES: usize = 128;
pub(in crate::orchestration) const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 12;

#[derive(Default)]
struct Walker {
    entries: BTreeMap<String, (bool, Stamp)>,
    files: BTreeMap<String, String>,
    blobs: index::Rows,
    total: u64,
    compare_tree: bool,
    metadata_only: bool,
    omitted: usize,
}

pub(in crate::orchestration) struct Sample {
    pub files: usize,
    pub bytes: u64,
    pub content: String,
    pub metadata: String,
    pub tree: Option<String>,
    pub omitted: usize,
    pub(super) blobs: index::Rows,
    entries: BTreeMap<String, (bool, Stamp)>,
}

impl Sample {
    // No payload reads at publication. A moved file, same-length edit,
    // recreated directory or relinked path must invalidate the decision.
    pub fn stable_check(&self, probe: &Probe, check: &mut impl FnMut() -> bool) -> Result<()> {
        self.stable(&probe.checkout, check)
    }

    pub fn recheck(&self, probe: &Probe) -> Result<()> {
        self.stable(&probe.checkout, &mut || true)
    }

    pub(super) fn stable(&self, checkout: &File, check: &mut impl FnMut() -> bool) -> Result<()> {
        for (relative, (folder, prior)) in &self.entries {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let handle =
                open_path(checkout, Path::new(relative), *folder).map_err(|_| Issue::Identity)?;
            if stamp(&handle, *folder)? != *prior {
                return Err(Issue::Identity);
            }
        }
        Ok(())
    }
}

impl Probe {
    // Optional extra evidence during an authorized checkpoint. Record
    // identities only. No checkout contents are read in this pass.
    pub(super) fn inventory(&self, check: &mut impl FnMut() -> bool) -> Result<String> {
        let mut scan = Walker {
            metadata_only: true,
            ..Default::default()
        };
        scan.visit(&self.checkout, "", 0, check)?;
        if scan.entries.values().any(|(_, m)| m.7 & 0o7022 != 0) {
            return Err(Issue::UnsafeEntry);
        }
        hash(&scan.entries)
    }

    pub fn sample_tree(&self, head: &str, check: &mut impl FnMut() -> bool) -> Result<Sample> {
        walk(&self.checkout, head, check, true)
    }

    pub fn sample(&self, head: &str, check: &mut impl FnMut() -> bool) -> Result<Sample> {
        sample(&self.checkout, head, check)
    }
}

pub(super) fn sample(
    checkout: &File,
    head: &str,
    check: &mut impl FnMut() -> bool,
) -> Result<Sample> {
    walk(checkout, head, check, false)
}

fn walk(
    checkout: &File,
    head: &str,
    check: &mut impl FnMut() -> bool,
    compare_tree: bool,
) -> Result<Sample> {
    let mut state = Walker {
        compare_tree,
        ..Default::default()
    };
    let tree = state.visit(checkout, "", 0, check)?.map(hex::encode);
    // Match the original worktree fingerprint only in its clean-status
    // form. Never invoke Git status or an index/filter while inspecting
    // a quarantined tree. A mismatch is inconclusive, not permission.
    let mut digest = Sha256::new();
    digest.update(head.as_bytes());
    digest.update(b"\0\0");
    for (path, content) in &state.files {
        digest.update(path.as_bytes());
        digest.update(b":");
        let length = state.entries.get(path).ok_or(Issue::Identity)?.1.2;
        digest.update(length.to_le_bytes());
        digest.update(b":");
        digest.update(content.as_bytes());
        digest.update(b"\n");
    }
    let sample = Sample {
        files: state.files.len(),
        bytes: state.total,
        content: hex::encode(digest.finalize()),
        metadata: hash(&state.entries)?,
        tree,
        omitted: state.omitted,
        entries: state.entries,
        blobs: state.blobs,
    };
    if !check() {
        return Err(Issue::Interrupted);
    }
    sample.stable(checkout, check)?;
    Ok(sample)
}

impl Walker {
    fn visit(
        &mut self,
        dir: &File,
        prefix: &str,
        depth: usize,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Option<tree::Oid>> {
        let mut tree = self.compare_tree.then(tree::Tree::default);
        if depth > MAX_DEPTH {
            return Err(Issue::Limit);
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        let before = stamp(dir, true)?;
        let mut pointer = false;
        for raw in Dir::read_from(dir).map_err(|_| Issue::UnsafeEntry)? {
            let item = raw.map_err(|_| Issue::UnsafeEntry)?;
            let leaf = item.file_name();
            if matches!(leaf.to_bytes(), b"." | b"..") {
                continue;
            }
            if !check() {
                return Err(Issue::Interrupted);
            }
            let name = leaf.to_str().map_err(|_| Issue::UnsafeEntry)?;
            if name == ".git" && depth == 0 && !pointer {
                pointer = true;
                continue;
            }
            if name.eq_ignore_ascii_case(".git")
                || name.is_empty()
                || name.contains('\\')
                || name.chars().any(char::is_control)
            {
                return Err(Issue::UnsafeEntry);
            }
            let path = if depth == 0 {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if path.len() > 4096 || self.entries.len() >= MAX_ENTRIES {
                return Err(Issue::Limit);
            }
            let meta = statat(dir, leaf, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| Issue::Identity)?;
            if meta.st_dev as u64 != before.0 || meta.st_ino as u64 != item.ino() {
                return Err(Issue::Identity);
            }
            let folder = match FileType::from_raw_mode(meta.st_mode) {
                FileType::RegularFile if meta.st_nlink == 1 => false,
                FileType::Directory if meta.st_nlink > 0 => true,
                _ => return Err(Issue::UnsafeEntry),
            };
            let open = || open_path(dir, Path::new(name), folder).map_err(|_| Issue::UnsafeEntry);
            let mut file = open()?;
            let mark = stamp(&file, folder)?;
            if mark.0 != before.0
                || mark.1 != item.ino()
                || self.entries.insert(path.clone(), (folder, mark)).is_some()
            {
                return Err(Issue::Identity);
            }
            let object = if folder {
                self.visit(&file, &path, depth + 1, check)?
            } else if self.metadata_only {
                self.total = self
                    .total
                    .checked_add(mark.2)
                    .filter(|n| *n <= MAX_BYTES)
                    .ok_or(Issue::Limit)?;
                None
            } else {
                self.total = self
                    .total
                    .checked_add(mark.2)
                    .filter(|n| *n <= MAX_BYTES)
                    .ok_or(Issue::Limit)?;
                let (content, id) = read_content(&mut file, mark.2, check, self.compare_tree)?;
                if let Some(oid) = id {
                    let mode = if mark.7 & 0o100 == 0 {
                        0o100644
                    } else {
                        0o100755
                    };
                    self.blobs.insert(path.clone(), (mode, oid));
                }
                self.files.insert(path, content);
                id
            };
            if let Some(tree) = tree.as_mut() {
                match object {
                    Some(id) => tree.insert(name, mark.7, folder, id)?,
                    None if folder => self.omitted += 1,
                    _ => return Err(Issue::Identity),
                }
            }
            if stamp(&file, folder)? != mark || stamp(&open()?, folder)? != mark {
                return Err(Issue::Identity);
            }
        }
        if (depth == 0 && !pointer) || stamp(dir, true)? != before {
            return Err(Issue::Identity);
        }
        Ok(tree.and_then(|t| t.finish(depth == 0)))
    }
}

fn read_content(
    file: &mut File,
    expected: u64,
    check: &mut impl FnMut() -> bool,
    compare_tree: bool,
) -> Result<(String, Option<tree::Oid>)> {
    let mut blob = compare_tree.then(|| tree::blob(expected));
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 65536];
    let mut total = 0u64;
    loop {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let received = file.read(&mut buffer).map_err(|_| Issue::UnsafeEntry)?;
        if received == 0 {
            break;
        }
        total += received as u64;
        if total > expected {
            return Err(Issue::Identity);
        }
        digest.update(&buffer[..received]);
        if let Some(blob) = &mut blob {
            blob.update(&buffer[..received]);
        }
    }
    if total != expected {
        return Err(Issue::Identity);
    }
    Ok((
        hex::encode(digest.finalize()),
        blob.map(|v| v.finalize().into()),
    ))
}
