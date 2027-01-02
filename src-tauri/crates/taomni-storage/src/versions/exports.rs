use super::*;

impl VersionedStore {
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
        let temp = self.verified_temp(content, file, destination, ctx).await?;
        temp.persist_noclobber(destination).map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                Error::NameConflict
            } else {
                Error::Local
            }
        })?;
        Ok(())
    }

    pub(super) async fn verified_temp(
        &self,
        content: &Content,
        file: &Path,
        destination: &Path,
        ctx: &Context,
    ) -> Result<tempfile::TempPath> {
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
        Ok(temp)
    }
}
