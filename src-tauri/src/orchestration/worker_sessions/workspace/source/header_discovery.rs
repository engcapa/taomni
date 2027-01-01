//! A separate owner decision precedes even opening the next header. The
//! source of a name is an already approved file, never a directory listing,
//! compiler search path or caller-supplied replacement.
use super::*;
use std::collections::BTreeSet;

#[derive(PartialEq, Eq)]
struct Candidate {
    parent: usize,
    name: String,
}

#[derive(PartialEq, Eq)]
struct Opened {
    item: Candidate,
    stamp: Stamp,
    sha: String,
}

#[derive(PartialEq, Eq)]
pub(in crate::orchestration::worker_sessions::workspace::source) struct Index {
    subscriber: String,
    epoch: u64,
    limit: u8,
    deadline: i64,
    directories: Vec<Stamp>,
    opened: Vec<Opened>,
    next: Option<Candidate>,
    digest: String,
}

#[derive(Default)]
struct Pending {
    stack: Vec<Candidate>,
    seen: BTreeSet<String>,
}

impl Pending {
    fn add(&mut self, source: &str, parent: usize, names: Vec<String>, limit: u8) -> Result<()> {
        if !(1..=8).contains(&limit)
            || self.seen.len().saturating_add(names.len()) > usize::from(limit)
        {
            return Err(denied());
        }
        for name in names.into_iter().rev() {
            path(source, &name)?;
            let normalized = name.to_ascii_lowercase();
            if [
                "token",
                "passwd",
                "authorization",
                "authkey",
                "api_key",
                "apikey",
                "cookie",
                "bearer",
            ]
            .iter()
            .any(|word| normalized.contains(*word))
                || normalized
                    .split(|c: char| !c.is_ascii_hexdigit())
                    .any(|v| v.len() >= 24)
            {
                return Err(denied());
            }
            if !self.seen.insert(normalized) {
                return Err(denied());
            }
            self.stack.push(Candidate { parent, name });
        }
        Ok(())
    }

    fn expect(&mut self, name: &str, parent: usize) -> Result<Candidate> {
        self.stack
            .pop()
            .filter(|n| n.name == name && n.parent == parent)
            .ok_or_else(denied)
    }
}

impl Index {
    pub(in crate::orchestration::worker_sessions::workspace::source) fn preview(&self) -> Value {
        let reviewed = self
            .opened
            .iter()
            .enumerate()
            .map(|(i, file)| {
                json!({"ordinal":i+1,"parent":file.item.parent,"name":file.item.name,
                "bytes":file.stamp.size,"sha256":file.sha})
            })
            .collect::<Vec<_>>();
        let next = self
            .next
            .as_ref()
            .map(|n| json!({"ordinal":self.opened.len()+1,"parent":n.parent,"name":n.name}));
        json!({"limit":self.limit,"deadline":self.deadline,"reviewed":reviewed,
            "next":next,"indexDigest":self.digest})
    }

    // This public commitment can be recomputed by the original window. The
    // non-public stamps remain on the corresponding one-time server ticket.
    fn digest(&self, input: &Input) -> Result<String> {
        let reviewed = self
            .opened
            .iter()
            .enumerate()
            .map(|(i, file)| {
                json!([
                    i + 1,
                    file.item.parent,
                    file.item.name,
                    file.stamp.size,
                    file.sha
                ])
            })
            .collect::<Vec<_>>();
        let next = self
            .next
            .as_ref()
            .map(|n| json!([self.opened.len() + 1, n.parent, n.name]));
        let query = input.query.as_ref().ok_or_else(denied)?;
        let (domain, selection) = if input.recipe.scope() == Scope::Rename {
            (
                "taomni.clangd.rename-include-index.v1",
                query.rename_selection()?,
            )
        } else {
            ("taomni.clangd.include-index.v1", query.selection())
        };
        let wire = json!([
            domain,
            self.subscriber,
            input.recipe.id(),
            input.target.base,
            input.head,
            input.relative,
            input.file.size,
            input.sha,
            selection,
            self.limit,
            self.deadline,
            reviewed,
            next
        ]);
        Ok(hex::encode(Sha256::digest(wire.to_string().as_bytes())))
    }

