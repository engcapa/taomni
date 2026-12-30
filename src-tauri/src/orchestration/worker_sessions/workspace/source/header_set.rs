//! Capture an explicit, ordered set of header siblings. Include directives
//! can validate these choices, never add a file, a path or a compiler flag.
use super::*;
use std::collections::BTreeSet;

#[path = "header_discovery.rs"]
mod discovery;
pub(in super::super) use discovery::Index;

#[derive(PartialEq, Eq)]
pub(super) struct Extra {
    name: String,
    relative: String,
    stamp: Stamp,
    sha: String,
    parent: usize,
}

type Payload = Vec<(String, Zeroizing<Vec<u8>>)>;

fn slot(source: &str, names: &[String]) -> Result<Vec<String>> {
    if !(2..=8).contains(&names.len()) {
        return Err(denied());
    }
    let mut spellings = BTreeSet::new();
    names
        .iter()
        .map(|name| {
            if !spellings.insert(name.to_ascii_lowercase()) {
                return Err(denied());
            }
            path(source, name)
        })
        .collect()
}

fn reviewed_paths(source: &str, names: &[String], rename: bool) -> Result<Vec<String>> {
    if rename && let [one] = names {
        return Ok(vec![path(source, one)?]);
    }
    slot(source, names)
}

fn stamps(root: &Path, source: &Stamp, paths: &[String]) -> Result<Vec<Stamp>> {
    let mut size = source.size;
    let mut identities = BTreeSet::from([source.inode]);
    paths
        .iter()
        .map(|p| {
            let stamp = member(root, p, source.device)?;
            size = size
                .checked_add(stamp.size)
                .filter(|n| *n <= MAX_INPUT)
                .ok_or_else(denied)?;
            if !identities.insert(stamp.inode) {
                return Err(denied());
            }
            Ok(stamp)
        })
        .collect()
}

impl Header {
    pub(in super::super) fn multiple(&self) -> bool {
        self.rename || !self.extra.is_empty()
    }

    fn members(&self) -> impl Iterator<Item = (&str, &str, &Stamp, &str, usize)> {
        std::iter::once((
            self.name.as_str(),
            self.relative.as_str(),
            &self.stamp,
            self.sha.as_str(),
            0usize,
        ))
        .chain(self.extra.iter().map(|e| {
            (
                e.name.as_str(),
                e.relative.as_str(),
                &e.stamp,
                e.sha.as_str(),
                e.parent,
            )
        }))
    }

    pub(in super::super) fn group_preview(&self) -> Value {
        json!({"members":self.rows(),"manifestDigest":self.digest})
    }

    fn rows(&self) -> Vec<Value> {
        self.members().enumerate().map(|(i,(name,path,stamp,sha,parent))|{
            json!({"ordinal":i+1,"parent":parent,"relativePath":path,"input":format!("/review/{name}"),
                "sha256":sha,"bytes":stamp.size})
        }).collect()
    }

    pub(in super::super) fn group_identity(&self) -> Value {
        let files = self
            .members()
            .map(|(_, _, stamp, _, _)| stamp.binding())
            .collect::<Vec<_>>();
        json!([
            files,
            self.directories
                .iter()
                .map(Stamp::binding)
                .collect::<Vec<_>>(),
            self.subscriber,
            self.epoch
        ])
    }

    pub(super) fn recheck_group(&self, input: &Input) -> Result<()> {
        if !self.multiple() {
            return Ok(());
        }
        let names = self
            .members()
            .map(|(name, _, _, _, _)| name.to_owned())
            .collect::<Vec<_>>();
        let paths = reviewed_paths(&input.relative, &names, self.rename)?;
        let captured = stamps(&input.target.worktree, &input.file, &paths)?;
        for (n, (_, relative, stamp, _, parent)) in self.members().enumerate() {
            if paths[n] != relative || captured[n] != *stamp || parent > n {
                return Err(denied());
            }
        }
        Ok(())
    }
}

