//! Response sink for trusted native callbacks. No URL, cookie, credential,
//! chosen destination or reusable page capability goes into the journal.
mod checkpoint;
pub(crate) mod live;
mod origin;
use crate::store::{redirected, unique};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::NamedTempFile;
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_JOURNAL: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Receiving,
    Paused,
    Verifying,
    Ready,
    Published,
    Failed,
}
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub phase: Phase,
    pub received: u64,
    pub total: Option<u64>,
}
impl Progress {
    pub fn percent(&self) -> Option<u8> {
        self.total
            .filter(|n| *n > 0)
            .map(|total| ((self.received * 100) / total).min(100) as u8)
    }
}

pub struct Response<'a> {
    pub status: u16,
    pub content_length: Option<u64>,
    pub content_range: Option<&'a str>,
    pub etag: Option<&'a str>,
    pub identity_encoding: bool,
}
fn strong(tag: &str) -> bool {
    (3..=512).contains(&tag.len())
        && tag.starts_with('"')
        && tag.ends_with('"')
        && tag[1..tag.len() - 1]
            .bytes()
            .all(|c| c == 0x21 || (0x23..=0x7e).contains(&c))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    version: u8,
    key: String,
    tag: String,
    received: u64,
    total: Option<u64>,
    prefix: [u8; 32],
    checksum: Option<[u8; 32]>,
}

#[derive(Default, Clone)]
pub struct Manager {
    active: Arc<Mutex<HashSet<String>>>,
}

/// Only native CEF gets the staging path. A private directory per response
/// keeps Chromium's intermediate files away from export and resume records.
pub struct Original {
    task: Transfer,
    directory: tempfile::TempDir,
}
impl Original {
    pub fn staging(&self) -> PathBuf {
        self.directory.path().join("response.bin")
    }
    pub fn complete(mut self, received: u64, total: Option<u64>) -> Result<Transfer> {
        if received > MAX_BYTES || total.is_some_and(|n| n != received) {
            return Err("download-length");
        }
        check_root(&self.task.root)?;
        check_root(self.directory.path())?;
        let mut source = checked(&self.staging(), false, received)?;
        if self.task.progress.phase == Phase::Connecting {
            self.task.response(Response {
                status: 200,
                content_length: Some(received),
                content_range: None,
                etag: None,
                identity_encoding: false,
            })?;
        } else if self.task.replayable
            && self.task.checksum.is_some()
            && self.task.progress.total == Some(received)
        {
            source
                .seek(SeekFrom::Start(self.task.progress.received))
                .map_err(|_| "download-read")?;
        } else {
            return Err("download-state");
        }
        let mut buffer = [0; 65536];
        loop {
            let size = source.read(&mut buffer).map_err(|_| "download-read")?;
            if size == 0 {
                break;
            }
            self.task.chunk(&buffer[..size])?;
        }
        if let Err(error) = self.task.finish() {
            let _ = self.task.discard();
            return Err(error);
        }
        drop(source);
        self.directory.close().map_err(|_| "download-cleanup")?;
        Ok(self.task)
    }
}

struct Slot {
    active: Arc<Mutex<HashSet<String>>>,
    key: String,
}
impl Drop for Slot {
    fn drop(&mut self) {
        if let Ok(mut slots) = self.active.lock() {
            slots.remove(&self.key);
        }
    }
}

pub struct Transfer {
    slot: Slot,
    root: PathBuf,
    partial: PathBuf,
    journal: PathBuf,
    file: Option<File>,
    hash: Sha256,
    tag: Option<String>,
    checksum: Option<[u8; 32]>,
    replayable: bool,
    progress: Progress,
    cancel: Option<Box<dyn FnOnce() + Send>>,
}

fn check_root(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path).map_err(|_| "download-directory")?;
    if !meta.is_dir() || redirected(&meta) || fs::canonicalize(path).ok().as_deref() != Some(path) {
        return Err("download-directory");
    }
    Ok(())
}

