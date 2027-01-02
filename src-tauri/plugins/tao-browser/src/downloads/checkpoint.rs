//! Durable prefixes for the narrow replayable subset of CEF responses.
//! A URL is never written here. Rebinding after restart requires a fresh
//! user-initiated response with the same URL digest and content validators.
use super::*;

impl Original {
    pub(super) fn preserve(&mut self, received: u64, total: u64, tag: &str) -> Result<()> {
        if received == 0 || received >= total || !strong(tag) || self.task.checksum.is_none() {
            return Err("download-original-only");
        }
        check_root(&self.task.root)?;
        check_root(self.directory.path())?;
        let mut source = checked(&self.staging(), false, total)?;
        if source.metadata().map_err(|_| "download-read")?.len() < received {
            return Err("download-buffered");
        }
        if self.task.progress.phase == Phase::Connecting {
            self.task.replayable = true;
            self.task.response(Response {
                status: 200,
                content_length: Some(total),
                content_range: None,
                etag: Some(tag),
                identity_encoding: true,
            })?;
        }
        let previous = self.task.progress.received;
        if self.task.tag.as_deref() != Some(tag)
            || self.task.progress.total != Some(total)
            || previous > received
        {
            return Err("download-restart");
        }
        source
            .seek(SeekFrom::Start(previous))
            .map_err(|_| "download-read")?;
        let mut source = source.take(received - previous);
        let mut buffer = [0; 65536];
        loop {
            let n = source.read(&mut buffer).map_err(|_| "download-read")?;
            if n == 0 {
                break;
            }
            self.task.chunk(&buffer[..n])?;
        }
        if self.task.progress.received != received {
            return Err("download-buffered");
        }
        self.task.checkpoint()
    }

    pub(super) fn abandon(self) -> Result<()> {
        self.task.discard()
    }
}

impl Manager {
    pub(super) fn previous(
        &self,
        root: &Path,
        identity: Uuid,
        artifact: [u8; 32],
    ) -> Result<Option<Journal>> {
        check_root(root)?;
        let slot = self.reserve(identity, artifact)?;
        let path = root.join(format!("{}.json", slot.key));
        if !path.try_exists().map_err(|_| "download-journal")? {
            return Ok(None);
        }
        let file = checked(&path, false, MAX_JOURNAL)?;
        let saved: Journal =
            serde_json::from_reader(file.take(MAX_JOURNAL + 1)).map_err(|_| "download-journal")?;
        if saved.key != slot.key || !saved.valid() {
            return Err("download-restart");
        }
        Ok(Some(saved))
    }
}

impl Journal {
    pub(super) fn valid(&self) -> bool {
        self.version == 1
            && self.checksum.is_some()
            && self.received > 0
            && self
                .total
                .is_some_and(|t| t > self.received && t <= MAX_BYTES)
            && strong(&self.tag)
    }
}
