//! Original packed location witnesses, never a substitute for a lost
//! loose-object witness. One private local pack/index pair; no Git subprocess
//! or decompression during capture. All selected objects must be pack-only.
use super::*;
use packed_index::{Catalog, Entry, INDEX_BYTES, PACK_BYTES};

#[path = "git_retained_ofs_location.rs"]
mod ofs_location;
pub(super) use ofs_location::OfsPacked;

// Original REF publication evidence only; no owner observation route.
#[allow(dead_code)]
#[path = "git_retained_ref_location.rs"]
mod ref_location;
pub(super) use ref_location::RefPacked;

// Original mixed publication location only. Existing observation and
// owner routes cannot select this family.
#[allow(dead_code)]
#[path = "git_retained_mixed_location.rs"]
mod mixed_location;
pub(super) use mixed_location::MixedPacked;

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Files {
    name: String,
    pack: Stamp,
    index: Stamp,
}

#[derive(PartialEq, Eq, Serialize)]
struct Selected {
    oid: tree::Oid,
    entry: Entry,
}

struct Directories {
    // Full stamps for one view; use stable directory identities, not mtimes,
    // in the durable witness, allowing unrelated artifact fanout creation.
    common: Stamp,
    checkout: Stamp,
    objects: Stamp,
    info: Option<Stamp>,
    pack: Stamp,
}

impl Directories {
    fn read(probe: &Probe) -> Result<(Self, File, File)> {
        let common = stamp(&probe.common, true)?;
        let checkout = stamp(&probe.checkout, true)?;
        if checkout.0 != common.0 || checkout.7 & 0o7022 != 0 {
            return Err(Issue::UnsafeEntry);
        }
        let root = subdir(&probe.common, "objects")?.ok_or(Issue::Missing)?;
        let members = subdir(&root, "pack")?.ok_or(Issue::Missing)?;
        let info = subdir(&root, "info")?
            .as_ref()
            .map(|v| stamp(v, true))
            .transpose()?;
        let objects = stamp(&root, true)?;
        let pack = stamp(&members, true)?;
        for s in [Some(common), Some(objects), Some(pack), info]
            .into_iter()
            .flatten()
        {
            if s.0 != common.0 || s.7 & 0o7022 != 0 {
                return Err(Issue::UnsafeEntry);
            }
        }
        Ok((
            Self {
                common,
                checkout,
                objects,
                info,
                pack,
            },
            root,
            members,
        ))
    }
    fn identities(
        &self,
    ) -> (
        DirectoryId,
        DirectoryId,
        DirectoryId,
        Option<DirectoryId>,
        DirectoryId,
    ) {
        let id = |s: Stamp| (s.0, s.1, s.7);
        (
            id(self.common),
            id(self.checkout),
            id(self.objects),
            self.info.map(id),
            id(self.pack),
        )
    }
    fn same(&self, other: &Self) -> bool {
        self.common == other.common
            && self.checkout == other.checkout
            && self.objects == other.objects
            && self.info == other.info
            && self.pack == other.pack
    }
}

pub(super) struct Packed {
    files: Files,
    dirs: Directories,
    fans: BTreeMap<String, Option<Stamp>>,
    items: Vec<Selected>,
    index_sha256: String,
    pack_sha256: String,
}

fn names(pack: &File, device: u64, check: &mut impl FnMut() -> bool) -> Result<Files> {
    let mut common: Option<String> = None;
    let mut data = None;
    let mut index = None;
    for raw in Dir::read_from(pack).map_err(|_| Issue::Linkage)? {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let entry = raw.map_err(|_| Issue::Linkage)?;
        let name = entry.file_name().to_str().map_err(|_| Issue::Unsupported)?;
        if matches!(name, "." | "..") {
            continue;
        }
        let (stem, suffix) = name.rsplit_once('.').ok_or(Issue::Unsupported)?;
        let hex = stem
            .strip_prefix("pack-")
            .filter(|v| oid(v))
            .ok_or(Issue::Unsupported)?;
        if hex.len() != 40 || common.as_ref().is_some_and(|v| v != stem) {
            return Err(Issue::Conflict);
        }
        common.get_or_insert_with(|| stem.into());
        let mark = regular(pack, name)?.ok_or(Issue::Missing)?;
        // Same protected owner, direct single-link, immutable, no execute.
        if mark.0 != device || mark.7 & 0o7333 != 0 || mark.7 & 0o400 == 0 {
            return Err(Issue::UnsafeEntry);
        }
        match suffix {
            "pack" if data.is_none() && (33..=PACK_BYTES as u64).contains(&mark.2) => {
                data = Some(mark)
            }
            "idx" if index.is_none() && (1072..=INDEX_BYTES as u64).contains(&mark.2) => {
                index = Some(mark)
            }
            // Never silently ignore another pack, multi-pack index, reverse
            // index, promisor, kept or temporary file in this first format.
            _ => return Err(Issue::Unsupported),
        }
    }
    Ok(Files {
        name: common.ok_or(Issue::Missing)?,
        pack: data.ok_or(Issue::Missing)?,
        index: index.ok_or(Issue::Missing)?,
    })
}