fn checked(path: &Path, append: bool, limit: u64) -> Result<File> {
    let meta = fs::symlink_metadata(path).map_err(|_| "download-missing")?;
    if !meta.is_file() || redirected(&meta) || meta.len() > limit {
        return Err("download-file");
    }
    let file = OpenOptions::new()
        .read(true)
        .write(append)
        .open(path)
        .map_err(|_| "download-open")?;
    if !unique(&file) || fs::canonicalize(path).ok().as_deref() != Some(path) {
        return Err("download-file");
    }
    Ok(file)
}

impl Manager {
    pub fn original(
        &self,
        root: &Path,
        identity: Uuid,
        artifact: [u8; 32],
        checksum: Option<[u8; 32]>,
        cancel: Box<dyn FnOnce() + Send>,
    ) -> Result<Original> {
        let task = self.begin(root, identity, artifact, false, false, checksum, cancel)?;
        let directory = tempfile::Builder::new()
            .prefix("original-")
            .tempdir_in(root)
            .map_err(|_| "download-directory")?;
        check_root(directory.path())?;
        Ok(Original { task, directory })
    }

    fn reserve(&self, identity: Uuid, artifact: [u8; 32]) -> Result<Slot> {
        if identity.is_nil() {
            return Err("download-identity");
        }
        let mut hash = Sha256::new();
        hash.update(identity.as_bytes());
        hash.update(artifact);
        let key = format!("{:x}", hash.finalize());
        let mut slots = self.active.lock().map_err(|_| "download-busy")?;
        if slots.len() >= 4 || !slots.insert(key.clone()) {
            return Err("download-busy");
        }
        Ok(Slot {
            active: self.active.clone(),
            key,
        })
    }

    /// Explicit restart only. The caller must first disclose that progress
    /// will be discarded. A missing or corrupt checkpoint never triggers this.
    pub fn discard_partial(&self, root: &Path, identity: Uuid, artifact: [u8; 32]) -> Result<()> {
        check_root(root)?;
        let slot = self.reserve(identity, artifact)?;
        let mut remove = Vec::new();
        for (suffix, limit) in [("json", MAX_JOURNAL), ("part", MAX_BYTES)] {
            let file = root.join(format!("{}.{suffix}", slot.key));
            if file.try_exists().map_err(|_| "download-cleanup")? {
                checked(&file, false, limit)?;
                remove.push(file);
            }
        }
        for file in remove {
            check_root(root)?;
            fs::remove_file(file).map_err(|_| "download-cleanup")?;
        }
        Ok(())
    }

    /// The caller supplies an identity-scoped digest from a native request.
    /// POST, authenticated, private and unproven requests use replayable=false.
    pub fn begin(
        &self,
        root: &Path,
        identity: Uuid,
        artifact: [u8; 32],
        replayable: bool,
        resume: bool,
        checksum: Option<[u8; 32]>,
        cancel: Box<dyn FnOnce() + Send>,
    ) -> Result<Transfer> {
        if resume && !replayable {
            return Err("download-original-only");
        }
        check_root(root)?;
        let slot = self.reserve(identity, artifact)?;
        let partial = root.join(format!("{}.part", slot.key));
        let journal = root.join(format!("{}.json", slot.key));
        let mut task = Transfer {
            slot,
            partial,
            journal,
            root: root.into(),
            file: None,
            hash: Sha256::new(),
            tag: None,
            checksum,
            replayable,
            cancel: Some(cancel),
            progress: Progress {
                phase: Phase::Connecting,
                received: 0,
                total: None,
            },
        };
        if resume {
            task.restore()?;
        } else {
            let file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&task.partial)
                .map_err(|_| "download-existing-partial")?;
            task.file = Some(file);
        }
        Ok(task)
    }
}
impl Transfer {
    pub fn progress(&self) -> Progress {
        self.progress
    }
    fn restore(&mut self) -> Result<()> {
        let file = checked(&self.journal, false, MAX_JOURNAL)?;
        let saved: Journal =
            serde_json::from_reader(file.take(MAX_JOURNAL + 1)).map_err(|_| "download-journal")?;
        if saved.version != 1
            || saved.key != self.slot.key
            || saved.checksum != self.checksum
            || !strong(&saved.tag)
            || saved
                .total
                .is_some_and(|size| size > MAX_BYTES || saved.received >= size)
            || saved.received == 0
            || saved.received > MAX_BYTES
        {
            return Err("download-restart");
        }
        let mut partial = checked(&self.partial, true, MAX_BYTES)?;
        let count = std::io::copy(&mut (&mut partial).take(saved.received), &mut self.hash)
            .map_err(|_| "download-read")?;
        if count != saved.received || <[u8; 32]>::from(self.hash.clone().finalize()) != saved.prefix
        {
            return Err("download-prefix-changed");
        }
        // A crash can leave an uncommitted suffix beyond the last durable checkpoint.
        // Truncate only after the checkpoint prefix and current validators agree.
        if partial.metadata().map_err(|_| "download-read")?.len() != count {
            partial.set_len(count).map_err(|_| "download-restart")?;
        }
        self.file = Some(partial);
        self.tag = Some(saved.tag);
        self.progress.total = saved.total;
        self.progress.received = count;
        Ok(())
    }

