use crate::{Error, Fingerprint, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

/// Logical paths never double as paths on the user's local filesystem.
pub fn normalize_path(path: &str) -> Result<String> {
    let name: String = path.nfc().collect();
    if name.is_empty()
        || name.len() > 1024
        || name.contains(['\\', ':'])
        || name.chars().any(char::is_control)
        || name
            .split('/')
            .any(|s| s.trim() != s || matches!(s, "" | "." | "..") || s.len() > 160)
    {
        return Err(Error::Invalid);
    }
    Ok(name)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Protection {
    Encrypted,
    Original,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Change {
    Save,
    Move,
    Remove,
    Restore { from: Uuid },
    Resolve { from: Uuid },
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Content {
    pub id: Uuid,
    pub key: String,
    pub wire: Fingerprint,
    pub clear: Fingerprint,
}

/// Version IDs double as operation IDs. Time and writer are for display only.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub object_id: Uuid,
    pub id: Uuid,
    pub parents: Vec<Uuid>,
    pub path: String,
    pub change: Change,
    pub created_ms: u64,
    pub writer: Uuid,
    pub(crate) content: Option<Content>,
}

impl Version {
    pub fn fingerprint(&self) -> Result<Fingerprint> {
        self.content.as_ref().map(|c| c.clear).ok_or(Error::Missing)
    }
    pub fn size(&self) -> Option<u64> {
        self.content.as_ref().map(|c| c.clear.length)
    }
    pub fn deleted(&self) -> bool {
        self.content.is_none()
    }
}

#[derive(Default)]
pub struct Catalog {
    versions: BTreeMap<Uuid, Version>,
    heads: BTreeMap<Uuid, BTreeSet<Uuid>>,
    ordered: BTreeMap<Uuid, Vec<Uuid>>,
}

impl Catalog {
    pub(crate) fn records(&self) -> impl Iterator<Item = &Version> {
        self.versions.values()
    }
    pub(crate) fn build(records: Vec<Version>) -> Result<Self> {
        let mut index = Self::default();
        for r in records {
            if r.id.is_nil()
                || r.object_id.is_nil()
                || normalize_path(&r.path)? != r.path
                || r.parents.len() > 1024
                || r.parents.windows(2).any(|w| w[0] >= w[1])
                || (r.change == Change::Remove) != r.deleted()
            {
                return Err(Error::Integrity);
            }
            let id = r.id;
            if index.versions.get(&id).is_some_and(|old| old != &r) {
                return Err(Error::Ambiguous);
            }
            index.versions.insert(id, r);
        }

        let mut children: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
        let mut remaining = BTreeMap::new();
        let mut ready = BTreeSet::new();
        for record in index.versions.values() {
            for parent in &record.parents {
                let base = index
                    .get(record.object_id, *parent)
                    .map_err(|_| Error::Incomplete)?;
                children.entry(base.id).or_default().push(record.id);
            }
            if let Some(content) = &record.content {
                let source = index
                    .get(record.object_id, content.id)
                    .map_err(|_| Error::Incomplete)?;
                if source.change != Change::Save || source.content.as_ref() != Some(content) {
                    return Err(Error::Integrity);
                }
            }
            if record.parents.is_empty() {
                if record.change != Change::Save {
                    return Err(Error::Integrity);
                }
                ready.insert(record.id);
            }
            remaining.insert(record.id, record.parents.len());
        }
        // Iterative topological ordering also detects cycles and deep chains.
        while let Some(id) = ready.pop_first() {
            let object = index.versions[&id].object_id;
            index.ordered.entry(object).or_default().push(id);
            let Some(next) = children.get(&id) else {
                index.heads.entry(object).or_default().insert(id);
                continue;
            };
            for child in next {
                let n = remaining.get_mut(child).ok_or(Error::Integrity)?;
                *n -= 1;
                if *n == 0 {
                    ready.insert(*child);
                }
            }
        }
        if remaining.values().any(|v| *v != 0) {
            return Err(Error::Integrity);
        }
        Ok(index)
    }

    /// Operation IDs are unique across a space, including different objects.
    pub fn operation(&self, id: Uuid) -> Option<&Version> {
        self.versions.get(&id)
    }

    pub fn objects(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.heads.keys().copied()
    }
    pub fn heads(&self, object: Uuid) -> Vec<Uuid> {
        self.heads
            .get(&object)
            .into_iter()
            .flatten()
            .copied()
            .collect()
    }
    pub fn current(&self, object: Uuid) -> Result<&Version> {
        match self.heads(object).as_slice() {
            [] => Err(Error::Missing),
            [id] => self.get(object, *id).and_then(|r| {
                if r.deleted() {
                    Err(Error::Missing)
                } else {
                    Ok(r)
                }
            }),
            _ => Err(Error::Conflict),
        }
    }
    pub fn get(&self, object: Uuid, id: Uuid) -> Result<&Version> {
        self.versions
            .get(&id)
            .filter(|r| r.object_id == object)
            .ok_or(Error::Missing)
    }
    pub fn history(&self, object: Uuid, offset: usize, limit: usize) -> Vec<&Version> {
        self.ordered
            .get(&object)
            .into_iter()
            .flatten()
            .rev()
            .skip(offset)
            .take(limit)
            .map(|id| &self.versions[id])
            .collect()
    }
    pub fn lookup(&self, path: &str) -> Result<Uuid> {
        let path = normalize_path(path)?.to_lowercase();
        let mut matches = self.heads.iter().filter(|(_, heads)| {
            heads.iter().any(|id| {
                let v = &self.versions[id];
                !v.deleted() && v.path.to_lowercase() == path
            })
        });
        let (&id, _) = matches.next().ok_or(Error::Missing)?;
        if matches.next().is_some() {
            return Err(Error::NameConflict);
        }
        Ok(id)
    }
    pub(crate) fn validate_change(&self, version: &Version) -> Result<()> {
        let current = self.heads(version.object_id);
        if version.parents != current {
            return Err(Error::Stale);
        }
        if current.len() > 1 && !matches!(version.change, Change::Resolve { .. } | Change::Remove) {
            return Err(Error::Conflict);
        }
        if version.change != Change::Remove {
            match self.lookup(&version.path) {
                Err(Error::Missing) => {}
                Ok(id) if id == version.object_id => {}
                _ => return Err(Error::NameConflict),
            }
        }
        if current.is_empty() {
            if version.change != Change::Save {
                return Err(Error::Missing);
            }
        } else if matches!(version.change, Change::Save | Change::Move) {
            let base = self.current(version.object_id)?;
            if version.change == Change::Save && base.path != version.path {
                return Err(Error::Stale);
            }
        }
        Ok(())
    }
}