fn read_member(
    dir: &File,
    name: &str,
    mark: Stamp,
    cap: usize,
    check: &mut impl FnMut() -> bool,
) -> Result<Zeroizing<Vec<u8>>> {
    let len = usize::try_from(mark.2).map_err(|_| Issue::Limit)?;
    if len > cap || regular(dir, name)? != Some(mark) {
        return Err(Issue::Identity);
    }
    let mut file = open_path(dir, Path::new(name), false).map_err(|_| Issue::Identity)?;
    if stamp(&file, false)? != mark {
        return Err(Issue::Identity);
    }
    let mut bytes = Zeroizing::new(vec![0u8; len]);
    for chunk in bytes.chunks_mut(64 * 1024) {
        if !check() {
            return Err(Issue::Interrupted);
        }
        file.read_exact(chunk).map_err(|_| Issue::Identity)?;
    }
    if file.read(&mut [0]).map_err(|_| Issue::Identity)? != 0
        || stamp(&file, false)? != mark
        || regular(dir, name)? != Some(mark)
    {
        return Err(Issue::Identity);
    }
    Ok(bytes)
}

fn inspect_absence(
    probe: &Probe,
    root: &File,
    kinds: &BTreeMap<tree::Oid, Kind>,
    device: u64,
    check: &mut impl FnMut() -> bool,
) -> Result<BTreeMap<String, Option<Stamp>>> {
    let mut left = 4096;
    tree::exact_spelling(&probe.common, "objects", &mut left)?;
    tree::exact_spelling(root, "info", &mut left)?;
    tree::exact_spelling(root, "pack", &mut left)?;
    if let Some(info) = subdir(root, "info")? {
        for name in ["alternates", "http-alternates", "alternates.lock"] {
            tree::exact_spelling(&info, name, &mut left)?;
            idle(&info, name)?;
        }
        directory(&info, device)?;
    }
    let mut fans = BTreeMap::new();
    for oid in kinds.keys() {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let text = hex::encode(oid);
        let (prefix, name) = text.split_at(2);
        if !fans.contains_key(prefix) {
            tree::exact_spelling(root, prefix, &mut left)?;
        }
        let folder = subdir(root, prefix)?;
        let mark = folder.as_ref().map(|p| stamp(p, true)).transpose()?;
        if fans.get(prefix).is_some_and(|v| *v != mark) {
            return Err(Issue::Identity);
        }
        if let Some(folder) = folder {
            directory(&folder, device)?;
            tree::exact_spelling(&folder, name, &mut left)?;
            // Even an invalid or dangling loose object makes the current
            // source ambiguous. Packed evidence is never a fallback reader.
            if regular(&folder, name)?.is_some() {
                return Err(Issue::Conflict);
            }
            tree::exact_spelling(&folder, &format!("{name}.lock"), &mut left)?;
            idle(&folder, &format!("{name}.lock"))?;
        }
        fans.insert(prefix.into(), mark);
    }
    Ok(fans)
}

// Read a single exact protected pair, never choose among multiple packs.
// Classify the validated frame explicitly: an error in a direct reader
// is not permission to fall back to an OFS reader (or conversely).
struct Pair {
    dirs: Directories,
    root: File,
    files: Files,
    bytes: Zeroizing<Vec<u8>>,
    index: Zeroizing<Vec<u8>>,
    expected: tree::Oid,
    fans: BTreeMap<String, Option<Stamp>>,
}

