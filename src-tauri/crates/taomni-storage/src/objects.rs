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

/// Local drafts are allowed offline. Before actual publication the host may
/// require a fresh authorization check against the directory it manages.
#[async_trait::async_trait]
pub trait AppendGuard: Send + Sync {
    async fn authorize(&self, namespace: Uuid, ctx: &Context) -> Result<()>;
}

/// Only the trusted host can construct a grant. Callers may narrow it to
/// read-only but never receive the provider, credentials or physical locators.
#[derive(Clone)]
pub struct ObjectStore {
    provider: Option<Arc<dyn StorageProvider>>,
    pub(crate) namespace: Uuid,
    pub(crate) work: PathBuf,
    access: Access,
    guards: Vec<Arc<dyn AppendGuard>>,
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
            provider: Some(provider),
            namespace,
            work,
            access,
            guards: vec![],
        })
    }

    /// Local pending operations remain recoverable even if the connection is
    /// gone. This handle cannot list, fetch or publish any cloud object.
    pub async fn local_drafts(namespace: Uuid, work: &Path) -> Result<Self> {
        if namespace.is_nil() {
            return Err(Error::Invalid);
        }
        let work = ensure_dir(&work.join(namespace.simple().to_string())).await?;
        Ok(Self {
            provider: None,
            namespace,
            work,
            access: Access::Append,
            guards: vec![],
        })
    }

    fn remote(&self) -> Result<&dyn StorageProvider> {
        self.provider.as_deref().ok_or(Error::Authorization)
    }

    pub(crate) fn require_write(&self) -> Result<()> {
        if self.access == Access::Append {
            Ok(())
        } else {
            Err(Error::Permission)
        }
    }
    pub fn guarded(mut self, guard: Arc<dyn AppendGuard>) -> Self {
        self.guards.push(guard);
        self
    }
    pub fn read_only(&self) -> Self {
        Self {
            access: Access::Read,
            ..self.clone()
        }
    }
    pub fn capabilities(&self, bytes: u64) -> Capabilities {
        self.provider
            .as_ref()
            .map(|p| p.capabilities(bytes))
            .unwrap_or_default()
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
            let page = self.remote()?.list(&full, cursor.as_deref(), ctx).await?;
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
        self.remote()?.download(&scoped, to, limit, ctx).await?;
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
        self.read_visible(key, limit, None, ctx).await
    }

    async fn read_visible(
        &self,
        key: &str,
        limit: u64,
        receipt: Option<&str>,
        ctx: &Context,
    ) -> Result<(tempfile::TempPath, Fingerprint)> {
        self.physical(key)?;
        let refs = self.scan(key, ctx).await?;
        // A previous copy with matching bytes cannot stand in for a newly
        // acknowledged locator that is still absent from the listing.
        if let Some(locator) = receipt
            && !refs.iter().any(|r| r.key == key && r.locator == locator)
        {
            return Err(Error::Missing);
        }
        let mut found: Option<(tempfile::TempPath, Fingerprint)> = None;
        for object in refs.iter().filter(|r| r.key == key) {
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
        self.require_write()?;
        ctx.check_append()?;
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
        for guard in &self.guards {
            guard.authorize(self.namespace, ctx).await?;
        }
        ctx.check_append()?;
        let receipt = match self.remote()?.append(&physical, upload, ctx).await {
            Ok(object) if object.key == physical && !object.locator.is_empty() => {
                Some(object.locator)
            }
            Ok(_) => return Err(Error::Integrity),
            Err(Error::Unknown) => None,
            Err(error) => return Err(error),
        };
        // Re-list after a write, including an ambiguous acknowledgement. Wait
        // briefly for visibility without repeating the write or downloading
        // every acknowledged payload twice.
        let mut delays = [250, 750, 1500].into_iter();
        loop {
            ctx.report("verifying", 0, Some(expected.length));
            match self
                .read_visible(key, expected.length, receipt.as_deref(), ctx)
                .await
            {
                Ok((_, hash)) if hash == expected => return Ok(()),
                Ok(_) | Err(Error::Limit) => return Err(Error::Integrity),
                Err(Error::Missing) => {
                    let millis = delays.next().ok_or(Error::Unknown)?;
                    ctx.run(tokio::time::sleep(std::time::Duration::from_millis(millis)))
                        .await?;
                }
                Err(e) => return Err(e),
            }
        }
    }
}
