//! Reuse the loose-object identity checks without borrowing any public
//! recovery right. Capture only identities. Decode privately after consent.
use super::*;
use sha1::Sha1;
use std::collections::{BTreeMap, BTreeSet};

const DECODED: usize = 128 * 1024;

#[path = "git_retained_packed_conflict.rs"]
mod packed;
#[path = "git_retained_packed_index.rs"]
mod packed_index;
// Separate original OFS provenance; consent routing remains unadvertised.
#[path = "git_retained_delta_decode.rs"]
mod delta_decode;
#[path = "git_retained_ofs_index.rs"]
mod ofs_index;
// Separate bounded REF provenance only at original capture. No owner
// route or capability may decode or compare it yet.
#[allow(dead_code)]
#[path = "git_retained_ref_index.rs"]
mod ref_index;
// Independent mixed same-pack parser. Only a new original publication
// can classify this protected family; old owner readers stay closed.
#[allow(dead_code)]
#[path = "git_retained_mixed_index.rs"]
mod mixed_index;

#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
enum Kind {
    Blob,
    Commit,
    Tree,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Blob => "blob",
            Self::Tree => "tree",
            Self::Commit => "commit",
        }
    }
}

#[derive(Serialize)]
struct Item {
    address: tree::Oid,
    kind: Kind,
    site: Location,
}

// Directory timestamps can change as Git publishes an unrelated tree.
// Check them for stability during one scan, but keep the original stamped
// object and directory identities as the permanent publication evidence.
struct Loose {
    items: Vec<Item>,
    roots: (Stamp, Stamp, Option<Stamp>),
    fans: BTreeMap<String, Stamp>,
}

/// Keep the original loose representation byte-compatible. A new packed
/// witness is explicitly distinct and cannot stand in for a moved loose
/// object from a prior publication.
pub(in super::super) struct Objects {
    storage: Storage,
}

enum Storage {
    Loose(Loose),
    Packed(packed::Packed),
    PackedOfs(packed::OfsPacked),
    PackedRef(packed::RefPacked),
    PackedMixed(packed::MixedPacked),
}

impl Objects {
    pub(in super::super) fn capture(
        probe: &Probe,
        blobs: &BTreeSet<tree::Oid>,
        commits: &[tree::Oid],
        auto: Option<tree::Oid>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        Self::capture_with(probe, blobs, commits, auto, None, check)
    }

    pub(in super::super) fn capture_publication(
        probe: &Probe,
        anchor: &Anchor<'_>,
        blobs: &BTreeSet<tree::Oid>,
        commits: &[tree::Oid],
        auto: Option<tree::Oid>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        Self::capture_with(probe, blobs, commits, auto, Some(anchor), check)
    }

    // An explicitly matched original REF observation may reopen only
    // its unique REF pack family, never try loose/direct/OFS as fallback.
    pub(in super::super) fn capture_ref(
        probe: &Probe,
        blobs: &BTreeSet<tree::Oid>,
        commits: &[tree::Oid],
        auto: Option<tree::Oid>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let kinds = Self::kinds(blobs, commits, auto)?;
        let storage = packed::capture_ref(probe, kinds, check)?;
        Ok(Self { storage })
    }

    fn kinds(
        blobs: &BTreeSet<tree::Oid>,
        commits: &[tree::Oid],
        auto: Option<tree::Oid>,
    ) -> Result<BTreeMap<tree::Oid, Kind>> {
        if blobs.is_empty()
            || blobs.len() > MAX_ENTRIES
            || commits.len() > 1 + super::super::conflicts::MAX_INCOMING
        {
            return Err(Issue::Limit);
        }
        let mut kinds = BTreeMap::new();
        for id in blobs {
            kinds.insert(*id, Kind::Blob);
        }
        for id in commits {
            if kinds.insert(*id, Kind::Commit).is_some() {
                return Err(Issue::Conflict);
            }
        }
        if let Some(id) = auto
            && kinds.insert(id, Kind::Tree).is_some()
        {
            return Err(Issue::Conflict);
        }
        Ok(kinds)
    }