impl Pair {
    fn read(
        probe: &Probe,
        kinds: &BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let (dirs, root, pack) = Directories::read(probe)?;
        let fans = inspect_absence(probe, &root, kinds, dirs.common.0, check)?;
        let files = names(&pack, dirs.common.0, check)?;
        let bytes = read_member(
            &pack,
            &format!("{}.pack", files.name),
            files.pack,
            PACK_BYTES,
            check,
        )?;
        let index = read_member(
            &pack,
            &format!("{}.idx", files.name),
            files.index,
            INDEX_BYTES,
            check,
        )?;
        let expected = hex::decode(files.name.strip_prefix("pack-").ok_or(Issue::Identity)?)
            .map_err(|_| Issue::Identity)?
            .try_into()
            .map_err(|_| Issue::Identity)?;
        Ok(Self {
            dirs,
            root,
            files,
            bytes,
            index,
            expected,
            fans,
        })
    }
    fn family(&self, policy: FamilyPolicy, check: &mut impl FnMut() -> bool) -> Result<Family> {
        let rows = packed_index::indexed_rows(&self.bytes, &self.index, &self.expected, check)?;
        // The chosen parser still independently validates every record
        // and CRC. Existing compare/inspect never classifies REF. A new
        // original staging boundary may classify it, without fallback.
        let mut family = Family::Direct;
        for (offset, _, _) in rows {
            if !check() {
                return Err(Issue::Interrupted);
            }
            match ((self.bytes[offset] >> 4) & 7, family) {
                (1..=3, _) => {}
                (6, Family::Direct | Family::Ofs) => family = Family::Ofs,
                (7, Family::Direct | Family::Ref) if policy != FamilyPolicy::Existing => {
                    family = Family::Ref
                }
                (6, Family::Ref | Family::Mixed) | (7, Family::Ofs | Family::Mixed)
                    if policy == FamilyPolicy::OriginalPublication =>
                {
                    family = Family::Mixed
                }
                // Old observation modes reject OFS+REF in either order.
                _ => return Err(Issue::Unsupported),
            }
        }
        Ok(family)
    }
}

