//! Bounded SHA-1 PACK v2 / idx v2 same-pack REF_DELTA reader. Unlike an
//! OFS edge, the 20-byte base object identifier may name a later indexed
//! record. Prove a complete bounded dependency graph without fetching or
//! decoding anything during capture. Never use an external base, another
//! pack, a mixed OFS/REF family or a direct-only selection as REF evidence.
use super::*;
use delta_decode::{MAX_TOTAL, apply_delta, charge, inflate};
use packed_index::{INDEX_BYTES, PACK_BYTES, indexed_rows, record_size, verify_decoded};

const MAX_DEPTH: u8 = 4;
pub(super) const MAX_MEMBERS: usize = 256;
const BASE_BYTES: usize = 20;

#[derive(Clone, Copy)]
enum Encoding {
    Direct(Kind),
    Ref(tree::Oid),
}

#[derive(Clone, Copy)]
struct Frame {
    offset: usize,
    end: usize,
    crc: u32,
    /// Direct decoded bytes or decoded REF delta instruction bytes.
    size: usize,
    header: usize,
    encoding: Encoding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Entry {
    offset: usize,
    end: usize,
    crc: u32,
    size: usize,
    header: usize,
    kind: Kind,
    depth: u8,
    base: Option<tree::Oid>,
}

impl Frame {
    fn resolve(self, kind: Kind, depth: u8, base: Option<tree::Oid>) -> Entry {
        Entry {
            offset: self.offset,
            end: self.end,
            crc: self.crc,
            size: self.size,
            header: self.header,
            kind,
            depth,
            base,
        }
    }
}

/// The entire bounded pair must describe a closed REF family. Parse
/// all exact CRC-protected frames before following any edge, then resolve
/// only within this index. An incomplete or cyclic graph never authorizes
/// even an unrelated otherwise readable direct object in this mode.
fn frames(
    pack: &[u8],
    index: &[u8],
    expected: &tree::Oid,
    check: &mut impl FnMut() -> bool,
) -> Result<BTreeMap<tree::Oid, Frame>> {
    let rows = indexed_rows(pack, index, expected, check)?;
    let end = pack.len() - 20;
    let mut all = BTreeMap::new();
    for (i, &(offset, oid, crc)) in rows.iter().enumerate() {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let next = rows.get(i + 1).map_or(end, |r| r.0);
        if next <= offset {
            return Err(Issue::Identity);
        }
        let raw = pack.get(offset..next).ok_or(Issue::Identity)?;
        if crc32fast::hash(raw) != crc {
            return Err(Issue::Identity);
        }
        let (size, mut header) = record_size(raw)?;
        let encoding = match (raw.first().ok_or(Issue::Identity)? >> 4) & 7 {
            1 => Encoding::Direct(Kind::Commit),
            2 => Encoding::Direct(Kind::Tree),
            3 => Encoding::Direct(Kind::Blob),
            7 => {
                let next = header.checked_add(BASE_BYTES).ok_or(Issue::Limit)?;
                let base: tree::Oid = raw
                    .get(header..next)
                    .ok_or(Issue::Identity)?
                    .try_into()
                    .map_err(|_| Issue::Identity)?;
                if base == [0; BASE_BYTES] || base == oid {
                    return Err(Issue::Identity);
                }
                header = next;
                Encoding::Ref(base)
            }
            // No OFS+REF mixed family, tag, reserved/unsupported frame.
            _ => return Err(Issue::Unsupported),
        };
        if header >= raw.len()
            || all
                .insert(
                    oid,
                    Frame {
                        offset,
                        end: next,
                        crc,
                        size,
                        header,
                        encoding,
                    },
                )
                .is_some()
        {
            return Err(Issue::Identity);
        }
    }
    Ok(all)
}

/// Each REF has exactly one predecessor. Walk at most four unresolved
/// edges, memoizing roots/depths. No recursion over adversarial chains,
/// mutable on-disk object databases or opportunistic Git base resolution.
fn resolve(
    frames: &BTreeMap<tree::Oid, Frame>,
    check: &mut impl FnMut() -> bool,
) -> Result<BTreeMap<tree::Oid, Entry>> {
    let mut entries: BTreeMap<tree::Oid, Entry> = BTreeMap::new();
    for &id in frames.keys() {
        let mut path = Vec::with_capacity(usize::from(MAX_DEPTH));
        let mut current = id;
        loop {
            if !check() {
                return Err(Issue::Interrupted);
            }
            if entries.contains_key(&current) {
                break;
            }
            if path.contains(&current) {
                return Err(Issue::Identity);
            }
            let frame = *frames.get(&current).ok_or(Issue::Missing)?;
            match frame.encoding {
                Encoding::Direct(kind) => {
                    entries.insert(current, frame.resolve(kind, 0, None));
                    break;
                }
                Encoding::Ref(base) => {
                    if path.len() >= usize::from(MAX_DEPTH) {
                        return Err(Issue::Limit);
                    }
                    path.push(current);
                    current = base;
                }
            }
        }
        for child in path.into_iter().rev() {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let frame = *frames.get(&child).ok_or(Issue::Identity)?;
            let Encoding::Ref(base) = frame.encoding else {
                return Err(Issue::Identity);
            };
            let parent = entries.get(&base).ok_or(Issue::Identity)?;
            let depth = parent
                .depth
                .checked_add(1)
                .filter(|d| *d <= MAX_DEPTH)
                .ok_or(Issue::Limit)?;
            let entry = frame.resolve(parent.kind, depth, Some(base));
            if entries.insert(child, entry).is_some() {
                return Err(Issue::Identity);
            }
        }
    }
    if !check() {
        return Err(Issue::Interrupted);
    }
    Ok(entries)
}

pub(super) struct Catalog {
    entries: BTreeMap<tree::Oid, Entry>,
    pack_oid: tree::Oid,
    index_sha256: String,
    pack_sha256: String,
}

impl Catalog {
    pub(super) fn parse(
        pack: &[u8],
        index: &[u8],
        expected: &tree::Oid,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let frames = frames(pack, index, expected, check)?;
        let entries = resolve(&frames, check)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        let index_sha256 = hex::encode(Sha256::digest(index));
        let pack_sha256 = hex::encode(Sha256::digest(pack));
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(Self {
            entries,
            pack_oid: *expected,
            index_sha256,
            pack_sha256,
        })
    }

