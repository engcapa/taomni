use crate::{
    Capabilities, Context, Error, Fingerprint, ObjectRef, Result, StorageProvider, Upload,
    provider::{ensure_dir, scratch},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Read,
    Append,
}

/// Only the trusted host can construct a grant. Callers may narrow it to
/// read-only but never receive the provider, credentials or physical locators.
#[derive(Clone)]
pub struct ObjectStore {
    provider: Arc<dyn StorageProvider>,
    pub(crate) namespace: Uuid,
    pub(crate) work: PathBuf,
    access: Access,
}

impl ObjectStore {
    pub async fn bind(
        provider: Arc<dyn StorageProvider>,
        namespace: Uuid,
        work: &Path,
        access: Access,
    ) -> Result<Self> {
        if namespace.is_nil() {
            return Err(Error::Invalid);
        }
        let work = ensure_dir(&work.join(namespace.simple().to_string())).await?;
        Ok(Self {
            provider,
            namespace,
            work,
            access,
        })
    }

    pub(crate) fn require_write(&self) -> Result<()> {
        if self.access == Access::Append {
            Ok(())
        } else {
            Err(Error::Permission)
        }
    }
    pub fn read_only(&self) -> Self {
        Self {
            access: Access::Read,
            ..self.clone()
        }
    }
    pub fn capabilities(&self, bytes: u64) -> Capabilities {
        self.provider.capabilities(bytes)
    }
    pub fn namespace(&self) -> Uuid {
        self.namespace
    }

    fn prefix(&self) -> String {
        format!("t1-{}-", self.namespace.simple())
    }

    fn physical(&self, key: &str) -> Result<String> {
        if key.is_empty()
            || key.len() > 210
            || matches!(key, "." | "..")
            || key
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\'))
        {
            return Err(Error::Invalid);
        }
        Ok(format!("{}{key}", self.prefix()))
    }

    pub(crate) async fn scan(&self, prefix: &str, ctx: &Context) -> Result<Vec<ObjectRef>> {
        let root = self.prefix();
        let full = if prefix.is_empty() {
            root.clone()
        } else {
            self.physical(prefix)?
        };
        let mut refs = Vec::new();
        let mut seen = HashSet::new();
        let mut cursor = None;
        loop {
            ctx.check()?;
            let page = self.provider.list(&full, cursor.as_deref(), ctx).await?;
            for mut entry in page.entries {
                if !entry.key.starts_with(&full) {
                    return Err(Error::Integrity);
                }
                entry.key.drain(..root.len());
                self.physical(&entry.key)?;
                refs.push(entry);
                if refs.len() > 100_000 {
                    return Err(Error::Limit);
                }
            }
            let Some(next) = page.next else { break };
            if next.is_empty() || !seen.insert(next.clone()) || seen.len() > 10_000 {
                return Err(Error::Integrity);
            }
            cursor = Some(next);
        }
        Ok(refs)
    }

    pub async fn list(&self, prefix: &str, ctx: &Context) -> Result<Vec<String>> {
        let mut keys: Vec<_> = self
            .scan(prefix, ctx)
            .await?
            .into_iter()
            .map(|o| o.key)
            .collect();
        keys.sort();
        keys.dedup();
        Ok(keys)
    }

    pub(crate) async fn fetch(
        &self,
        object: &ObjectRef,
        to: &Path,
        limit: u64,
        ctx: &Context,
    ) -> Result<Fingerprint> {
        let scoped = ObjectRef {
            key: self.physical(&object.key)?,
            locator: object.locator.clone(),
        };
        self.provider.download(&scoped, to, limit, ctx).await?;
        let hash = Fingerprint::of_file(to, ctx).await?;
        if hash.length > limit {
            return Err(Error::Limit);
        }
        Ok(hash)
    }

    /// Resolve all same-name candidates. An extra different object must never
    /// be hidden by the first match or by the order of Drive pages.
    pub async fn read(
        &self,
        key: &str,
        limit: u64,
        ctx: &Context,
    ) -> Result<(tempfile::TempPath, Fingerprint)> {
        self.physical(key)?;
        let mut found: Option<(tempfile::TempPath, Fingerprint)> = None;
        for object in self.scan(key, ctx).await?.iter().filter(|r| r.key == key) {
            let tmp = scratch(&self.work)?;
            let hash = self.fetch(object, &tmp, limit, ctx).await?;
            if found.as_ref().is_some_and(|(_, prior)| *prior != hash) {
                return Err(Error::Ambiguous);
            }
            found = Some((tmp, hash));
        }
        found.ok_or(Error::Missing)
    }

    pub async fn reconcile(&self, key: &str, expected: Fingerprint, ctx: &Context) -> Result<()> {
        match self.read(key, expected.length, ctx).await {
            Ok((_, hash)) if hash == expected => Ok(()),
            Ok(_) | Err(Error::Limit) => Err(Error::Integrity),
            Err(e) => Err(e),
        }
    }

    pub async fn append(&self, key: &str, upload: &Upload<'_>, ctx: &Context) -> Result<()> {
        if self.access != Access::Append {
            return Err(Error::Permission);
        }
        let physical = self.physical(key)?;
        let expected = upload.fingerprint;
        match self.reconcile(key, expected, ctx).await {
            Err(Error::Missing) => {}
            other => return other,
        }
        if Fingerprint::of_file(upload.path, ctx).await? != expected {
            return Err(Error::Integrity);
        }
        ctx.check()?;
        match self.provider.append(&physical, upload, ctx).await {
            Ok(object) if object.key == physical => {
                let tmp = scratch(&self.work)?;
                ctx.report("verifying", 0, Some(expected.length));
                self.provider
                    .download(&object, &tmp, expected.length, ctx)
                    .await?;
                if Fingerprint::of_file(&tmp, ctx).await? != expected {
                    return Err(Error::Integrity);
                }
            }
            Ok(_) => return Err(Error::Integrity),
            Err(Error::Unknown) => {}
            Err(error) => return Err(error),
        }
        match self.reconcile(key, expected, ctx).await {
            Err(Error::Missing) => Err(Error::Unknown),
            other => other,
        }
    }
}