    pub fn resume_headers(&self) -> Option<(String, &str)> {
        if self.progress.phase != Phase::Connecting || self.progress.received == 0 {
            return None;
        }
        Some((
            format!("bytes={}-", self.progress.received),
            self.tag.as_deref()?,
        ))
    }

    pub fn response(&mut self, head: Response<'_>) -> Result<()> {
        if self.progress.phase != Phase::Connecting {
            return Err("download-state");
        }
        let offset = self.progress.received;
        let total = if offset == 0 {
            if head.status != 200 || head.content_range.is_some() {
                return self.fail("download-response");
            }
            if self.replayable && head.identity_encoding {
                self.tag = head.etag.filter(|s| strong(s)).map(str::to_owned);
            }
            head.content_length
        } else {
            if head.status != 206 || !head.identity_encoding || head.etag != self.tag.as_deref() {
                return self.fail("download-restart");
            }
            let total = head
                .content_range
                .and_then(|v| v.split_once('/'))
                .and_then(|(_, n)| n.parse::<u64>().ok());
            let Some(total) = total.filter(|n| *n > offset && *n <= MAX_BYTES) else {
                return self.fail("download-range");
            };
            let expected = format!("bytes {offset}-{}/{total}", total - 1);
            if head.content_range != Some(expected.as_str())
                || head.content_length != Some(total - offset)
                || self.progress.total.is_some_and(|n| n != total)
            {
                return self.fail("download-range");
            }
            Some(total)
        };
        if total.is_some_and(|n| n > MAX_BYTES) {
            return self.fail("download-quota");
        }
        self.progress.total = total;
        self.progress.phase = Phase::Receiving;
        Ok(())
    }

