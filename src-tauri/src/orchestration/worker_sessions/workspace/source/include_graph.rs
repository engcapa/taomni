//! Bounded multi-translation-unit include discovery. Follow only literal
//! edges from files already approved for reading. Discovery never lists
//! directories, invokes a compiler, opens a proposed name or follows links.
use super::super::language::{project_includes, public_header_name};
use super::*;
use crate::orchestration::{
    git_branch_read::selected_directory_head, usage_scan_io::open_with_parents,
};
use zeroize::Zeroize;

#[path = "include_links.rs"]
mod links;

const MAX_BYTES: u64 = 512 * 1024;

fn component(s: &str) -> bool {
    s.len() <= 64
        && s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && s.bytes()
            .all(|v| v.is_ascii_alphanumeric() || v == b'_' || v == b'-')
        && ![
            "secret",
            "token",
            "password",
            "passwd",
            "auth",
            "api_key",
            "apikey",
            "cookie",
            "private",
            "credential",
            "vault",
            "bearer",
            "vendor",
            "target",
            "node_modules",
            "build",
            "generated",
            "session",
            "ghp_",
            "github_pat_",
        ]
        .iter()
        .any(|v| s.to_ascii_lowercase().contains(*v))
        && !s
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|part| part.len() >= 24)
        && public_header_name(&format!("{s}.hpp"))
}

fn public_path(name: &str, entry: bool) -> bool {
    let (folder, leaf) = name
        .rsplit_once('/')
        .map_or((None, name), |(p, n)| (Some(p), n));
    name.len() <= 160
        && name.split('/').count() <= 5
        && folder.is_none_or(|p| p.split('/').all(component))
        && leaf.rsplit_once('.').is_some_and(|(stem, extension)| {
            component(stem)
                && if entry {
                    extension == "cpp"
                } else {
                    public_header_name(leaf)
                }
        })
}

fn resolve(parent: &str, name: &str) -> Result<String> {
    let child = parent
        .rsplit_once('/')
        .map_or_else(|| name.to_owned(), |(base, _)| format!("{base}/{name}"));
    if !public_path(&child, false) {
        return Err(denied());
    }
    Ok(child)
}

// A case-folded collision is ambiguous even for an unopened directory.
// Headers get their ordinal at first encounter, in source/include order.
fn number(paths: &mut Vec<String>, path: String, entries: usize, limit: u8) -> Result<u8> {
    for (i, other) in paths.iter().enumerate() {
        if *other == path {
            if i < entries {
                return Err(denied());
            }
            return Ok((i + 1) as u8);
        }
        for (a, b) in path.split('/').zip(other.split('/')) {
            if a != b {
                if a.eq_ignore_ascii_case(b) {
                    return Err(denied());
                }
                break;
            }
        }
    }
    if paths.len() >= entries + usize::from(limit) {
        return Err(denied());
    }
    paths.push(path);
    Ok(paths.len() as u8)
}

struct Node {
    // Holding every traversed directory and the file descriptor prevents
    // inode reuse across the approval, publication and single claim.
    pins: Vec<File>,
    parents: Vec<Stamp>,
    stamp: Stamp,
    sha: String,
    once: bool,
}

impl Node {
    fn same(&self, current: &Self) -> bool {
        self.parents == current.parents
            && self.stamp == current.stamp
            && self.sha == current.sha
            && self.once == current.once
    }

    fn pinned(&self) -> bool {
        self.pins.len() == self.parents.len() + 1
            && self
                .pins
                .iter()
                .zip(self.parents.iter().chain([&self.stamp]))
                .all(|(pin, stamp)| pin.metadata().is_ok_and(|meta| Stamp::new(meta) == *stamp))
    }

    fn read(
        root: &Path,
        name: &str,
        dev: u64,
        vault: u64,
        remaining: u64,
        header_file: bool,
        previous: Option<&Self>,
    ) -> Result<(Self, Vec<String>)> {
        let parents = header::parents(root, name, dev)?;
        let stamp = header::member(root, name, dev)?;
        if stamp.size > remaining
            || previous
                .is_some_and(|old| !old.pinned() || old.parents != parents || old.stamp != stamp)
        {
            return Err(denied());
        }
        let mut pins = Vec::with_capacity(parents.len() + 1);
        let file = open_with_parents(root, &root.join(name), |directory| {
            pins.push(directory.try_clone()?);
            Ok(())
        })
        .map_err(|_| denied())?;
        pins.push(file);
        let mut node = Self {
            pins,
            parents,
            stamp,
            sha: String::new(),
            once: false,
        };
        if !node.pinned() {
            return Err(denied());
        }
        let (_, bytes) = read_checked(root, name, vault, Some(&node.stamp))?;
        node.sha = hex::encode(Sha256::digest(&*bytes));
        node.once = header_file
            && (bytes.starts_with(b"#pragma once\n") || bytes.starts_with(b"#pragma once\r\n"));
        if !node.pinned()
            || previous.is_some_and(|old| !node.same(old))
            || node.parents != header::parents(root, name, dev)?
            || node.stamp != header::member(root, name, dev)?
        {
            return Err(denied());
        }
        let direct = project_includes(&bytes, header_file, |s| public_path(s, false))?
            .into_iter()
            .map(|s| resolve(name, s))
            .collect::<Result<Vec<_>>>()?;
        Ok((node, direct))
    }
}

