//! Explicit two-file mode. No directory search, compilation database,
//! command-line include path, source rewrite or dependency discovery.
use super::super::language::{self, Query};
use super::*;
use crate::orchestration::worker_sessions::{
    OrchestrationService, OrchestrationStore, Scope, now_ms,
};
use std::sync::OnceLock;
#[path = "header_set.rs"]
mod set;
pub(super) use set::Index;

#[derive(PartialEq, Eq)]
struct Receipt {
    id: String,
    created: i64,
    expires: i64,
}

#[derive(PartialEq, Eq)]
pub(super) struct Header {
    name: String,
    extra: Vec<set::Extra>,
    rename: bool,
    relative: String,
    sha: String,
    stamp: Stamp,
    directories: Vec<Stamp>,
    digest: String,
    subscriber: String,
    epoch: u64,
    receipt: OnceLock<Receipt>,
}

fn path(source: &str, name: &str) -> Result<String> {
    if !language::public_header_name(name) {
        return Err(denied());
    }
    let relative = source
        .rsplit_once('/')
        .map_or_else(|| name.to_owned(), |(folder, _)| format!("{folder}/{name}"));
    if relative.len() > 512 || relative == source {
        return Err(denied());
    }
    Ok(relative)
}

fn require(meta: &Metadata, dev: u64, directory: bool) -> Result<()> {
    // SAFETY: geteuid obtains the local process's effective owner.
    if meta.uid() != unsafe { libc::geteuid() }
        || meta.dev() != dev
        || meta.mode() & 0o6022 != 0
        || if directory {
            !meta.is_dir()
        } else {
            !meta.is_file() || meta.nlink() != 1
        }
    {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn parents(root: &Path, source: &str, dev: u64) -> Result<Vec<Stamp>> {
    let mut current = root.to_path_buf();
    let mut result = Vec::new();
    for piece in std::iter::once("").chain(source.split('/').take(source.matches('/').count())) {
        if !piece.is_empty() {
            current.push(piece);
        }
        let info = current.symlink_metadata().map_err(|_| denied())?;
        require(&info, dev, true)?;
        result.push(Stamp::new(info));
    }
    Ok(result)
}

pub(super) fn member(root: &Path, relative: &str, dev: u64) -> Result<Stamp> {
    let file = open_log(root, &root.join(relative)).map_err(|_| denied())?;
    let stamp = Stamp::file(&file)?;
    let meta = file.metadata().map_err(|_| denied())?;
    require(&meta, dev, false)?;
    if stamp.size > 128 * 1024 || stamp != Stamp::new(meta) {
        return Err(denied());
    }
    Ok(stamp)
}

impl Header {
    pub(super) fn preview(&self) -> Value {
        json!({"relativePath":self.relative,"input":format!("/review/{}",self.name),
            "bytes":self.stamp.size,"sha256":self.sha,"manifestDigest":self.digest})
    }

    pub(super) fn identity(&self) -> Value {
        json!([
            self.stamp.binding(),
            self.directories
                .iter()
                .map(Stamp::binding)
                .collect::<Vec<_>>(),
            self.subscriber
        ])
    }
}

impl Input {
    pub(in crate::orchestration::worker_sessions) fn capture_header(
        access: &Access,
        recipe: Recipe,
        relative: String,
        name: String,
        query: Query,
        subscriber: String,
    ) -> Result<Self> {
        if !matches!(recipe.scope(), Scope::Definition | Scope::References)
            || access.scope != recipe.scope()
            || subscriber.is_empty()
            || subscriber.len() > 128
            || !recipe.accepts(&relative)
        {
            return Err(denied());
        }
        let header_path = path(&relative, &name)?;
        let mut source = Self::capture(access, recipe, relative, Some(query), None)?;
        let query = source.query.as_ref().ok_or_else(denied)?;
        let root = &source.target.worktree;
        let dev = source.file.device;
        let directories = parents(root, &source.relative, dev)?;
        if member(root, &source.relative, dev)? != source.file {
            return Err(denied());
        }
        let stamp = member(root, &header_path, dev)?;
        if stamp.inode == source.file.inode {
            return Err(denied());
        }
        let code = source.bytes(access.vault)?;
        let (checked, header) = read_file(root, &header_path, access.vault)?;
        if stamp != checked {
            return Err(denied());
        }
        query.verify_pair(recipe, &code, &name, &header)?;
        let sha = hex::encode(Sha256::digest(&header));
        let wire = json!([
            "taomni.public-clangd-pair.v1",
            recipe.id(),
            source.target.base,
            source.head,
            source.relative,
            source.file.size,
            source.sha,
            header_path,
            stamp.size,
            sha,
            query.selection()
        ]);
        let digest = hex::encode(Sha256::digest(wire.to_string().as_bytes()));
        source.header = Some(Header {
            name,
            extra: Vec::new(),
            rename: false,
            relative: header_path,
            sha,
            stamp,
            directories,
            digest,
            subscriber,
            epoch: access.vault,
            receipt: OnceLock::new(),
        });
        source.check()?;
        Ok(source)
    }

    pub(super) fn check_header(&self) -> Result<()> {
        let Some(header) = &self.header else {
            return Ok(());
        };
        let root = &self.target.worktree;
        let dev = self.file.device;
        let purpose = if header.rename {
            self.recipe.scope() == Scope::Rename
        } else {
            matches!(self.recipe.scope(), Scope::Definition | Scope::References)
        };
        if self.project.is_some()
            || !purpose
            || parents(root, &self.relative, dev)? != header.directories
            || member(root, &self.relative, dev)? != self.file
            || member(root, &header.relative, dev)? != header.stamp
            || header.recheck_group(self).is_err()
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions) fn header_digest(&self) -> Option<&str> {
        self.header.as_ref().map(|h| h.digest.as_str())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn header_sha(&self) -> Option<&str> {
        self.header
            .as_ref()
            .filter(|h| !h.multiple())
            .map(|h| h.sha.as_str())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn header_bytes(
        &self,
        source: &[u8],
    ) -> Result<Option<(String, Zeroizing<Vec<u8>>)>> {
        let Some(header) = &self.header else {
            return Ok(None);
        };
        if header.multiple() {
            return Err(denied());
        }
        self.check()?;
        let (stamp, bytes) = read_file(&self.target.worktree, &header.relative, header.epoch)?;
        if stamp != header.stamp
            || header.sha != hex::encode(Sha256::digest(&bytes))
            || self.sha != hex::encode(Sha256::digest(source))
        {
            return Err(denied());
        }
        self.query.as_ref().ok_or_else(denied)?.verify_pair(
            self.recipe,
            source,
            &header.name,
            &bytes,
        )?;
        self.check()?;
        Ok(Some((header.name.clone(), bytes)))
    }

    pub(in crate::orchestration::worker_sessions) fn recheck_pair(&self) -> Result<()> {
        if let Some(header) = &self.header {
            let code = self.bytes(header.epoch)?;
            if header.multiple() {
                self.group_bytes(&code)?;
            } else {
                self.header_bytes(&code)?.ok_or_else(denied)?;
            }
        }
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions) fn confirm_pair(
        &self,
        subscriber: &str,
        digest: &str,
    ) -> Result<()> {
        let header = self.header.as_ref().ok_or_else(denied)?;
        if header.multiple()
            || header.digest != digest
            || header.subscriber != subscriber
            || header.receipt.get().is_some()
        {
            return Err(denied());
        }
        self.recheck_pair()
    }

    pub(in crate::orchestration::worker_sessions) fn header_opened(
        &self,
        s: &OrchestrationStore,
        id: &str,
        now: i64,
    ) -> Result<()> {
        let Some(header) = &self.header else {
            return Ok(());
        };
        let expires: i64 = s
            .conn
            .query_row(
                "SELECT expires_at FROM worker_session_receipts WHERE operation_id=?1 AND action=?2
                AND target_digest=?3 AND state='reading' AND started_at=?4",
                rusqlite::params![id, self.recipe.scope().action(), self.digest(), now],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if expires <= now {
            return Err(denied());
        }
        header
            .receipt
            .set(Receipt {
                id: id.into(),
                created: now,
                expires,
            })
            .map_err(|_| denied())
    }

    pub(in crate::orchestration::worker_sessions) fn verify_pair_authority(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        access: &Access,
        policy: &str,
    ) -> Result<()> {
        if let Some(index) = &self.discovery {
            return index.authority(self, owner, access);
        }
        let Some(header) = &self.header else {
            return Ok(());
        };
        if access.scope != self.recipe.scope()
            || header.epoch != access.vault
            || access.worktree.as_ref() != Some(&self.target)
        {
            return Err(denied());
        }
        if header.multiple() {
            owner.with_owner_subscription(&header.subscriber, || Ok(()))?;
        }
        let Some(receipt) = header.receipt.get() else {
            return owner.with_owner_subscription(&header.subscriber, || Ok(()));
        };
        let now = now_ms();
        let exact: bool = s
            .conn
            .query_row(
                "SELECT count(*)=1 AND count(CASE WHEN a.actor='desktop:main' AND a.policy=?2
                AND a.decision='confirmed' AND a.created_at=?3 AND a.result=r.state
                AND r.state IN ('reading','ready') AND r.generation=?4 AND r.task_id=?5
                AND r.dispatch_id=?6 AND r.epoch=?7 AND r.action=?8 AND r.target_digest=?9
                AND r.started_at=?3 AND r.expires_at=?10 AND r.updated_at>=?3 AND r.updated_at<=?11
                AND j.recipe=?12 AND ((r.state='reading' AND j.exit_code IS NULL) OR
                    (r.state='ready' AND j.exit_code=0)) THEN 1 END)=1
             FROM audit_log a JOIN worker_session_receipts r USING(operation_id)
             JOIN workspace_jobs j USING(operation_id) WHERE a.operation_id=?1",
                rusqlite::params![
                    receipt.id,
                    policy,
                    receipt.created,
                    access.generation,
                    access.task,
                    access.dispatch,
                    access.epoch,
                    access.scope.action(),
                    self.digest(),
                    receipt.expires,
                    now,
                    self.recipe.id()
                ],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if !exact || !(receipt.created..receipt.expires).contains(&now) {
            return Err(denied());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "header_tests.rs"]
mod tests;