    pub fn chunk(&mut self, bytes: &[u8]) -> Result<()> {
        if self.progress.phase != Phase::Receiving {
            return Err("download-state");
        }
        let next = self.progress.received.saturating_add(bytes.len() as u64);
        if next > self.progress.total.unwrap_or(MAX_BYTES) {
            return self.fail("download-length");
        }
        if self
            .file
            .as_mut()
            .ok_or("download-state")?
            .write_all(bytes)
            .is_err()
        {
            return self.fail("download-write");
        }
        self.hash.update(bytes);
        self.progress.received = next;
        Ok(())
    }
    fn abort(&mut self) {
        if let Some(stop) = self.cancel.take() {
            stop();
        }
    }
    fn fail<T>(&mut self, reason: &'static str) -> Result<T> {
        self.abort();
        self.progress.phase = Phase::Failed;
        Err(reason)
    }
    pub fn checkpoint(&self) -> Result<()> {
        let tag = self.tag.as_ref().ok_or("download-original-only")?;
        if self.progress.phase != Phase::Receiving || self.progress.received == 0 {
            return Err("download-state");
        }
        check_root(&self.root)?;
        self.file
            .as_ref()
            .ok_or("download-state")?
            .sync_all()
            .map_err(|_| "download-write")?;
        let mut temp = NamedTempFile::new_in(&self.root).map_err(|_| "download-journal")?;
        let data = Journal {
            version: 1,
            key: self.slot.key.clone(),
            tag: tag.clone(),
            received: self.progress.received,
            total: self.progress.total,
            prefix: self.hash.clone().finalize().into(),
            checksum: self.checksum,
        };
        serde_json::to_writer(&mut temp, &data).map_err(|_| "download-journal")?;
        temp.as_file().sync_all().map_err(|_| "download-journal")?;
        temp.persist(&self.journal)
            .map_err(|_| "download-journal")?;
        Ok(())
    }
    pub fn pause(mut self) -> Result<Progress> {
        self.abort();
        self.checkpoint()?;
        self.progress.phase = Phase::Paused;
        Ok(self.progress)
    }
    pub fn discard(mut self) -> Result<()> {
        self.abort();
        check_root(&self.root)?;
        if self.progress.phase == Phase::Published {
            return Err("download-state");
        }
        self.file.take();
        fs::remove_file(&self.partial).map_err(|_| "download-cleanup")?;
        if let Err(e) = fs::remove_file(&self.journal)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err("download-cleanup");
        }
        Ok(())
    }
    pub fn finish(&mut self) -> Result<()> {
        if self.progress.phase != Phase::Receiving {
            return Err("download-state");
        }
        self.progress.phase = Phase::Verifying;
        if self
            .progress
            .total
            .is_some_and(|n| n != self.progress.received)
        {
            return self.fail("download-length");
        }
        if self
            .checksum
            .is_some_and(|s| s != <[u8; 32]>::from(self.hash.clone().finalize()))
        {
            return self.fail("download-checksum");
        }
        if self
            .file
            .as_ref()
            .ok_or("download-state")?
            .sync_all()
            .is_err()
        {
            return self.fail("download-write");
        }
        self.file.take();
        self.cancel = None;
        if self.replayable && self.journal.try_exists().map_err(|_| "download-journal")? {
            fs::remove_file(&self.journal).map_err(|_| "download-journal")?;
        }
        self.progress.phase = Phase::Ready;
        Ok(())
    }
    /// Only a native file picker can supply this path. Publish beside the target
    /// to avoid a cross-filesystem rename. Never clobber an existing file.
    pub fn publish(&mut self, target: &Path, mark: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        if self.progress.phase != Phase::Ready {
            return Err("download-state");
        }
        let parent = target.parent().ok_or("download-destination")?;
        check_root(parent)?;
        check_root(&self.root)?;
        let mut source = checked(&self.partial, false, MAX_BYTES)?;
        let mut temp = NamedTempFile::new_in(parent).map_err(|_| "download-destination")?;
        let mut digest = Sha256::new();
        let mut buffer = [0; 65536];
        loop {
            let n = source.read(&mut buffer).map_err(|_| "download-read")?;
            if n == 0 {
                break;
            }
            digest.update(&buffer[..n]);
            temp.write_all(&buffer[..n]).map_err(|_| "download-write")?;
        }
        if digest.finalize() != self.hash.clone().finalize() {
            return self.fail("download-prefix-changed");
        }
        mark(temp.path())?;
        temp.as_file().sync_all().map_err(|_| "download-write")?;
        temp.persist_noclobber(target)
            .map_err(|_| "download-conflict")?;
        self.progress.phase = Phase::Published;
        drop(source);
        let _ = fs::remove_file(&self.partial);
        let _ = fs::remove_file(&self.journal);
        Ok(())
    }
}
impl Drop for Transfer {
    fn drop(&mut self) {
        self.abort();
        if (self.file.is_some() || self.progress.phase == Phase::Ready)
            && (!self.replayable || self.tag.is_none() || !self.journal.is_file())
            && check_root(&self.root).is_ok()
        {
            self.file.take();
            let _ = fs::remove_file(&self.partial);
        }
    }
}
