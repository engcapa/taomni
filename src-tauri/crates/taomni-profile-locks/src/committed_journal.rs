//! Strict subset of the original restore protocol. The journal contains
//! absolute paths. These are compared with the production destinations
//! and ordinal order and are never used to open an object.
use crate::{previous_agent::valid_id, safety_copy::MEMBERS};
use serde::{Deserialize, Deserializer};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[path = "uncommitted_inputs.rs"]
pub(crate) mod inputs;
#[path = "retained_input.rs"]
pub(crate) mod retained;
#[path = "staged_copies.rs"]
pub(crate) mod staged_copies;
#[path = "staged_group.rs"]
pub(crate) mod staged_group;

pub(crate) const SESSION: [&str; 4] = [
    "taomni.db",
    "taomni.db-wal",
    "taomni.db-shm",
    "taomni.db-journal",
];
pub(crate) const NOTES: [&str; 4] = [
    "notes.db",
    "notes.db-wal",
    "notes.db-shm",
    "notes.db-journal",
];
pub(crate) const LIMIT: u64 = 8 * 1024 * 1024 * 1024;
pub(crate) const CONTROL_LIMIT: usize = 64 * 1024;
pub(crate) const STATE_LIMIT: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalMember {
    pub ordinal: u32,
    pub name: &'static str,
    pub bytes: u64,
    pub change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalReview {
    pub id: String,
    pub members: Vec<JournalMember>,
    pub guarded_files: usize,
}

impl JournalReview {
    pub fn remaining(&self) -> usize {
        self.members.iter().filter(|m| m.change).count()
    }

    pub(crate) fn find(&self, id: &str, ordinal: u32) -> Option<&JournalMember> {
        if self.id != id || !valid_id(id) {
            return None;
        }
        let mut rows = self.members.iter().filter(|m| m.ordinal == ordinal);
        let target = rows.next()?;
        (target.change && MEMBERS.contains(&target.name) && rows.next().is_none()).then_some(target)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct State {
    format_version: u16,
    generation: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    #[serde(default, deserialize_with = "present")]
    staged_objects_v1: Option<Vec<String>>,
    agent_copies: Rotation,
    entries: Vec<Rollback>,
    committed: bool,
    plugin_owners: Vec<String>,
    profile_generation: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rotation {
    directory: String,
    previous: [Option<String>; 4],
}

fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(de: D) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rollback {
    path: String,
    saved: String,
    existed: bool,
    #[serde(default, deserialize_with = "present")]
    saved_sha256: Option<String>,
}

// Only directly reviewed archives have this shape. A resumed tree has an
// additional binding that must be verified by the original recovery path.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    staged_at: i64,
    manifest: Manifest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Manifest {
    format_version: u32,
    app_name: String,
    app_version: String,
    created_at: i64,
    backup_scope: String,
    #[serde(rename = "encrypted")]
    _encrypted: bool,
    files: Vec<ArchiveFile>,
    #[serde(default, deserialize_with = "present")]
    provenance: Option<Provenance>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Provenance {
    snapshot_id: String,
    device_id: String,
    device_name: String,
    source_kind: String,
    source_schema_version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ArchiveFile {
    path: String,
    sha256: String,
    size_bytes: u64,
}

pub(crate) struct Saved {
    pub name: &'static str,
    pub sha256: String,
}

pub(crate) type Staged = BTreeMap<&'static str, (String, u64)>;

pub(crate) struct Plan {
    pub id: String,
    pub stage: Staged,
    // Distinct from lexical journal ordinals. Only an uncommitted
    // instruction can identify the forward sequence being inspected.
    pub replacement_order: Vec<&'static str>,
    pub previous: [Option<String>; 4],
    pub numbered: BTreeMap<u32, Saved>,
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

fn same(input: &str, known: &Path) -> bool {
    // A normal drive path and the canonicalized verbatim drive spelling
    // may refer to the same pinned root. Never translate a verbatim slash,
    // trim trailing components, fold case or perform path reduction.
    fn normalize(raw: &str) -> Option<String> {
        if let Some(drive) = raw.strip_prefix(r"\\?\") {
            if drive.contains('/')
                || !drive.as_bytes().first()?.is_ascii_alphabetic()
                || !drive.get(1..)?.starts_with(":\\")
            {
                return None;
            }
            return Some(drive.to_owned());
        }
        Some(raw.replace('/', "\\"))
    }
    let Some(path) = known.to_str().and_then(normalize) else {
        return false;
    };
    normalize(input).is_some_and(|candidate| candidate == path)
}

fn staged(intent: Intent) -> Option<(Staged, Vec<&'static str>)> {
    let manifest = intent.manifest;
    if manifest.app_name != "Taomni"
        || manifest.format_version != 1
        || manifest.app_version.trim().is_empty()
        || !matches!(manifest.backup_scope.as_str(), "custom" | "core" | "full")
        || manifest.created_at <= 0
        || intent.staged_at < manifest.created_at
        || !(1..=3).contains(&manifest.files.len())
    {
        return None;
    }
    if let Some(src) = manifest.provenance
        && (src.source_kind != "taomni"
            || src.source_schema_version != 1
            || !valid_id(&src.snapshot_id)
            || !valid_id(&src.device_id)
            || src.device_name.len() > 1024)
    {
        return None;
    }
    let mut stage = BTreeMap::new();
    let mut order = Vec::new();
    let mut total = 0u64;
    for item in manifest.files {
        let name = match item.path.as_str() {
            "databases/orchestration.db" => MEMBERS[0],
            "databases/taomni.db" => SESSION[0],
            "databases/notes.db" => NOTES[0],
            _ => return None,
        };
        order.push(name);
        total = total.checked_add(item.size_bytes)?;
        if item.size_bytes == 0
            || total > LIMIT
            || !digest(&item.sha256)
            || stage.insert(name, (item.sha256, item.size_bytes)).is_some()
        {
            return None;
        }
    }
    stage.contains_key(MEMBERS[0]).then_some((stage, order))
}

// Only the authorized, direct restore path can bind an intact residue.
// Existing partially cleaned or resumed trees do not qualify.
pub(crate) const REMAINDER_LIMIT: u64 = 64 * 1024 * 1024;

pub(crate) fn pending_manifest(intent: &[u8]) -> Option<Staged> {
    if intent.len() > CONTROL_LIMIT {
        return None;
    }
    let (stage, _) = staged(serde_json::from_slice(intent).ok()?)?;
    if (stage.contains_key(NOTES[0]) && !stage.contains_key(SESSION[0]))
        || stage
            .values()
            .any(|(sha, _)| sha.bytes().all(|x| x == b'0'))
        || stage.values().map(|v| v.1).sum::<u64>() > REMAINDER_LIMIT
    {
        return None;
    }
    Some(stage)
}

/// A database from the same complete, directly restored staging package.
/// No caller-supplied filename, alias, sidecar or ordinal reaches an open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingCompanion {
    Sessions,
    Notes,
}

impl PendingCompanion {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sessions => SESSION[0],
            Self::Notes => NOTES[0],
        }
    }

    // pending_primaries returns sorted primary names, never archive order.
    pub(crate) fn target(self, names: &[&str]) -> Option<&'static str> {
        let full = names == [NOTES[0], MEMBERS[0], SESSION[0]];
        let two = names == [MEMBERS[0], SESSION[0]];
        (full || (self == Self::Sessions && two)).then_some(self.name())
    }
}

// Only an independently witnessed prefix in the direct cleanup order
// is eligible. Neither directory enumeration nor archive order is an
// authorization. The original Agent primary is always removed last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailPrimary {
    Agent,
    Sessions,
}

impl TailPrimary {
    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => MEMBERS[0],
            Self::Sessions => SESSION[0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StagePrefix {
    pub removed: &'static [&'static str],
    pub remaining: &'static [&'static str],
}

impl StagePrefix {
    pub(crate) fn from_names(original: &[&str], cleared: usize) -> Option<Self> {
        const TWO: [&str; 2] = [MEMBERS[0], SESSION[0]];
        const THREE: [&str; 3] = [NOTES[0], MEMBERS[0], SESSION[0]];
        const FIRST: [&str; 1] = [NOTES[0]];
        const SECOND: [&str; 1] = [SESSION[0]];
        const BOTH: [&str; 2] = [NOTES[0], SESSION[0]];
        const LAST: [&str; 1] = [MEMBERS[0]];
        if original == TWO && cleared == 1 {
            Some(Self {
                removed: &SECOND,
                remaining: &LAST,
            })
        } else if original == THREE && cleared == 1 {
            Some(Self {
                removed: &FIRST,
                remaining: &TWO,
            })
        } else if original == THREE && cleared == 2 {
            Some(Self {
                removed: &BOTH,
                remaining: &LAST,
            })
        } else {
            None
        }
    }

    pub(crate) fn from_plan(plan: &Plan, cleared: usize) -> Option<Self> {
        Self::from_names(&pending_primaries(plan)?, cleared)
    }

    pub(crate) fn allows(self, role: TailPrimary) -> bool {
        self.remaining.contains(&role.name())
    }
}

pub(crate) fn pending_primaries(plan: &Plan) -> Option<Vec<&'static str>> {
    if !plan.stage.is_empty() || !plan.replacement_order.is_empty() {
        return None;
    }
    let mut names = vec![];
    for primary in [MEMBERS[0], SESSION[0], NOTES[0]] {
        if plan.numbered.values().any(|v| v.name == primary) {
            names.push(primary);
        }
    }
    if names.first() != Some(&MEMBERS[0])
        || (names.contains(&NOTES[0]) && !names.contains(&SESSION[0]))
    {
        return None;
    }
    names.sort_unstable();
    Some(names)
}

pub(crate) fn parse(profile: &Path, state: &[u8], intent: &[u8], journal: &[u8]) -> Option<Plan> {
    parse_phase(profile, state, intent, journal, true)
}

// An uncommitted document is never admitted by any rotation entry point.
// The offline owner must also prove every current role and exact version.
// A journal bit alone never authorizes a numbered file selection.
pub(crate) fn parse_uncommitted(
    profile: &Path,
    state: &[u8],
    intent: &[u8],
    journal: &[u8],
) -> Option<Plan> {
    parse_phase(profile, state, intent, journal, false)
}

fn parse_phase(
    profile: &Path,
    state: &[u8],
    intent: &[u8],
    journal: &[u8],
    committed: bool,
) -> Option<Plan> {
    if state.len() > STATE_LIMIT || intent.len() > CONTROL_LIMIT || journal.len() > CONTROL_LIMIT {
        return None;
    }
    let archive = staged(serde_json::from_slice(intent).ok()?)?;
    roles(profile, state, journal, committed, Some(archive))
}

// Pure layout check only. Windows additionally requires an independent
// exact commit digest, both missing controls, and two complete published
// sets. A present intent must always go through parse() instead.
pub(crate) fn parse_closed(profile: &Path, state: &[u8], journal: &[u8]) -> Option<Plan> {
    roles(profile, state, journal, true, None)
}

fn roles(
    profile: &Path,
    state: &[u8],
    journal: &[u8],
    committed: bool,
    archive: Option<(Staged, Vec<&'static str>)>,
) -> Option<Plan> {
    if state.len() > STATE_LIMIT || journal.len() > CONTROL_LIMIT {
        return None;
    }
    let state: State = serde_json::from_slice(state).ok()?;
    let journal: Journal = serde_json::from_slice(journal).ok()?;
    // These digests belong to the committing app's cleanup. Validate
    // the shape but never grant a repair, infer an archive or authorize
    // a missing object from the new field.
    if let Some(objects) = &journal.staged_objects_v1
        && (!committed
            || objects.len() != journal.entries.len() / 4 + 2
            || !(3..=5).contains(&objects.len())
            || objects
                .iter()
                .enumerate()
                .any(|(i, key)| !digest(key) || objects[..i].contains(key)))
    {
        return None;
    }
    let rotation = journal.agent_copies;
    let id = rotation.directory.strip_prefix("restore-")?;
    if journal.committed != committed
        || !journal.plugin_owners.is_empty()
        || !valid_id(id)
        || state.format_version != 1
        || state.generation != journal.profile_generation
        || !valid_id(&state.generation)
        || rotation.previous.iter().flatten().any(|v| !digest(v))
        || (rotation.previous[0].is_none() && rotation.previous.iter().any(Option::is_some))
    {
        return None;
    }
    // The producer numbers the sorted BTreeSet of *all* destinations
    // before testing existence. It does not number the MEMBERS array.
    let mut destinations = BTreeSet::new();
    let closed = archive.is_none();
    let (stage, order) = if let Some((stage, order)) = archive {
        for family in [MEMBERS, SESSION, NOTES] {
            if stage.contains_key(family[0]) {
                destinations.extend(family);
            }
        }
        (stage, order)
    } else {
        // Never invent staging hashes or reconstruct the removed manifest.
        // The journal itself fixes all expected paths and skipped slots.
        let count = match journal.entries.len() {
            4 => 1,
            8 => 2,
            12 => 3,
            _ => return None,
        };
        for family in [MEMBERS, SESSION, NOTES].into_iter().take(count) {
            destinations.extend(family);
        }
        if !committed {
            return None;
        }
        (Staged::new(), vec![])
    };
    if destinations.len() != journal.entries.len() {
        return None;
    }
    let mandatory = [MEMBERS[0], SESSION[0], NOTES[0]]
        .into_iter()
        .filter(|name| destinations.contains(*name))
        .collect::<Vec<_>>();
    let directory = profile.join("backups").join(&rotation.directory);
    let mut present = BTreeSet::new();
    let mut numbered = BTreeMap::new();
    for (ordinal, (name, item)) in destinations.into_iter().zip(journal.entries).enumerate() {
        if !same(&item.path, &profile.join(name))
            || !same(&item.saved, &directory.join(ordinal.to_string()))
            || item.existed != item.saved_sha256.is_some()
        {
            return None;
        }
        if let Some(sha256) = item.saved_sha256 {
            if !digest(&sha256) {
                return None;
            }
            present.insert(name);
            numbered.insert(ordinal as u32, Saved { name, sha256 });
        }
    }
    // The uncommitted mode admits only families with a saved primary.
    // Complete absence cannot attest which version a restore would replace.
    if ((!committed || closed) && mandatory.iter().any(|name| !present.contains(*name)))
        || !present.contains(MEMBERS[0])
        || [SESSION, NOTES].into_iter().any(|family| {
            !present.contains(family[0]) && family[1..].iter().any(|name| present.contains(name))
        })
    {
        return None;
    }
    Some(Plan {
        id: id.to_owned(),
        stage,
        replacement_order: if committed { vec![] } else { order },
        previous: rotation.previous,
        numbered,
    })
}

impl Plan {
    // The original (non-retry) cleanup occurs only after *every*
    // non-Agent compatibility copy. No missing or additional role is safe.
    pub(crate) fn closed_companions(&self, present: impl Fn(&str) -> bool) -> Option<usize> {
        if !self.stage.is_empty() || !self.replacement_order.is_empty() {
            return None;
        }
        let mut guarded = 0;
        for name in SESSION.into_iter().chain(NOTES) {
            let exists = self.numbered.values().any(|saved| saved.name == name);
            if present(name) != exists {
                return None;
            }
            guarded += usize::from(exists);
        }
        Some(guarded)
    }

    /// Validate the complete original role set against independently
    /// pinned current files. Missing ordinals include every absent sidecar.
    /// The active names come from fixed SQLite families, never JSON paths.
    pub(crate) fn matching_active(
        &self,
        mut matches: impl FnMut(&'static str, Option<&str>) -> bool,
    ) -> Option<(usize, usize)> {
        let mut originals = self
            .numbered
            .values()
            .map(|v| (v.name, v.sha256.as_str()))
            .collect::<BTreeMap<_, _>>();
        if originals.len() != self.numbered.len() || !self.stage.contains_key(MEMBERS[0]) {
            return None;
        }
        let mut absent = 0;
        for family in [MEMBERS, SESSION, NOTES] {
            if !self.stage.contains_key(family[0]) {
                continue;
            }
            if !originals.contains_key(family[0]) {
                return None;
            }
            for name in family {
                let expected = originals.remove(name);
                if !matches(name, expected) {
                    return None;
                }
                absent += usize::from(expected.is_none());
            }
        }
        let files = self.numbered.len();
        (originals.is_empty() && files + absent == self.stage.len() * 4).then_some((files, absent))
    }
}

#[path = "replacement_progress.rs"]
mod replacement;
#[cfg(windows)]
pub(crate) use replacement::Observed;
#[cfg(windows)]
pub use replacement::ReplacementProgress;

#[path = "rotation_progress.rs"]
mod progress;
#[cfg(windows)]
pub use progress::RotationProgress;

#[cfg(test)]
#[path = "committed_journal_tests.rs"]
mod tests;