impl Input {
    pub(in crate::orchestration::worker_sessions) fn capture_headers(
        access: &Access,
        recipe: Recipe,
        relative: String,
        names: Vec<String>,
        query: Query,
        subscriber: String,
    ) -> Result<Self> {
        if !matches!(recipe.scope(), Scope::Definition | Scope::References) {
            return Err(denied());
        }
        Self::capture_group(access, recipe, relative, names, query, subscriber)
    }

    pub(in crate::orchestration::worker_sessions) fn capture_rename(
        access: &Access,
        recipe: Recipe,
        relative: String,
        names: Vec<String>,
        query: Query,
        subscriber: String,
    ) -> Result<Self> {
        if recipe.scope() != Scope::Rename {
            return Err(denied());
        }
        Self::capture_group(access, recipe, relative, names, query, subscriber)
    }

    fn capture_group(
        access: &Access,
        recipe: Recipe,
        relative: String,
        names: Vec<String>,
        query: Query,
        subscriber: String,
    ) -> Result<Self> {
        if access.scope != recipe.scope()
            || subscriber.is_empty()
            || subscriber.len() > 128
            || !recipe.accepts(&relative)
        {
            return Err(denied());
        }
        let rename = recipe.scope() == Scope::Rename;
        let paths = reviewed_paths(&relative, &names, rename)?;
        let mut input = Self::capture(access, recipe, relative, Some(query), None)?;
        let query = input.query.as_ref().ok_or_else(denied)?;
        let root = &input.target.worktree;
        let dev = input.file.device;
        let directories = parents(root, &input.relative, dev)?;
        if member(root, &input.relative, dev)? != input.file {
            return Err(denied());
        }
        let marks = stamps(root, &input.file, &paths)?;
        let code = input.bytes(access.vault)?;
        let mut data = Vec::with_capacity(names.len());
        for (i, p) in paths.iter().enumerate() {
            let (stamp, content) = read_file(root, p, access.vault)?;
            if stamp != marks[i] {
                return Err(denied());
            }
            data.push((names[i].clone(), content));
        }
        let links = query.verify_group(recipe, &code, &data)?;
        let mut all = data.into_iter().zip(paths).zip(marks).zip(links).map(
            |((((name, body), relative), stamp), parent)| Extra {
                name,
                relative,
                stamp,
                sha: hex::encode(Sha256::digest(&*body)),
                parent,
            },
        );
        let first = all.next().ok_or_else(denied)?;
        if first.parent != 0 {
            return Err(denied());
        }
        let mut set = Header {
            rename,
            name: first.name,
            relative: first.relative,
            stamp: first.stamp,
            sha: first.sha,
            extra: all.collect(),
            directories,
            subscriber,
            epoch: access.vault,
            receipt: OnceLock::new(),
            digest: String::new(),
        };
        // The renderer recomputes this ordered wire. No JSON object
        // ordering, path normalization or compiler-dependent encoding.
        let manifest = set
            .members()
            .enumerate()
            .map(|(i, (name, path, mark, sha, parent))| {
                json!([
                    i + 1,
                    parent,
                    path,
                    format!("/review/{name}"),
                    mark.size,
                    sha
                ])
            })
            .collect::<Vec<_>>();
        let (domain, selection) = if rename {
            (
                "taomni.public-clangd-rename-preview.v1",
                query.rename_selection()?,
            )
        } else {
            ("taomni.public-clangd-headers.v1", query.selection())
        };
        let wire = json!([
            domain,
            recipe.id(),
            input.target.base,
            input.head,
            input.relative,
            input.file.size,
            input.sha,
            selection,
            manifest
        ]);
        set.digest = hex::encode(Sha256::digest(wire.to_string().as_bytes()));
        input.header = Some(set);
        input.check()?;
        Ok(input)
    }