    pub(in crate::orchestration::worker_sessions::workspace::source) fn check(
        &self,
        input: &Input,
    ) -> Result<()> {
        let root = &input.target.worktree;
        let dev = input.file.device;
        if self.deadline <= now_ms()
            || !(1..=8).contains(&self.limit)
            || self.opened.len() > usize::from(self.limit)
            || input.project.is_some()
            || parents(root, &input.relative, dev)? != self.directories
            || member(root, &input.relative, dev)? != input.file
        {
            return Err(denied());
        }
        for file in &self.opened {
            let relative = path(&input.relative, &file.item.name)?;
            if member(root, &relative, dev)? != file.stamp {
                return Err(denied());
            }
        }
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions::workspace::source) fn authority(
        &self,
        input: &Input,
        owner: &OrchestrationService,
        access: &Access,
    ) -> Result<()> {
        if self.epoch != access.vault
            || self.deadline <= now_ms()
            || self.deadline > access.deadline
            || input.header.is_some()
            || input.recipe.scope() != access.scope
            || access.worktree.as_ref() != Some(&input.target)
        {
            return Err(denied());
        }
        owner.with_owner_subscription(&self.subscriber, || Ok(()))
    }

    fn read_confirmed(
        &self,
        input: &Input,
        new: Option<&Candidate>,
        before_open: impl Fn() -> Result<()>,
    ) -> Result<(Vec<Opened>, Option<Candidate>)> {
        self.check(input)?;
        input.check()?;
        let root = &input.target.worktree;
        let query = input.query.as_ref().ok_or_else(denied)?;
        let (_, code) = read_checked(root, &input.relative, self.epoch, Some(&input.file))?;
        if hex::encode(Sha256::digest(&*code)) != input.sha {
            return Err(denied());
        }
        let mut pending = Pending::default();
        let children = query.dependency_names(input.recipe, &code, false)?;
        pending.add(&input.relative, 0, children, self.limit)?;
        let mut size = input.file.size;
        let mut identities = BTreeSet::from([input.file.inode]);
        let mut hashes = BTreeSet::from([input.sha.clone()]);
        let mut opened = Vec::new();
        for (i, expected) in self.opened.iter().map(|m| &m.item).chain(new).enumerate() {
            let item = pending.expect(&expected.name, expected.parent)?;
            // Only names already authorized by this owner can reach member().
            let relative = path(&input.relative, &item.name)?;
            if i == self.opened.len() {
                before_open()?;
            }
            let stamp = member(root, &relative, input.file.device)?;
            size = size
                .checked_add(stamp.size)
                .filter(|v| *v <= MAX_INPUT)
                .ok_or_else(denied)?;
            if !identities.insert(stamp.inode) {
                return Err(denied());
            }
            let (_, bytes) = read_checked(root, &relative, self.epoch, Some(&stamp))?;
            let sha = hex::encode(Sha256::digest(&*bytes));
            let file = Opened { item, stamp, sha };
            if !hashes.insert(file.sha.clone())
                || self.opened.get(i).is_some_and(|prior| prior != &file)
            {
                return Err(denied());
            }
            pending.add(
                &input.relative,
                i + 1,
                query.dependency_names(input.recipe, &bytes, true)?,
                self.limit,
            )?;
            opened.push(file);
        }
        self.check(input)?;
        input.check()?;
        Ok((opened, pending.stack.pop()))
    }

    fn initial(
        input: &Input,
        subscriber: String,
        epoch: u64,
        limit: u8,
        deadline: i64,
        directories: Vec<Stamp>,
    ) -> Result<Self> {
        let mut index = Self {
            subscriber,
            epoch,
            limit,
            deadline,
            directories,
            opened: Vec::new(),
            next: None,
            digest: String::new(),
        };
        let (_, first) = index.read_confirmed(input, None, || Ok(()))?;
        index.next = Some(first.ok_or_else(denied)?);
        index.digest = index.digest(input)?;
        Ok(index)
    }

    fn matches(&self, ordinal: u8, parent: u8, name: &str) -> bool {
        self.opened.len() + 1 == usize::from(ordinal)
            && self
                .next
                .as_ref()
                .is_some_and(|n| n.parent == usize::from(parent) && n.name == name)
    }
}

impl Input {
    pub(in crate::orchestration::worker_sessions) fn discovery_deadline(&self) -> Option<i64> {
        self.discovery.as_ref().map(|index| index.deadline)
    }

    pub(in crate::orchestration::worker_sessions) fn discovery_matches(
        &self,
        subscriber: &str,
        digest: &str,
    ) -> bool {
        self.discovery.as_ref().is_some_and(|index| {
            !digest.is_empty() && index.subscriber == subscriber && index.digest == digest
        })
    }