    fn capture_with(
        probe: &Probe,
        blobs: &BTreeSet<tree::Oid>,
        commits: &[tree::Oid],
        auto: Option<tree::Oid>,
        original: Option<&Anchor<'_>>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let kinds = Self::kinds(blobs, commits, auto)?;
        let storage = match Loose::capture(probe, kinds.clone(), check) {
            Ok(loose) => Storage::Loose(loose),
            Err(Issue::Missing) => packed::capture(probe, kinds, original, check)?,
            Err(reason) => return Err(reason),
        };
        Ok(Self { storage })
    }
    pub(in super::super) fn packed(&self) -> bool {
        matches!(
            self.storage,
            Storage::Packed(_)
                | Storage::PackedOfs(_)
                | Storage::PackedRef(_)
                | Storage::PackedMixed(_)
        )
    }
    pub(in super::super) fn ofs(&self) -> bool {
        matches!(self.storage, Storage::PackedOfs(_))
    }
    pub(in super::super) fn ref_delta(&self) -> bool {
        matches!(self.storage, Storage::PackedRef(_))
    }
    pub(in super::super) fn mixed(&self) -> bool {
        matches!(self.storage, Storage::PackedMixed(_))
    }
    pub(in super::super) fn fingerprint(&self) -> Result<String> {
        match &self.storage {
            Storage::Loose(v) => v.fingerprint(),
            Storage::Packed(v) => v.fingerprint(),
            Storage::PackedOfs(v) => v.fingerprint(),
            Storage::PackedRef(v) => v.fingerprint(),
            Storage::PackedMixed(v) => v.fingerprint(),
        }
    }
    pub(in super::super) fn recheck(&self, probe: &Probe) -> Result<()> {
        match &self.storage {
            Storage::Loose(v) => v.recheck(probe),
            Storage::Packed(v) => v.recheck(probe),
            Storage::PackedOfs(v) => v.recheck(probe),
            Storage::PackedRef(v) => v.recheck(probe),
            Storage::PackedMixed(_) => Err(Issue::Unsupported),
        }
    }
    // New original mixed location requires the actual same Anchor and
    // Probe; generic/old recheck and decode must never accept this family.
    pub(in super::super) fn recheck_publication(
        &self,
        probe: &Probe,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        match &self.storage {
            Storage::PackedMixed(v) => v.recheck_publication(probe, anchor, check),
            _ => self.recheck(probe),
        }
    }

    pub(in super::super) fn verify(
        &self,
        probe: &Probe,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        match &self.storage {
            Storage::Loose(v) => v.verify(probe, check),
            Storage::Packed(v) => v.verify(probe, check),
            Storage::PackedOfs(v) => v.verify(probe, check),
            // No REF owner compare route in this slice. Original evidence
            // is only a location capture and never a decoded permission.
            Storage::PackedRef(_) | Storage::PackedMixed(_) => Err(Issue::Unsupported),
        }
    }

    pub(in super::super) fn verify_ref(
        &self,
        probe: &Probe,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        match &self.storage {
            Storage::PackedRef(value) => value.verify(probe, check),
            _ => Err(Issue::Identity),
        }
    }
}

fn directories(probe: &Probe) -> Result<((Stamp, Stamp, Option<Stamp>), File)> {
    let root = subdir(&probe.common, "objects")?.ok_or(Issue::Missing)?;
    let info = subdir(&root, "info")?
        .as_ref()
        .map(|dir| stamp(dir, true))
        .transpose()?;
    Ok((
        (stamp(&probe.common, true)?, stamp(&root, true)?, info),
        root,
    ))
}

impl Loose {
    fn capture(
        probe: &Probe,
        kinds: BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let (roots, root) = directories(probe)?;
        let mut identities = BTreeSet::new();
        let mut items = Vec::with_capacity(kinds.len());
        let mut fans = BTreeMap::new();
        for (address, kind) in kinds {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let prefix = hex::encode(&address[..1]);
            if !fans.contains_key(&prefix) {
                let folder = subdir(&root, &prefix)?.ok_or(Issue::Missing)?;
                fans.insert(prefix, stamp(&folder, true)?);
            }
            let (site, _) = locate(probe, &address)?;
            if !identities.insert((site.file.0, site.file.1)) {
                return Err(Issue::Identity);
            }
            items.push(Item {
                address,
                kind,
                site,
            });
        }
        let found = Self { items, roots, fans };
        found.recheck(probe)?;
        Ok(found)
    }

    pub(in super::super) fn fingerprint(&self) -> Result<String> {
        hash(&("retained.conflict.locations.v1", &self.items))
    }

    // No directory walks, decompression or object content under the writer.
    pub(in super::super) fn recheck(&self, probe: &Probe) -> Result<()> {
        let (roots, root) = directories(probe)?;
        if roots != self.roots {
            return Err(Issue::Identity);
        }
        for item in &self.items {
            let encoded = hex::encode(item.address);
            let (prefix, name) = encoded.split_at(2);
            let folder = subdir(&root, prefix)?.ok_or(Issue::Missing)?;
            let before = stamp(&folder, true)?;
            if self.fans.get(prefix) != Some(&before)
                || regular(&folder, name)? != Some(item.site.file)
                || stamp(&folder, true)? != before
            {
                return Err(Issue::Identity);
            }
        }
        if directories(probe)?.0 != roots {
            return Err(Issue::Identity);
        }
        Ok(())
    }