    pub(in crate::orchestration::worker_sessions) fn has_headers(&self) -> bool {
        self.header.as_ref().is_some_and(Header::multiple)
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn header_hashes(
        &self,
    ) -> Option<Vec<&str>> {
        let set = self.header.as_ref().filter(|h| h.multiple())?;
        Some(set.members().map(|(_, _, _, sha, _)| sha).collect())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn group_bytes(
        &self,
        source: &[u8],
    ) -> Result<Payload> {
        let set = self
            .header
            .as_ref()
            .filter(|h| h.multiple())
            .ok_or_else(denied)?;
        self.check()?;
        if self.sha != hex::encode(Sha256::digest(source)) {
            return Err(denied());
        }
        let mut data = Vec::new();
        for (name, path, stamp, sha, _) in set.members() {
            let (actual, bytes) = read_file(&self.target.worktree, path, set.epoch)?;
            if actual != *stamp || sha != hex::encode(Sha256::digest(&*bytes)) {
                return Err(denied());
            }
            data.push((name.to_owned(), bytes));
        }
        let links =
            self.query
                .as_ref()
                .ok_or_else(denied)?
                .verify_group(self.recipe, source, &data)?;
        if links
            .into_iter()
            .ne(set.members().map(|(_, _, _, _, position)| position))
        {
            return Err(denied());
        }
        self.check()?;
        Ok(data)
    }

    pub(in crate::orchestration::worker_sessions) fn confirm_headers(
        &self,
        subscriber: &str,
        digest: &str,
        approvals: &[(usize, usize, u64, &str)],
    ) -> Result<()> {
        let set = self
            .header
            .as_ref()
            .filter(|h| h.multiple())
            .ok_or_else(denied)?;
        if set.subscriber != subscriber
            || set.digest != digest
            || set.receipt.get().is_some()
            || set
                .members()
                .enumerate()
                .map(|(i, (_, _, stamp, sha, parent))| (i + 1, parent, stamp.size, sha))
                .ne(approvals.iter().copied())
        {
            return Err(denied());
        }
        self.recheck_pair()
    }

    // The original reviewer is required even for a single-header result whose
    // position-only contract allows a later main subscription to read ranges.
    pub(in crate::orchestration::worker_sessions) fn navigation_owner(
        &self,
        subscriber: &str,
        operation: &str,
        expires: i64,
    ) -> Result<()> {
        let set = self.header.as_ref().ok_or_else(denied)?;
        let receipt = set.receipt.get().ok_or_else(denied)?;
        if set.subscriber != subscriber || receipt.id != operation || receipt.expires != expires {
            return Err(denied());
        }
        Ok(())
    }

    // No caller-supplied path. The operation already rechecked the entire
    // translation unit. Reopen only this member and check its identity again.
    pub(in crate::orchestration::worker_sessions) fn navigation_member(
        &self,
        ordinal: u8,
        expected: &str,
    ) -> Result<(String, Zeroizing<Vec<u8>>)> {
        let set = self.header.as_ref().ok_or_else(denied)?;
        let (relative, stamp, sha) = if ordinal == 0 {
            (self.relative.as_str(), &self.file, self.sha.as_str())
        } else {
            let (_, relative, stamp, sha, _) = set
                .members()
                .nth(usize::from(ordinal - 1))
                .ok_or_else(denied)?;
            (relative, stamp, sha)
        };
        if sha != expected {
            return Err(denied());
        }
        self.check()?;
        let (current, bytes) = read_file(&self.target.worktree, relative, set.epoch)?;
        if current != *stamp || sha != hex::encode(Sha256::digest(&*bytes)) {
            return Err(denied());
        }
        self.check()?;
        let label = relative.rsplit('/').next().ok_or_else(denied)?;
        Ok((label.to_owned(), bytes))
    }

    pub(in crate::orchestration::worker_sessions) fn group_owner(&self, subscriber: &str) -> bool {
        self.header
            .as_ref()
            .is_some_and(|h| h.multiple() && h.subscriber == subscriber)
    }
}

#[cfg(test)]
#[path = "header_set_tests.rs"]
mod tests;
