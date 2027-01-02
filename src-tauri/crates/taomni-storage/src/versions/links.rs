//! Only a native pick may grant a local link. Remote names never select
//! destinations, and both fingerprints must agree before replacing a file.
use super::*;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LocalLink {
    pub object: Uuid,
    pub version: Uuid,
    pub path: PathBuf,
    pub staged: Option<Uuid>,
}

#[derive(PartialEq, Eq, Debug)]
pub enum LinkChange {
    Unchanged,
    Downloaded,
    Queued(Uuid),
}

// Recheck every pass. In particular, do not follow a file that has been
// replaced with a symlink, a hard link or a redirected parent directory.
fn checked(path: &Path) -> Result<fs::Metadata> {
    let md = fs::symlink_metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::LinkMissing,
        _ => Error::Local,
    })?;
    if !md.is_file() || !path.is_absolute() || path.canonicalize()? != path {
        return Err(Error::Permission);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if md.nlink() != 1 {
            return Err(Error::Permission);
        }
    }
    Ok(md)
}

impl VersionedStore {
    fn purpose(&self, object: Uuid) -> String {
        format!("linked-file-v1/{}/{object}", self.writer)
    }

    fn write_link(&self, link: &LocalLink) -> Result<()> {
        self.objects.require_write()?;
        self.replace_local(
            &self.local(link.object, "link"),
            &self.purpose(link.object),
            link,
        )
    }

    pub(super) fn read_link(&self, object: Uuid) -> Result<LocalLink> {
        let path = self.local(object, "link");
        let md = path.symlink_metadata()?;
        if !md.is_file() || md.len() > MAX_RECORD {
            return Err(Error::Integrity);
        }
        let link: LocalLink = self.key.open(&self.purpose(object), &fs::read(path)?)?;
        if link.object != object || !link.path.is_absolute() {
            return Err(Error::Integrity);
        }
        Ok(link)
    }

    pub fn links(&self) -> Result<Vec<LocalLink>> {
        let mut links = Vec::new();
        for entry in fs::read_dir(&self.objects.work)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "link") {
                let id = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or(Error::Integrity)?;
                links.push(self.read_link(id)?);
            }
        }
        Ok(links)
    }

    pub async fn link(&self, record: &Version, path: &Path, ctx: &Context) -> Result<()> {
        self.objects.require_write()?;
        ctx.check()?;
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(Error::Permission);
        }
        let path = path.canonicalize()?;
        checked(&path)?;
        if self
            .links()?
            .iter()
            .any(|l| l.object == record.object_id || l.path == path)
        {
            return Err(Error::NameConflict);
        }
        if Fingerprint::of_file(&path, ctx).await? != record.fingerprint()? {
            return Err(Error::Diverged);
        }
        ctx.check()?;
        self.write_link(&LocalLink {
            object: record.object_id,
            version: record.id,
            path,
            staged: None,
        })
    }

    pub fn unlink(&self, object: Uuid) -> Result<()> {
        self.objects.require_write()?;
        let link = self.read_link(object)?;
        if let Some(op) = link.staged {
            self.pause(op)?;
        } else if self.is_queued(link.version)? {
            // The original import may still be waiting for its first upload.
            self.pause(link.version)?;
        }
        fs::remove_file(self.local(object, "link"))?;
        Ok(())
    }

    /// A successful remote append can be acknowledged on the next pass
    /// following a crash, even if the user edited the file again meanwhile.
    pub fn acknowledge_link(&self, record: &Version) -> Result<()> {
        if self.local(record.object_id, "link").try_exists()? {
            let mut link = self.read_link(record.object_id)?;
            if link.staged == Some(record.id) {
                link.version = record.id;
                link.staged = None;
                self.write_link(&link)?;
            }
        }
        Ok(())
    }

    pub async fn sync_link(
        &self,
        catalog: &Catalog,
        expected: &LocalLink,
        ctx: &Context,
    ) -> Result<LinkChange> {
        self.objects.require_write()?;
        ctx.check()?;
        let mut link = self.read_link(expected.object)?;
        if &link != expected {
            return Err(Error::Stale);
        }
        if let Some(id) = link.staged {
            if catalog.get(link.object, id).is_ok() {
                link.version = id;
                link.staged = None;
                self.write_link(&link)?;
            } else {
                // A paused or discarded draft must not silently create a new upload.
                return Err(Error::Diverged);
            }
        }
        let remote = catalog.current(link.object).map_err(|e| {
            if e == Error::Missing {
                Error::LinkMissing
            } else {
                e
            }
        })?;
        let base = catalog.get(link.object, link.version)?.fingerprint()?;
        let before = checked(&link.path)?;
        let local = Fingerprint::of_file(&link.path, ctx).await?;
        let head = remote.fingerprint()?;
        if local == head {
            if link.version != remote.id {
                link.version = remote.id;
                self.write_link(&link)?;
            }
            return Ok(LinkChange::Unchanged);
        }
        if local != base {
            if head != base {
                return Err(Error::Diverged);
            }
            let op = Uuid::new_v4();
            let change = Mutation {
                operation: op,
                object: link.object,
                parents: vec![remote.id],
                path: remote.path.clone(),
                change: Change::Save,
            };
            ctx.activity(crate::Activity::Sync);
            self.stage(catalog, change, Some(&link.path), ctx).await?;
            // Never create an automatic upload until its link is durable.
            link.staged = Some(op);
            self.write_link(&link)?;
            ctx.check()?;
            self.permit_retry(op)?;
            return Ok(LinkChange::Queued(op));
        }
        if before.permissions().readonly() {
            return Err(Error::Permission);
        }
        ctx.activity(crate::Activity::Transfer);
        self.download_link(remote, &link.path, local, ctx).await?;
        link.version = remote.id;
        self.write_link(&link)?;
        Ok(LinkChange::Downloaded)
    }

    async fn download_link(
        &self,
        remote: &Version,
        path: &Path,
        previous: Fingerprint,
        ctx: &Context,
    ) -> Result<()> {
        let content = remote.content.as_ref().ok_or(Error::Missing)?;
        let (file, actual) = self
            .objects
            .read(&content.key, content.wire.length, ctx)
            .await?;
        if actual != content.wire {
            return Err(Error::Integrity);
        }
        let temp = self.verified_temp(content, &file, path, ctx).await?;
        let before = checked(path)?;
        if before.permissions().readonly() || Fingerprint::of_file(path, ctx).await? != previous {
            return Err(Error::Diverged);
        }
        let after = checked(path)?;
        if before.len() != after.len() || before.modified()? != after.modified()? {
            return Err(Error::Diverged);
        }
        fs::set_permissions(&temp, after.permissions())?;
        ctx.check()?;
        temp.persist(path).map_err(|_| Error::Local)?;
        #[cfg(unix)]
        fs::File::open(path.parent().ok_or(Error::Local)?)?.sync_all()?;
        Ok(())
    }
}