pub(in crate::orchestration::worker_sessions) struct Index {
    head: [u8; 32],
    entries: usize,
    maximum: u8,
    paths: Vec<String>,
    opened: Vec<Node>,
    links: Vec<Vec<u8>>,
    impacts: Vec<Vec<u8>>,
}

impl Drop for Index {
    fn drop(&mut self) {
        self.paths.zeroize()
    }
}

impl Index {
    pub(in crate::orchestration::worker_sessions) fn begin(
        target: &Target,
        vault: u64,
        entries: Vec<String>,
        maximum: u8,
        before_new: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        if !(2..=4).contains(&entries.len())
            || !(1..=8).contains(&maximum)
            || !entries.iter().all(|name| public_path(name, true))
        {
            return Err(denied());
        }
        let mut approved = Vec::new();
        for name in &entries {
            number(&mut approved, name.to_owned(), entries.len(), maximum)?;
        }
        Self::capture(target, vault, &entries, maximum, None, false, before_new)
    }

    fn capture(
        target: &Target,
        vault: u64,
        entries: &[String],
        maximum: u8,
        prior: Option<&Self>,
        advance: bool,
        before_new: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        let head = selected_directory_head(target)?;
        let root = &target.worktree;
        let dev = root.symlink_metadata().map_err(|_| denied())?.dev();
        let count = entries.len();
        let authorized = prior.map_or(count, |p| p.opened.len());
        if prior.is_some_and(|p| head != p.head || p.opened.iter().any(|n| !n.pinned())) {
            return Err(denied());
        }
        let mut remaining = MAX_BYTES;
        let mut paths = entries.to_vec();
        let mut opened = Vec::new();
        let mut links = Vec::new();
        for i in 0..authorized + usize::from(advance) {
            if prior.is_none() {
                before_new()?;
            }
            if i == authorized {
                // No newly discovered file can be opened while replaying a
                // stale prefix or before the exact original owner is checked.
                let old = prior.ok_or_else(denied)?;
                if paths != old.paths
                    || links != old.links
                    || old.opened.iter().any(|n| !n.pinned())
                    || head != selected_directory_head(target)?
                {
                    return Err(denied());
                }
                before_new()?;
            }
            let name = paths.get(i).ok_or_else(denied)?;
            let (node, children) = Node::read(
                root,
                name,
                dev,
                vault,
                remaining,
                i >= count,
                prior.and_then(|old| old.opened.get(i)),
            )?;
            remaining -= node.stamp.size;
            opened.push(node);
            let mut row = Vec::new();
            for child in children {
                let ordinal = number(&mut paths, child, count, maximum)?;
                if row.contains(&ordinal) {
                    return Err(denied());
                }
                row.push(ordinal);
            }
            links.push(row);
        }
        if head != selected_directory_head(target)?
            || opened.iter().any(|n| !n.pinned())
            || prior.is_some_and(|p| !advance && (p.paths != paths || p.links != links))
        {
            return Err(denied());
        }
        let impacts = links::impacts(count, &links, paths.len(), &opened)?;
        Ok(Self {
            head,
            entries: count,
            maximum,
            paths,
            opened,
            links,
            impacts,
        })
    }

    pub(in crate::orchestration::worker_sessions) fn check(
        &self,
        target: &Target,
        vault: u64,
    ) -> Result<()> {
        Self::capture(
            target,
            vault,
            &self.paths[..self.entries],
            self.maximum,
            Some(self),
            false,
            || Ok(()),
        )?;
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions) fn advance(
        &self,
        target: &Target,
        vault: u64,
        ordinal: u8,
        path: &str,
        before_new: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        if usize::from(ordinal) != self.opened.len() + 1
            || self.paths.get(self.opened.len()).map(String::as_str) != Some(path)
        {
            return Err(denied());
        }
        Self::capture(
            target,
            vault,
            &self.paths[..self.entries],
            self.maximum,
            Some(self),
            true,
            before_new,
        )
    }

    pub(in crate::orchestration::worker_sessions) fn entry_review(&self) -> bool {
        self.opened.len() == self.entries
    }
    pub(in crate::orchestration::worker_sessions) fn complete(&self) -> bool {
        self.opened.len() == self.paths.len()
    }

    pub(in crate::orchestration::worker_sessions) fn view(&self) -> Value {
        let files = self
            .opened
            .iter()
            .zip(&self.paths)
            .map(|(n, name)| {
                json!({
                    "relative":name, "bytes":n.stamp.size, "sha256":n.sha
                })
            })
            .collect::<Vec<_>>();
        json!({"entries":self.entries,"maximum":self.maximum,"files":files,
           "pending":&self.paths[self.opened.len()..],"links":self.links,"impacts":self.impacts})
    }

    pub(in crate::orchestration::worker_sessions) fn binding(&self) -> Value {
        let ids = self
            .opened
            .iter()
            .map(|n| {
                json!([
                    n.stamp.binding(),
                    n.parents.iter().map(Stamp::binding).collect::<Vec<_>>()
                ])
            })
            .collect::<Vec<_>>();
        json!([self.head, ids, self.view()])
    }

    pub(in crate::orchestration::worker_sessions) fn result(&self, id: &str) -> Result<Value> {
        if !self.complete() {
            return Err(denied());
        }
        Ok(
            json!({"action":crate::orchestration::worker_sessions::INCLUDE_GRAPH,
            "operationId":id,"entries":self.entries,"links":self.links,"impacts":self.impacts}),
        )
    }
}
