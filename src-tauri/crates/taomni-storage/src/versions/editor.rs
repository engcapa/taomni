//! Bounded UTF-8 editing. Only the chosen wire format ever reaches disk.
//! Ordinary binary transfers continue to use the streaming file path.
use super::*;
use zeroize::Zeroizing;

const MAX_EDIT: u64 = 4 * 1024 * 1024;

pub(super) enum Source<'a> {
    File(&'a Path),
    Text(&'a str),
}

impl VersionedStore {
    pub async fn stage_text(
        &self,
        base: &Catalog,
        change: Mutation,
        text: &str,
        ctx: &Context,
    ) -> Result<Version> {
        if text.len() as u64 > MAX_EDIT {
            return Err(Error::Limit);
        }
        if text.contains('\0') || !matches!(change.change, Change::Save) {
            return Err(Error::Invalid);
        }
        self.freeze(base, change, Some(Source::Text(text)), ctx)
            .await
    }

    pub(super) async fn write_source(
        &self,
        op: Uuid,
        source: Source<'_>,
        file: &Path,
        ctx: &Context,
    ) -> Result<Fingerprint> {
        let mode = match self.protection() {
            Protection::Encrypted => Transform::Encrypt,
            Protection::Original => Transform::Plain,
        };
        match source {
            Source::File(source) => {
                if !fs::symlink_metadata(source)?.is_file() {
                    return Err(Error::Invalid);
                }
                let clear = self.key.transform(op, source, file, mode, ctx).await?;
                if Fingerprint::of_file(source, ctx).await? != clear {
                    return Err(Error::Stale);
                }
                Ok(clear)
            }
            Source::Text(text) => {
                let mut output = tokio::fs::File::create(file).await?;
                let fp = self
                    .key
                    .stream(
                        op,
                        text.as_bytes(),
                        text.len() as u64,
                        &mut output,
                        mode,
                        ctx,
                    )
                    .await?;
                output.sync_all().await?;
                Ok(fp)
            }
        }
    }

    pub async fn read_text(&self, version: &Version, ctx: &Context) -> Result<String> {
        let content = version.content.as_ref().ok_or(Error::Missing)?;
        if content.clear.length > MAX_EDIT || content.wire.length > MAX_EDIT + 4096 {
            return Err(Error::Limit);
        }
        let (file, wire) = self
            .objects
            .read(&content.key, content.wire.length, ctx)
            .await?;
        if wire != content.wire {
            return Err(Error::Integrity);
        }
        let text = self.decode_wire(content, &file, ctx).await?;
        self.cache_text(content, &text)?;
        Ok(text)
    }

    fn cache_text(&self, content: &Content, text: &str) -> Result<()> {
        let path = self.local(content.id, "text");
        self.replace_local(&path, &format!("text/{}", content.id), &text)
    }

    pub(super) async fn cache_payload(&self, version: &Version, ctx: &Context) -> Result<()> {
        let Some(content) = &version.content else {
            return Ok(());
        };
        let path = self.local(version.id, "payload");
        if content.id != version.id || content.clear.length > MAX_EDIT || !path.try_exists()? {
            return Ok(());
        }
        match self.decode_wire(content, &path, ctx).await {
            Ok(text) => self.cache_text(content, &text),
            Err(Error::Unsupported) => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub async fn local_text(&self, version: &Version, ctx: &Context) -> Result<String> {
        let content = version.content.as_ref().ok_or(Error::Missing)?;
        if content.clear.length > MAX_EDIT || content.wire.length > MAX_EDIT + 4096 {
            return Err(Error::Limit);
        }
        let path = self.local(content.id, "payload");
        if path.try_exists()? && self.is_queued(content.id)? {
            return self.decode_wire(content, &path, ctx).await;
        }
        let path = self.local(content.id, "text");
        if !path.try_exists()? {
            return Err(Error::NotCached);
        }
        let md = path.symlink_metadata()?;
        if !md.is_file() || md.len() > MAX_EDIT * 6 + 64 {
            return Err(Error::Integrity);
        }
        let text: String = self
            .key
            .open(&format!("text/{}", content.id), &fs::read(path)?)?;
        if Fingerprint::of_bytes(text.as_bytes()) != content.clear {
            return Err(Error::Integrity);
        }
        Ok(text)
    }

    async fn decode_wire(&self, content: &Content, file: &Path, ctx: &Context) -> Result<String> {
        let wire = Fingerprint::of_file(file, ctx).await?;
        if wire != content.wire {
            return Err(Error::Integrity);
        }
        let mode = match self.protection() {
            Protection::Encrypted => Transform::Decrypt(content.clear.length),
            Protection::Original => Transform::Plain,
        };
        let mut data = Zeroizing::new(Vec::with_capacity(content.clear.length as usize));
        let input = tokio::fs::File::open(file).await?;
        let fp = self
            .key
            .stream(content.id, input, wire.length, &mut *data, mode, ctx)
            .await?;
        if fp != content.clear {
            return Err(Error::Integrity);
        }
        ctx.check()?;
        if data.contains(&0) {
            return Err(Error::Unsupported);
        }
        std::str::from_utf8(&data)
            .map(str::to_owned)
            .map_err(|_| Error::Unsupported)
    }
}