    pub(super) fn select(
        &self,
        kinds: &BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Closure> {
        if kinds.is_empty() || kinds.len() > MAX_MEMBERS {
            return Err(Issue::Limit);
        }
        let mut members = BTreeMap::new();
        let mut declared = 0usize;
        let mut found_ref = false;
        for (&oid, &kind) in kinds {
            let selected = self.entries.get(&oid).ok_or(Issue::Missing)?;
            found_ref |= selected.base.is_some();
            let mut next = Some(oid);
            while let Some(id) = next {
                if !check() {
                    return Err(Issue::Interrupted);
                }
                let entry = *self.entries.get(&id).ok_or(Issue::Missing)?;
                if entry.kind != kind || entry.end - entry.offset - entry.header > WIRE as usize {
                    return Err(Issue::Unsupported);
                }
                if members.insert(id, entry).is_none() {
                    charge(&mut declared, entry.size)?;
                    if members.len() > MAX_MEMBERS {
                        return Err(Issue::Limit);
                    }
                }
                next = entry.base;
            }
        }
        if !found_ref {
            return Err(Issue::Unsupported);
        }
        let mut members = members
            .into_iter()
            .map(|(oid, entry)| Member { oid, entry })
            .collect::<Vec<_>>();
        // Ordering is canonical AND topological. A valid forward REF
        // dependency can name an object physically later in this pack.
        members.sort_unstable_by_key(|v| (v.entry.depth, v.entry.offset, v.oid));
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(Closure {
            selected: kinds.iter().map(|(&id, &kind)| (id, kind)).collect(),
            members,
            pack_oid: self.pack_oid,
            index_sha256: self.index_sha256.clone(),
            pack_sha256: self.pack_sha256.clone(),
        })
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Member {
    oid: tree::Oid,
    entry: Entry,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Closure {
    selected: Vec<(tree::Oid, Kind)>,
    members: Vec<Member>,
    pack_oid: tree::Oid,
    index_sha256: String,
    pack_sha256: String,
}

impl Closure {
    /// A later original location proof must prove no loose object or
    /// pending loose lock for every selected, intermediate and root OID.
    pub(super) fn kinds(&self) -> BTreeMap<tree::Oid, Kind> {
        self.members.iter().map(|m| (m.oid, m.entry.kind)).collect()
    }

    pub(super) fn fingerprint(&self) -> Result<String> {
        hash(&("retained.conflict.ref-closure.v1", self))
    }

    /// Private typed reconstruction only. This is not a location capture
    /// or authority to restore, move, expose or recover any Git object.
    pub(super) fn verify(
        &self,
        pack: &[u8],
        index: &[u8],
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        if pack.len() > PACK_BYTES || index.len() > INDEX_BYTES {
            return Err(Issue::Limit);
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        if hex::encode(Sha256::digest(pack)) != self.pack_sha256
            || hex::encode(Sha256::digest(index)) != self.index_sha256
        {
            return Err(Issue::Identity);
        }
        let mut decoded: BTreeMap<tree::Oid, Zeroizing<Vec<u8>>> = BTreeMap::new();
        let mut budget = 0usize;
        for member in &self.members {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let entry = member.entry;
            let raw = pack.get(entry.offset..entry.end).ok_or(Issue::Identity)?;
            if crc32fast::hash(raw) != entry.crc {
                return Err(Issue::Identity);
            }
            charge(&mut budget, entry.size)?;
            let stream = inflate(
                raw.get(entry.header..).ok_or(Issue::Identity)?,
                entry.size,
                check,
            )?;
            let body = match entry.base {
                None => stream,
                Some(base) => {
                    let start = entry
                        .header
                        .checked_sub(BASE_BYTES)
                        .ok_or(Issue::Identity)?;
                    if raw.get(start..entry.header) != Some(base.as_slice()) {
                        return Err(Issue::Identity);
                    }
                    apply_delta(
                        decoded.get(&base).ok_or(Issue::Identity)?,
                        &stream,
                        &mut budget,
                        check,
                    )?
                }
            };
            verify_decoded(&body, &member.oid, entry.kind)?;
            if decoded.insert(member.oid, body).is_some() {
                return Err(Issue::Identity);
            }
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        if self
            .selected
            .iter()
            .any(|(id, _)| !decoded.contains_key(id))
        {
            return Err(Issue::Identity);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "git_retained_ref_index_tests.rs"]
pub(super) mod tests;