    pub(in super::super) fn verify(
        &self,
        probe: &Probe,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        for item in &self.items {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let (site, mut file) = locate(probe, &item.address)?;
            if site != item.site {
                return Err(Issue::Identity);
            }
            let mut bytes = Zeroizing::new(vec![0u8; site.file.2 as usize]);
            file.read_exact(&mut bytes).map_err(|_| Issue::Identity)?;
            if file.read(&mut [0]).map_err(|_| Issue::Identity)? != 0
                || stamp(&file, false)? != site.file
            {
                return Err(Issue::Identity);
            }
            verify_bytes(&bytes, item.kind, &item.address)?;
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        self.recheck(probe)
    }
}

fn verify_bytes(bytes: &[u8], kind: Kind, address: &tree::Oid) -> Result<()> {
    let mut stream = Decompress::new(true);
    let mut output = Zeroizing::new(vec![0u8; DECODED + 32]);
    let status = stream
        .decompress(bytes, &mut output, FlushDecompress::Finish)
        .map_err(|_| Issue::Unsupported)?;
    if status != Status::StreamEnd || stream.total_in() != bytes.len() as u64 {
        return Err(Issue::Unsupported);
    }
    let raw = output
        .get(..stream.total_out() as usize)
        .ok_or(Issue::Limit)?;
    let n = raw.iter().position(|v| *v == 0).ok_or(Issue::Unsupported)?;
    let body = &raw[n + 1..];
    if body.len() > DECODED
        || &raw[..n] != format!("{} {}", kind.name(), body.len()).as_bytes()
        || &Sha1::digest(raw)[..] != address
    {
        return Err(Issue::Identity);
    }
    // The marker references exact typed objects. This view never walks
    // their ancestry and makes no claim about a chosen merge strategy.
    match kind {
        Kind::Blob => Ok(()),
        Kind::Commit => valid_commit(body),
        Kind::Tree => valid_tree(body, address),
    }
}

fn valid_commit(raw: &[u8]) -> Result<()> {
    let end = raw
        .windows(2)
        .position(|s| s == b"\n\n")
        .ok_or(Issue::Unsupported)?;
    let mut lines = raw[..end].split(|b| *b == b'\n');
    let valid = |v: &[u8]| std::str::from_utf8(v).is_ok_and(oid);
    let first = lines
        .next()
        .and_then(|v| v.strip_prefix(b"tree "))
        .ok_or(Issue::Unsupported)?;
    if !valid(first) {
        return Err(Issue::Unsupported);
    }
    let mut author = lines.next().ok_or(Issue::Unsupported)?;
    while let Some(id) = author.strip_prefix(b"parent ") {
        if !valid(id) {
            return Err(Issue::Unsupported);
        }
        author = lines.next().ok_or(Issue::Unsupported)?;
    }
    let committer = lines.next().ok_or(Issue::Unsupported)?;
    if !author
        .strip_prefix(b"author ")
        .is_some_and(|v| !v.is_empty())
        || !committer
            .strip_prefix(b"committer ")
            .is_some_and(|v| !v.is_empty())
        || lines.any(|s| s.starts_with(b"tree ") || s.starts_with(b"parent "))
    {
        return Err(Issue::Unsupported);
    }
    Ok(())
}

fn valid_tree(mut data: &[u8], address: &tree::Oid) -> Result<()> {
    let mut tree = tree::Tree::default();
    let mut seen = BTreeSet::new();
    while !data.is_empty() {
        let end = data
            .iter()
            .take(264)
            .position(|b| *b == 0)
            .ok_or(Issue::Unsupported)?;
        let (mode, name) = std::str::from_utf8(&data[..end])
            .ok()
            .and_then(|v| v.split_once(' '))
            .ok_or(Issue::Unsupported)?;
        let bits = match mode {
            "100644" => 0o100644,
            "100755" => 0o100755,
            "40000" => 0,
            _ => return Err(Issue::Unsupported),
        };
        if seen.len() >= MAX_ENTRIES
            || !index::subpath(name)
            || !seen.insert(name.to_ascii_lowercase())
        {
            return Err(Issue::Unsupported);
        }
        let raw = data[end + 1..].get(..20).ok_or(Issue::Unsupported)?;
        let id: tree::Oid = raw.try_into().map_err(|_| Issue::Unsupported)?;
        if id == [0; 20] {
            return Err(Issue::Unsupported);
        }
        tree.insert(name, bits, bits == 0, id)?;
        data = &data[end + 21..];
    }
    if tree.finish(true) != Some(*address) {
        return Err(Issue::Identity);
    }
    Ok(())
}

#[cfg(test)]
#[path = "git_retained_conflict_object_tests.rs"]
mod tests;

#[cfg(test)]
pub(in crate::orchestration) fn mixed_test_pair() -> (Vec<u8>, Vec<u8>, [u8; 20], [String; 5]) {
    let fixture = mixed_index::tests::RealMixed::new();
    (fixture.pack, fixture.index, fixture.id, fixture.bodies)
}
