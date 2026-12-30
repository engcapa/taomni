//! Git v3 and v4 may carry one additional 16-bit word. One skip-worktree bit
//! does not prove the current file is unchanged. A lone intent-to-add
//! bit means the entry names a possible future file, not a staged blob.
use super::*;
use serde_json::{Value, json};

#[derive(Default, Serialize)]
pub(super) struct Flags {
    pub(super) skipped: BTreeSet<String>,
    pub(super) intent: BTreeMap<String, u32>,
}

impl Flags {
    pub(super) fn insert(
        &mut self,
        path: &str,
        mode: u32,
        oid: tree::Oid,
        bits: u16,
    ) -> Result<()> {
        // Reject unused/reserved bits, zero, both bits, sparse directory
        // records, anything assuming validity and all conflict stages.
        match bits {
            0x4000 if self.skipped.insert(path.to_owned()) => Ok(()),
            0x2000
                if &tree::blob(0).finalize()[..] == oid
                    && self.intent.insert(path.to_owned(), mode).is_none() =>
            {
                Ok(())
            }
            _ => Err(Issue::Unsupported),
        }
    }

    pub(super) fn invalidate(&self, root: &mut Cache) -> Result<()> {
        // All valid TREE nodes must be independently reconstructible.
        // An intent placeholder cannot make a node a valid staged tree.
        for path in self.intent.keys() {
            let mut directory = &mut *root;
            directory.contains_intent = true;
            let mut rest = path.as_str();
            while let Some((name, next)) = rest.split_once('/') {
                directory = directory.children.get_mut(name).ok_or(Issue::Identity)?;
                directory.contains_intent = true;
                rest = next;
            }
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    unchanged: usize,
    content_only: usize,
    mode_only: usize,
    content_and_mode: usize,
    index_only: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum DifferenceKind {
    Unchanged,
    ContentOnly,
    ModeOnly,
    ContentAndMode,
    IndexOnly,
}

pub(super) fn difference(
    mode: u32,
    oid: tree::Oid,
    disk: Option<&(u32, tree::Oid)>,
) -> DifferenceKind {
    let Some((other, bytes)) = disk else {
        return DifferenceKind::IndexOnly;
    };
    match (mode == *other, oid == *bytes) {
        (true, true) => DifferenceKind::Unchanged,
        (true, false) => DifferenceKind::ContentOnly,
        (false, true) => DifferenceKind::ModeOnly,
        (false, false) => DifferenceKind::ContentAndMode,
    }
}

impl Counts {
    fn add(&mut self, mode: u32, oid: tree::Oid, disk: Option<&(u32, tree::Oid)>) {
        match difference(mode, oid, disk) {
            DifferenceKind::Unchanged => self.unchanged += 1,
            DifferenceKind::ContentOnly => self.content_only += 1,
            DifferenceKind::ModeOnly => self.mode_only += 1,
            DifferenceKind::ContentAndMode => self.content_and_mode += 1,
            DifferenceKind::IndexOnly => self.index_only += 1,
        }
    }
}

impl Parsed {
    pub(in super::super) fn v3(&self) -> bool {
        self.extended.is_some() && !self.compressed
    }

    pub(in super::super) fn semantic(&self) -> Result<String> {
        match &self.extended {
            Some(flags) if self.compressed => {
                hash(&("retained.index.rows.v4", &self.entries, flags))
            }
            Some(flags) => hash(&("retained.index.rows.v3", &self.entries, flags)),
            None => hash(&("retained.index.rows.v1", &self.entries)),
        }
    }

    pub(in super::super) fn coverage(&self, disk: &Rows) -> Result<Value> {
        let flags = self.extended.as_ref().ok_or(Issue::Unsupported)?;
        names(disk.keys(), MAX_ENTRIES)?;
        let union: BTreeSet<_> = self
            .entries
            .keys()
            .chain(flags.intent.keys())
            .chain(disk.keys())
            .collect();
        names(union.into_iter(), MAX_ENTRIES * 2)?;

        let mut ordinary = Counts::default();
        let mut skipped = Counts::default();
        for (path, &(mode, oid)) in &self.entries {
            let counts = if flags.skipped.contains(path) {
                &mut skipped
            } else {
                &mut ordinary
            };
            counts.add(mode, oid, disk.get(path));
        }
        let present = flags
            .intent
            .keys()
            .filter(|k| disk.contains_key(*k))
            .count();
        let absent = flags.intent.len() - present;
        let outside = disk
            .keys()
            .filter(|k| !self.entries.contains_key(*k) && !flags.intent.contains_key(*k))
            .count();
        Ok(json!({
            "ordinary":ordinary,"skipped":skipped,"intentPresent":present,
            "intentMissing":absent,"diskOnly":outside
        }))
    }
}

#[cfg(test)]
#[path = "git_retained_extended_tests.rs"]
mod tests;