#[derive(Clone, Copy)]
enum Family {
    Direct,
    Ofs,
    Ref,
    Mixed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FamilyPolicy {
    Existing,
    RefOnly,
    OriginalPublication,
}

pub(super) fn capture(
    probe: &Probe,
    kinds: BTreeMap<tree::Oid, Kind>,
    original: Option<&Anchor<'_>>,
    check: &mut impl FnMut() -> bool,
) -> Result<Storage> {
    // Snapshot the protected original Anchor before the exact descriptor
    // pair read. No new restriction for the older families: only mixed
    // publication consumes this additional root/parent/admin witness.
    let mixed_origin = original.map(|anchor| mixed_location::Origin::read(anchor, probe));
    let pair = Pair::read(probe, &kinds, check)?;
    let policy = if original.is_some() {
        FamilyPolicy::OriginalPublication
    } else {
        FamilyPolicy::Existing
    };
    match pair.family(policy, check)? {
        Family::Direct => {
            Packed::from_pair(probe, kinds, pair, check).map(|(v, _)| Storage::Packed(v))
        }
        Family::Ofs => {
            OfsPacked::from_pair(probe, kinds, pair, check).map(|(v, _)| Storage::PackedOfs(v))
        }
        Family::Ref => {
            RefPacked::from_pair(probe, kinds, pair, check).map(|(v, _, _)| Storage::PackedRef(v))
        }
        Family::Mixed => {
            let anchor = original.ok_or(Issue::Identity)?;
            let origin = mixed_origin.ok_or(Issue::Identity)??;
            MixedPacked::from_pair(anchor, probe, origin, kinds, pair, check)
                .map(|(value, _, _)| Storage::PackedMixed(value))
        }
    }
}

pub(super) fn capture_ref(
    probe: &Probe,
    kinds: BTreeMap<tree::Oid, Kind>,
    check: &mut impl FnMut() -> bool,
) -> Result<Storage> {
    let pair = Pair::read(probe, &kinds, check)?;
    if !matches!(pair.family(FamilyPolicy::RefOnly, check)?, Family::Ref) {
        return Err(Issue::Identity);
    }
    RefPacked::from_pair(probe, kinds, pair, check).map(|(v, _, _)| Storage::PackedRef(v))
}

impl Packed {
    fn load(
        probe: &Probe,
        kinds: BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<(Self, Zeroizing<Vec<u8>>)> {
        let pair = Pair::read(probe, &kinds, check)?;
        Self::from_pair(probe, kinds, pair, check)
    }

    fn from_pair(
        probe: &Probe,
        kinds: BTreeMap<tree::Oid, Kind>,
        pair: Pair,
        check: &mut impl FnMut() -> bool,
    ) -> Result<(Self, Zeroizing<Vec<u8>>)> {
        let Pair {
            dirs,
            files,
            fans,
            bytes,
            index: idx,
            expected,
            ..
        } = pair;
        let catalog = Catalog::parse(&bytes, &idx, &expected, check)?;
        if catalog.pack_oid != expected {
            return Err(Issue::Identity);
        }
        let mut items = Vec::with_capacity(kinds.len());
        for (oid, kind) in kinds {
            let entry = *catalog.entries.get(&oid).ok_or(Issue::Missing)?;
            if entry.kind != kind || entry.end - entry.offset - entry.header > WIRE as usize {
                return Err(Issue::Unsupported);
            }
            items.push(Selected { oid, entry });
        }
        let result = Self {
            files,
            dirs,
            fans,
            items,
            index_sha256: catalog.index_sha256,
            pack_sha256: catalog.pack_sha256,
        };
        result.recheck(probe)?;
        Ok((result, bytes))
    }

    pub(super) fn fingerprint(&self) -> Result<String> {
        hash(&(
            "retained.conflict.pack.locations.v1",
            self.dirs.identities(),
            &self.files,
            &self.items,
            &self.index_sha256,
            &self.pack_sha256,
        ))
    }

    pub(super) fn recheck(&self, probe: &Probe) -> Result<()> {
        recheck_locations(
            probe,
            &self.dirs,
            &self.files,
            &self.fans,
            self.items.iter().map(|v| v.oid),
        )
    }

    pub(super) fn verify(&self, probe: &Probe, check: &mut impl FnMut() -> bool) -> Result<()> {
        self.recheck(probe)?;
        let kinds = self.items.iter().map(|i| (i.oid, i.entry.kind)).collect();
        let (fresh, bytes) = Self::load(probe, kinds, check)?;
        if fresh.fingerprint()? != self.fingerprint()?
            || !fresh.dirs.same(&self.dirs)
            || fresh.fans != self.fans
        {
            return Err(Issue::Identity);
        }
        for item in &fresh.items {
            if !check() {
                return Err(Issue::Interrupted);
            }
            item.entry.verify(&bytes, &item.oid, item.entry.kind)?;
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        self.recheck(probe)
    }
}

// No new enumeration, buffers or inflate under the writer. The
// originally checked directory stamps fence added/removed aliases.
// The caller must supply every member of the exact required closure.
fn recheck_locations(
    probe: &Probe,
    before: &Directories,
    files: &Files,
    fans: &BTreeMap<String, Option<Stamp>>,
    ids: impl IntoIterator<Item = tree::Oid>,
) -> Result<()> {
    let (dirs, root, pack) = Directories::read(probe)?;
    if !before.same(&dirs)
        || regular(&pack, &format!("{}.pack", files.name))? != Some(files.pack)
        || regular(&pack, &format!("{}.idx", files.name))? != Some(files.index)
    {
        return Err(Issue::Identity);
    }
    for id in ids {
        let code = hex::encode(id);
        let (prefix, name) = code.split_at(2);
        let found = subdir(&root, prefix)?;
        let stamp_here = found.as_ref().map(|v| stamp(v, true)).transpose()?;
        if fans.get(prefix) != Some(&stamp_here) {
            return Err(Issue::Identity);
        }
        if let Some(folder) = found {
            if regular(&folder, name)?.is_some() {
                return Err(Issue::Identity);
            }
            idle(&folder, &format!("{name}.lock"))?;
        }
    }
    if !before.same(&Directories::read(probe)?.0) {
        return Err(Issue::Identity);
    }
    Ok(())
}

#[cfg(test)]
#[path = "git_retained_packed_location_tests.rs"]
mod tests;
