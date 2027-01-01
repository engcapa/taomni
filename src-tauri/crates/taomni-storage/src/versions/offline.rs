//! Authenticated, device-local views for disconnected edits. Publishing always
//! reopens the authoritative Drive catalog and checks every expected parent.
use super::*;
use std::{collections::BTreeMap, io::Write};

const INDEX: &str = "offline-index";
const MAX_INDEX: u64 = 128 * 1024 * 1024;

impl VersionedStore {
    pub(super) fn replace_local<T: Serialize>(
        &self,
        path: &Path,
        purpose: &str,
        data: &T,
    ) -> Result<()> {
        let bytes = self.key.seal(purpose, data)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.objects.work)?;
        temp.write_all(&bytes)?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|_| Error::Local)?;
        #[cfg(unix)]
        fs::File::open(&self.objects.work)?.sync_all()?;
        Ok(())
    }

    pub(super) fn cache_catalog(&self, catalog: &Catalog, extra: Option<&Version>) -> Result<()> {
        // Use an encrypted index of the existing authenticated envelopes. A
        // record may have just been acknowledged, before the next list pass.
        let mut records = catalog.records().collect::<Vec<_>>();
        if let Some(version) = extra
            && catalog.operation(version.id).is_none()
        {
            records.push(version);
        }
        records.sort_by_key(|v| v.id);
        let path = self.objects.work.join(INDEX);
        let bytes = serde_json::to_vec(&records).map_err(|_| Error::Format)?;
        if bytes.len() as u64 + 32 > MAX_INDEX {
            // Over-budget indexes must not invalidate an otherwise valid online save.
            if path.try_exists()? {
                fs::remove_file(&path)?;
            }
            return Ok(());
        }
        if let Ok(prior) = self.cached_catalog()
            && prior.records().eq(records.iter().copied())
        {
            return Ok(());
        }
        self.replace_local(&path, INDEX, &records)
    }

    pub fn cached_catalog(&self) -> Result<Catalog> {
        let path = self.objects.work.join(INDEX);
        if !path.try_exists()? {
            return Err(Error::NotCached);
        }
        let md = path.symlink_metadata()?;
        if !md.is_file() || md.len() > MAX_INDEX {
            return Err(Error::Integrity);
        }
        Catalog::build(self.key.open(INDEX, &fs::read(path)?)?)
    }

    /// Parents are ordered before children even across clock jumps. Manual
    /// drafts and their dependants never enter the automatic publish set.
    pub fn ordered_pending(&self) -> Result<Vec<Version>> {
        let mut waiting = self
            .pending()?
            .into_iter()
            .map(|v| (v.id, v))
            .collect::<BTreeMap<_, _>>();
        let mut blocked = BTreeSet::new();
        let mut ready = vec![];
        while !waiting.is_empty() {
            let ids: Vec<_> = waiting
                .iter()
                .filter(|(_, v)| !v.parents.iter().any(|p| waiting.contains_key(p)))
                .map(|(id, _)| *id)
                .collect();
            if ids.is_empty() {
                return Err(Error::Integrity);
            }
            for id in ids {
                let record = waiting.remove(&id).ok_or(Error::Integrity)?;
                if !self.retry_permitted(id)? || record.parents.iter().any(|p| blocked.contains(p))
                {
                    blocked.insert(id);
                } else {
                    ready.push(record);
                }
            }
        }
        Ok(ready)
    }

    /// Allow successive offline saves, including re-opening a newly created
    /// file. Never treat a stale local branch as a replacement for the cloud.
    pub fn editing_catalog(&self, base: Catalog) -> Result<Catalog> {
        let mut view = base;
        for version in self.ordered_pending()? {
            if let Some(prior) = view.operation(version.id) {
                if *prior != version {
                    return Err(Error::Integrity);
                }
            } else if matches!(version.change, Change::Save)
                && view.validate_change(&version).is_ok()
            {
                let mut records: Vec<_> = view.records().cloned().collect();
                records.push(version);
                view = Catalog::build(records)?;
            }
        }
        Ok(view)
    }

    pub fn is_queued(&self, op: Uuid) -> Result<bool> {
        Ok(self.local(op, "pending").try_exists()? && self.retry_permitted(op)?)
    }
}
