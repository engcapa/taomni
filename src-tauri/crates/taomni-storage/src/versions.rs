mod recovery;
use crate::{
    Catalog, Context, Error, Fingerprint, ObjectStore, Protection, Result, SpaceKey, Upload,
    Version,
    catalog::{Change, Content, normalize_path},
    crypto::Transform,
    provider::scratch,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const MAX_RECORD: u64 = 128 * 1024;
const DESCRIPTOR: &str = "space-v1";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Descriptor {
    schema: u32,
    id: Uuid,
    protection: Protection,
}

/// The provider is consumed here. The UI and plugin APIs only receive logical IDs.
pub struct VersionedStore {
    objects: ObjectStore,
    key: SpaceKey,
    descriptor: Descriptor,
    writer: Uuid,
}

#[derive(Clone)]
pub struct Mutation {
    pub operation: Uuid,
    pub object: Uuid,
    pub parents: Vec<Uuid>,
    pub path: String,
    pub change: Change,
}

impl Mutation {
    pub fn create(path: String) -> Self {
        Self {
            operation: Uuid::new_v4(),
            object: Uuid::new_v4(),
            parents: vec![],
            path,
            change: Change::Save,
        }
    }
}

fn timestamp() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Local)?
        .as_millis() as u64)
}

async fn read_descriptor(
    objects: &ObjectStore,
    key: &SpaceKey,
    ctx: &Context,
) -> Result<Descriptor> {
    if key.namespace() != objects.namespace() {
        return Err(Error::Permission);
    }
    let (file, _) = objects.read(DESCRIPTOR, 4096, ctx).await?;
    let descriptor: Descriptor = key.open(DESCRIPTOR, &fs::read(file)?)?;
    if descriptor.schema != 1 || descriptor.id != key.id {
        return Err(Error::Format);
    }
    Ok(descriptor)
}

fn persist(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(Error::Invalid)?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|_| Error::Local)?;
    // The payload rename precedes its pending record in this same directory.
    // Keep both discoverable after a crash, including a successful cold stage.
    #[cfg(unix)]
    fs::File::open(path.parent().ok_or(Error::Local)?)?.sync_all()?;
    Ok(())
}

impl VersionedStore {
    pub async fn create(
        objects: ObjectStore,
        key: SpaceKey,
        protection: Protection,
        writer: Uuid,
        ctx: &Context,
    ) -> Result<Self> {
        if key.namespace() != objects.namespace() {
            return Err(Error::Permission);
        }
        let descriptor = Descriptor {
            schema: 1,
            id: key.id,
            protection,
        };
        match read_descriptor(&objects, &key, ctx).await {
            Ok(remote) if remote == descriptor => {}
            Ok(_) => return Err(Error::Integrity),
            Err(Error::Missing) => {
                // Preserve exact bytes across a lost response while creating a space.
                let path = objects.work.join("initial.sealed");
                if !path.try_exists()? {
                    persist(&path, &key.seal(DESCRIPTOR, &descriptor)?)?
                }
                let bytes = fs::read(&path)?;
                if key.open::<Descriptor>(DESCRIPTOR, &bytes)? != descriptor {
                    return Err(Error::Integrity);
                }
                let upload = Upload {
                    path: &path,
                    operation: key.id,
                    fingerprint: Fingerprint::of_bytes(&bytes),
                };
                objects.append(DESCRIPTOR, &upload, ctx).await?;
                let _ = fs::remove_file(path);
            }
            Err(error) => return Err(error),
        }
        Ok(Self {
            objects,
            key,
            writer,
            descriptor,
        })
    }

    pub async fn open(
        objects: ObjectStore,
        key: SpaceKey,
        writer: Uuid,
        ctx: &Context,
    ) -> Result<Self> {
        let descriptor = read_descriptor(&objects, &key, ctx).await?;
        Ok(Self {
            objects,
            key,
            writer,
            descriptor,
        })
    }

    /// Re-open an already paired profile using its expected protection.
    /// Local draft recovery needs no network. Every catalog read and publish
    /// still checks the authenticated remote descriptor against this binding.
    pub fn from_binding(
        objects: ObjectStore,
        key: SpaceKey,
        protection: Protection,
        writer: Uuid,
    ) -> Result<Self> {
        if key.namespace() != objects.namespace() {
            return Err(Error::Permission);
        }
        let descriptor = Descriptor {
            schema: 1,
            id: key.id,
            protection,
        };
        Ok(Self {
            objects,
            key,
            descriptor,
            writer,
        })
    }

    pub fn protection(&self) -> Protection {
        self.descriptor.protection
    }