    pub(in crate::orchestration::worker_sessions) fn discover(
        access: &Access,
        recipe: Recipe,
        relative: String,
        query: Query,
        subscriber: String,
        limit: u8,
    ) -> Result<Self> {
        if !matches!(
            access.scope,
            Scope::Definition | Scope::References | Scope::Rename
        ) || !(1..=8).contains(&limit)
            || subscriber.is_empty()
            || subscriber.len() > 128
        {
            return Err(denied());
        }
        recipe.require(access.scope, &relative)?;
        if access.scope == Scope::Rename {
            query.rename_selection()?;
        }
        let target = access.worktree.as_ref().ok_or_else(denied)?;
        let head = read_head(target)?;
        let root = &target.worktree;
        let dev = root.symlink_metadata().map_err(|_| denied())?.dev();
        let directories = parents(root, &relative, dev)?;
        let stamp = member(root, &relative, dev)?;
        let deadline = access.deadline.min(now_ms().saturating_add(180_000));
        let mut input =
            Self::capture_checked(access, recipe, relative, Some(query), None, Some(&stamp))?;
        if input.head != head {
            return Err(denied());
        }
        input.discovery = Some(Index::initial(
            &input,
            subscriber,
            access.vault,
            limit,
            deadline,
            directories,
        )?);
        input.check()?;
        Ok(input)
    }

    pub(in crate::orchestration::worker_sessions) fn discover_more(
        mut self,
        ordinal: u8,
        parent: u8,
        name: &str,
        before_open: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        let mut index = self.discovery.take().ok_or_else(denied)?;
        if !index.matches(ordinal, parent, name) || index.digest != index.digest(&self)? {
            return Err(denied());
        }
        let (opened, next) = index.read_confirmed(&self, index.next.as_ref(), before_open)?;
        if opened.len() != usize::from(ordinal) {
            return Err(denied());
        }
        index.opened = opened;
        index.next = next;
        index.digest = index.digest(&self)?;
        self.discovery = Some(index);
        self.check()?;
        Ok(self)
    }

    // Never hand a partial tree to the real language runner. Re-enter the
    // established path and compare both identities and all selected bytes.
    pub(in crate::orchestration::worker_sessions) fn resolve_discovered(
        mut self,
        access: &Access,
    ) -> Result<Self> {
        let index = self.discovery.take().ok_or_else(denied)?;
        if index.next.is_some()
            || index.opened.is_empty()
            || index.epoch != access.vault
            || index.digest != index.digest(&self)?
        {
            return Err(denied());
        }
        let (confirmed, remaining) = index.read_confirmed(&self, None, || Ok(()))?;
        if remaining.is_some() || confirmed != index.opened {
            return Err(denied());
        }
        let query = self.query.take().ok_or_else(denied)?;
        let mut names = index
            .opened
            .iter()
            .map(|f| f.item.name.clone())
            .collect::<Vec<_>>();
        // Rename always uses the read-only rename manifest, including
        // the one-header case. A pair ticket has no replacement binding.
        let selected = if access.scope == Scope::Rename {
            Self::capture_rename(
                access,
                self.recipe,
                self.relative.clone(),
                names,
                query,
                index.subscriber.clone(),
            )?
        } else if names.len() == 1 {
            Self::capture_header(
                access,
                self.recipe,
                self.relative.clone(),
                names.remove(0),
                query,
                index.subscriber.clone(),
            )?
        } else {
            Self::capture_headers(
                access,
                self.recipe,
                self.relative.clone(),
                names,
                query,
                index.subscriber.clone(),
            )?
        };
        let headers = selected.header.as_ref().ok_or_else(denied)?;
        if selected.tool != self.tool
            || selected.sandbox != self.sandbox
            || selected.file != self.file
            || selected.head != self.head
            || selected.target != self.target
            || selected.sha != self.sha
            || headers.directories != index.directories
            || headers.subscriber != index.subscriber
            || headers
                .members()
                .map(|(name, _, stamp, sha, parent)| (name, stamp, sha, parent))
                .ne(index.opened.iter().map(|f| {
                    (
                        f.item.name.as_str(),
                        &f.stamp,
                        f.sha.as_str(),
                        f.item.parent,
                    )
                }))
        {
            return Err(denied());
        }
        index.check(&selected)?;
        selected.check()?;
        Ok(selected)
    }
}

#[cfg(test)]
#[path = "header_discovery_tests.rs"]
mod tests;