    /// Cold clients rebuild from sealed revisions. Locally cached envelopes
    /// are keyed by digest, verified on every read and never used as heads.
    pub async fn catalog(&self, ctx: &Context) -> Result<Catalog> {
        if read_descriptor(&self.objects, &self.key, ctx).await? != self.descriptor {
            return Err(Error::Integrity);
        }
        let mut records = Vec::new();
        let mut keys = BTreeSet::new();
        let entries = self.objects.scan("", ctx).await?;
        let payloads: BTreeSet<_> = entries
            .iter()
            .filter(|r| r.key.starts_with("data-"))
            .map(|r| r.key.as_str())
            .collect();
        for object in entries.iter().filter(|r| r.key.starts_with("rev-")) {
            let name = object.key.strip_prefix("rev-").ok_or(Error::Integrity)?;
            let (op, digest) = name.split_once('-').ok_or(Error::Integrity)?;
            let op = Uuid::parse_str(op).map_err(|_| Error::Integrity)?;
            if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(Error::Integrity);
            }
            let path = self.objects.work.join(format!("{digest}.sealed"));
            let first = keys.insert(digest.to_owned());
            let cached = if first
                && fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_RECORD)
            {
                fs::read(&path)
                    .ok()
                    .filter(|b| hex::encode(Fingerprint::of_bytes(b).sha256) == digest)
            } else {
                None
            };
            let bytes = if let Some(bytes) = cached {
                bytes
            } else {
                let temp = scratch(&self.objects.work)?;
                let hash = self.objects.fetch(object, &temp, MAX_RECORD, ctx).await?;
                if hex::encode(hash.sha256) != digest {
                    return Err(Error::Integrity);
                }
                // A corrupt, disposable local copy must not prevent recovery
                // from a freshly authenticated remote record.
                if first && path.try_exists()? {
                    let _ = fs::remove_file(&path);
                }
                fs::read(temp)?
            };
            let record: Version = self.key.open(&op.to_string(), &bytes)?;
            if record.id != op {
                return Err(Error::Integrity);
            }
            if let Some(content) = &record.content
                && !payloads.contains(content.key.as_str())
            {
                return Err(Error::Incomplete);
            }
            if !path.try_exists()? {
                let _ = persist(&path, &bytes);
            }
            records.push(record);
        }
        let catalog = Catalog::build(records)?;
        // A missing previous commit may be pagination lag, not a deletion.
        // This separate, durable lower bound survives eviction of the cache.
        let seen = self.objects.work.join("seen");
        fs::create_dir_all(&seen)?;
        for entry in fs::read_dir(&seen)? {
            if !keys.contains(&entry?.file_name().to_string_lossy().to_string()) {
                return Err(Error::Incomplete);
            }
        }
        for key in keys {
            let path = seen.join(key);
            if !path.try_exists()? {
                fs::File::create(path)?;
            }
        }
        Ok(catalog)
    }

    fn local(&self, id: Uuid, ext: &str) -> PathBuf {
        self.objects.work.join(format!("{id}.{ext}"))
    }

    fn read_pending(&self, op: Uuid) -> Result<(Version, Vec<u8>)> {
        let bytes = fs::read(self.local(op, "pending"))?;
        let record: Version = self.key.open(&op.to_string(), &bytes)?;
        if record.id != op {
            return Err(Error::Integrity);
        }
        Ok((record, bytes))
    }

    pub fn pending(&self) -> Result<Vec<Version>> {
        let mut pending = Vec::new();
        for entry in fs::read_dir(&self.objects.work)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "pending") {
                let id = path
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or(Error::Invalid)?;
                pending.push(self.read_pending(id)?.0)
            }
        }
        Ok(pending)
    }

    fn payload_key(&self, id: Uuid, path: &str) -> String {
        match self.protection() {
            Protection::Encrypted => format!("data-{}.bin", id.simple()),
            Protection::Original => format!(
                "data-{}-{}",
                id.simple(),
                path.rsplit('/').next().unwrap_or_default()
            ),
        }
    }

    /// Freeze source bytes before publishing. A successful stage survives a
    /// restart, including an interrupted or uncertain network operation.
    pub async fn stage(
        &self,
        base: &Catalog,
        mut change: Mutation,
        source: Option<&Path>,
        ctx: &Context,
    ) -> Result<Version> {
        self.objects.require_write()?;
        ctx.check_append()?;
        change.parents.sort();
        if change.operation.is_nil() || change.object.is_nil() || change.parents.len() > 1024 {
            return Err(Error::Invalid);
        }
        let op = change.operation;
        let path = normalize_path(&change.path)?;
        if self.local(op, "pending").try_exists()? || base.operation(op).is_some() {
            return Err(Error::Stale);
        }
        let mut version = Version {
            id: op,
            object_id: change.object,
            path,
            parents: change.parents,
            writer: self.writer,
            created_ms: timestamp()?,
            change: change.change,
            content: None,
        };
        base.validate_change(&version)?;
        version.content = match version.change {
            Change::Save => {
                let source = source.ok_or(Error::Invalid)?;
                if !fs::symlink_metadata(source)?.is_file() {
                    return Err(Error::Invalid);
                }
                let file = scratch(&self.objects.work)?;
                let mode = match self.protection() {
                    Protection::Encrypted => Transform::Encrypt,
                    Protection::Original => Transform::Plain,
                };
                let clear = self.key.transform(op, source, &file, mode, ctx).await?;
                if Fingerprint::of_file(source, ctx).await? != clear {
                    return Err(Error::Stale);
                }
                let wire = Fingerprint::of_file(&file, ctx).await?;
                file.persist_noclobber(self.local(op, "payload"))
                    .map_err(|_| Error::Local)?;
                Some(Content {
                    id: op,
                    key: self.payload_key(op, &version.path),
                    wire,
                    clear,
                })
            }
            Change::Remove => None,
            Change::Move => base.current(change.object)?.content.clone(),
            Change::Restore { from } | Change::Resolve { from } => {
                let previous = base.get(change.object, from)?;
                if previous.deleted() {
                    return Err(Error::Missing);
                }
                if matches!(version.change, Change::Resolve { .. })
                    && !version.parents.contains(&from)
                {
                    return Err(Error::Stale);
                }
                previous.content.clone()
            }
        };
        let bytes = self.key.seal(&op.to_string(), &version)?;
        if bytes.len() as u64 > MAX_RECORD {
            return Err(Error::Limit);
        }
        persist(&self.local(op, "pending"), &bytes)?;
        Ok(version)
    }

    /// Recheck after staging. Races after this check become sibling commits,
    /// never last-writer-wins replacement. A retry uses the same encrypted bytes.
    pub async fn publish(&self, op: Uuid, ctx: &Context) -> Result<Version> {
        self.objects.require_write()?;
        ctx.check_append()?;
        let (version, bytes) = self.read_pending(op)?;
        let catalog = self.catalog(ctx).await?;
        if let Some(committed) = catalog.operation(op) {
            if *committed != version {
                return Err(Error::Ambiguous);
            }
            // After a crash the revision may be visible before the payload
            // is readable. Never discard the last local copy on a name alone.
            if let Some(content) = &version.content {
                self.objects
                    .reconcile(&content.key, content.wire, ctx)
                    .await?;
            }
        } else {
            catalog.validate_change(&version)?;
            if let Some(content) = &version.content {
                if content.id == op {
                    let upload = Upload {
                        path: &self.local(op, "payload"),
                        fingerprint: content.wire,
                        operation: op,
                    };
                    self.objects.append(&content.key, &upload, ctx).await?;
                } else {
                    self.objects
                        .reconcile(&content.key, content.wire, ctx)
                        .await?;
                }
            }
            let fingerprint = Fingerprint::of_bytes(&bytes);
            let digest = hex::encode(fingerprint.sha256);
            let key = format!("rev-{}-{digest}", op.simple());
            let upload = Upload {
                path: &self.local(op, "pending"),
                fingerprint,
                operation: op,
            };
            self.objects.append(&key, &upload, ctx).await?;
            // The read-back above is already an observation. Record it before
            // discarding the draft, even if we exit before the first refresh.
            // On a local failure the next publish reconciles the pending op.
            fs::File::create(self.objects.work.join("seen").join(digest))?.sync_all()?;
        }
        self.discard(op)?;
        Ok(version)
    }

    /// Does not delete remote content, even if a previous upload was uncertain.
    pub fn discard(&self, op: Uuid) -> Result<()> {
        self.objects.require_write()?;
        for ext in ["resume", "pending", "payload"] {
            if let Err(e) = fs::remove_file(self.local(op, ext))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(Error::Local);
            }
        }
        Ok(())
    }

    /// The destination is chosen by the trusted host. Verify in a sibling
    /// temporary file, then publish without clobbering an existing local file.
    pub async fn export(&self, version: &Version, destination: &Path, ctx: &Context) -> Result<()> {
        let content = version.content.as_ref().ok_or(Error::Missing)?;
        let (file, actual) = self
            .objects
            .read(&content.key, content.wire.length, ctx)
            .await?;
        if actual != content.wire {
            return Err(Error::Integrity);
        }
        self.write_verified(content, &file, destination, ctx).await
    }

    /// Save a frozen local draft without fetching the current head. This is
    /// also available when the base has advanced and publishing is stale.
    pub async fn export_pending(&self, op: Uuid, destination: &Path, ctx: &Context) -> Result<()> {
        let (record, _) = self.read_pending(op)?;
        let content = record
            .content
            .as_ref()
            .filter(|v| v.id == op)
            .ok_or(Error::Missing)?;
        let file = self.local(op, "payload");
        if Fingerprint::of_file(&file, ctx).await? != content.wire {
            return Err(Error::Integrity);
        }
        self.write_verified(content, &file, destination, ctx).await
    }

    async fn write_verified(
        &self,
        content: &Content,
        file: &Path,
        destination: &Path,
        ctx: &Context,
    ) -> Result<()> {
        let temp = scratch(destination.parent().ok_or(Error::Invalid)?)?;
        let mode = match self.protection() {
            Protection::Encrypted => Transform::Decrypt(content.clear.length),
            Protection::Original => Transform::Plain,
        };
        let clear = self
            .key
            .transform(content.id, file, &temp, mode, ctx)
            .await?;
        if clear != content.clear {
            return Err(Error::Integrity);
        }
        ctx.check()?;
        temp.persist_noclobber(destination).map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::NameConflict
            } else {
                Error::Local
            }
        })?;
        Ok(())
    }
}
