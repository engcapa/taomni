//! Bounded SHA-1 PACK v2 / index v2 OFS_DELTA parser. This format is not
//! a direct-pack or loose witness. Parse locations without inflating;
//! only the separately approved verification may decode a typed closure.
use super::*;
use packed_index::{indexed_rows, record_size, verify_decoded};

pub(super) const MAX_DEPTH: u8 = 4;
pub(super) const MAX_MEMBERS: usize = 256;
pub(super) const MAX_TOTAL: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Entry {
    offset: usize,
    end: usize,
    crc: u32,
    /// Inherited from the exact earlier direct base, never guessed from a
    /// delta opcode or target index OID.
    kind: Kind,
    /// Direct decoded length or OFS instruction stream decoded length.
    size: usize,
    header: usize,
    depth: u8,
    base: Option<tree::Oid>,
    distance: Option<usize>,
}

/// Git OFS distances are a bijective big-endian base-128 encoding, not a
/// normal little-endian varint. Every additional byte adds one before the
/// shift, so each positive distance has one representation. Bound by the
/// beginning of this same pack before looking up the exact earlier offset.
fn distance(raw: &[u8], offset: usize) -> Result<(usize, usize)> {
    let mut b = *raw.first().ok_or(Issue::Unsupported)?;
    let mut value = usize::from(b & 127);
    let mut used = 1;
    while b & 128 != 0 {
        b = *raw.get(used).ok_or(Issue::Unsupported)?;
        value = value
            .checked_add(1)
            .and_then(|v| v.checked_mul(128))
            .and_then(|v| v.checked_add(usize::from(b & 127)))
            .ok_or(Issue::Limit)?;
        used += 1;
        if used > 4 || value > offset {
            return Err(Issue::Limit);
        }
    }
    if value == 0 || offset.checked_sub(value).is_none_or(|base| base < 12) {
        return Err(Issue::Identity);
    }
    Ok((value, used))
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
        let rows = indexed_rows(pack, index, expected, check)?;
        let end = pack.len() - 20;
        let mut entries: BTreeMap<tree::Oid, Entry> = BTreeMap::new();
        let mut offsets: BTreeMap<usize, tree::Oid> = BTreeMap::new();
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
            let typ = (raw.first().ok_or(Issue::Identity)? >> 4) & 7;
            let (size, mut header) = record_size(raw)?;
            let (kind, depth, base, back) = match typ {
                1 => (Kind::Commit, 0, None, None),
                2 => (Kind::Tree, 0, None, None),
                3 => (Kind::Blob, 0, None, None),
                6 => {
                    let (back, used) = distance(raw.get(header..).ok_or(Issue::Identity)?, offset)?;
                    header = header.checked_add(used).ok_or(Issue::Limit)?;
                    let earlier = offset.checked_sub(back).ok_or(Issue::Identity)?;
                    let id = *offsets.get(&earlier).ok_or(Issue::Identity)?;
                    let parent = entries.get(&id).ok_or(Issue::Identity)?;
                    let depth = parent
                        .depth
                        .checked_add(1)
                        .filter(|n| *n <= MAX_DEPTH)
                        .ok_or(Issue::Limit)?;
                    (parent.kind, depth, Some(id), Some(back))
                }
                // REF_DELTA, thin packs, reserved types and tags are not
                // this format, even when the current OID appears local.
                _ => return Err(Issue::Unsupported),
            };
            if header >= raw.len()
                || offsets.insert(offset, oid).is_some()
                || entries
                    .insert(
                        oid,
                        Entry {
                            offset,
                            end: next,
                            crc,
                            kind,
                            size,
                            header,
                            depth,
                            base,
                            distance: back,
                        },
                    )
                    .is_some()
            {
                return Err(Issue::Identity);
            }
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(Self {
            entries,
            pack_oid: *expected,
            index_sha256: hex::encode(Sha256::digest(index)),
            pack_sha256: hex::encode(Sha256::digest(pack)),
        })
    }

    /// Choose exactly the selected typed OIDs and their entire earlier
    /// closure. A direct-only selection is not an OFS approval. Location
    /// metadata is complete and deterministic but has not decoded a byte.
    pub(super) fn select(
        &self,
        kinds: &BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Closure> {
        if kinds.is_empty() || kinds.len() > MAX_MEMBERS {
            return Err(Issue::Limit);
        }
        let mut members = BTreeMap::new();
        let mut found_delta = false;
        let mut declared = 0usize;
        for (&oid, &kind) in kinds {
            let selected = self.entries.get(&oid).ok_or(Issue::Missing)?;
            found_delta |= selected.base.is_some();
            let mut next = Some(oid);
            while let Some(id) = next {
                if !check() {
                    return Err(Issue::Interrupted);
                }
                let entry = *self.entries.get(&id).ok_or(Issue::Missing)?;
                if entry.kind != kind || entry.end - entry.offset - entry.header > WIRE as usize {
                    return Err(Issue::Unsupported);
                }
                if members
                    .insert(entry.offset, Member { oid: id, entry })
                    .is_none()
                {
                    declared = declared
                        .checked_add(entry.size)
                        .filter(|n| *n <= MAX_TOTAL)
                        .ok_or(Issue::Limit)?;
                    if members.len() > MAX_MEMBERS {
                        return Err(Issue::Limit);
                    }
                }
                next = entry.base;
            }
        }
        if !found_delta {
            return Err(Issue::Unsupported);
        }
        Ok(Closure {
            selected: kinds.iter().map(|(&id, &kind)| (id, kind)).collect(),
            members: members.into_values().collect(),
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
    // Location capture must verify packed-only absence for every member,
    // including intermediate/base objects not directly selected in index.
    pub(super) fn kinds(&self) -> BTreeMap<tree::Oid, Kind> {
        self.members.iter().map(|m| (m.oid, m.entry.kind)).collect()
    }
    pub(super) fn fingerprint(&self) -> Result<String> {
        hash(&("retained.conflict.ofs-closure.v1", self))
    }

    /// Validate canonical typed object identities for every member once,
    /// in strictly increasing offset order. No filesystem writes or
    /// cross-pack/base lookup. Keep reconstructed bodies private and wiped.
    pub(super) fn verify(&self, pack: &[u8], check: &mut impl FnMut() -> bool) -> Result<()> {
        if pack.len() > packed_index::PACK_BYTES {
            return Err(Issue::Limit);
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        if hex::encode(Sha256::digest(pack)) != self.pack_sha256 {
            return Err(Issue::Identity);
        }
        let mut budget = 0usize;
        let mut decoded: BTreeMap<tree::Oid, Zeroizing<Vec<u8>>> = BTreeMap::new();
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
                Some(base) => apply_delta(
                    decoded.get(&base).ok_or(Issue::Identity)?,
                    &stream,
                    &mut budget,
                    check,
                )?,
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

fn charge(total: &mut usize, bytes: usize) -> Result<()> {
    *total = total
        .checked_add(bytes)
        .filter(|v| *v <= MAX_TOTAL)
        .ok_or(Issue::Limit)?;
    Ok(())
}

fn inflate(
    compressed: &[u8],
    size: usize,
    check: &mut impl FnMut() -> bool,
) -> Result<Zeroizing<Vec<u8>>> {
    if size > DECODED || compressed.is_empty() || compressed.len() > WIRE as usize {
        return Err(Issue::Limit);
    }
    if !check() {
        return Err(Issue::Interrupted);
    }
    let mut stream = Decompress::new(true);
    let mut body = Zeroizing::new(vec![0; size + 1]);
    let status = stream
        .decompress(compressed, &mut body, FlushDecompress::Finish)
        .map_err(|_| Issue::Unsupported)?;
    if status != Status::StreamEnd
        || stream.total_in() != compressed.len() as u64
        || stream.total_out() != size as u64
    {
        return Err(Issue::Identity);
    }
    if !check() {
        return Err(Issue::Interrupted);
    }
    body.truncate(size);
    Ok(body)
}

// Delta length varints are little-endian 7-bit, unlike OFS distance.
// Enforce the bounded minimal form before any output allocation.
fn delta_size(raw: &[u8], pos: &mut usize) -> Result<usize> {
    let mut value = 0usize;
    for shift in [0, 7, 14] {
        let byte = *raw.get(*pos).ok_or(Issue::Unsupported)?;
        *pos += 1;
        value = value
            .checked_add(usize::from(byte & 127) << shift)
            .filter(|v| *v <= DECODED)
            .ok_or(Issue::Limit)?;
        if byte & 128 == 0 {
            if shift != 0 && byte & 127 == 0 {
                return Err(Issue::Unsupported);
            }
            return Ok(value);
        }
    }
    Err(Issue::Limit)
}

fn apply_delta(
    base: &[u8],
    raw: &[u8],
    budget: &mut usize,
    check: &mut impl FnMut() -> bool,
) -> Result<Zeroizing<Vec<u8>>> {
    let mut at = 0;
    if delta_size(raw, &mut at)? != base.len() {
        return Err(Issue::Identity);
    }
    let expected = delta_size(raw, &mut at)?;
    charge(budget, expected)?;
    let mut result = Zeroizing::new(Vec::with_capacity(expected));
    while at < raw.len() {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let cmd = raw[at];
        at += 1;
        let chunk = if cmd & 128 != 0 {
            let mut offset = 0usize;
            let mut len = 0usize;
            for bit in 0..4 {
                if cmd & (1 << bit) != 0 {
                    let b = *raw.get(at).ok_or(Issue::Unsupported)?;
                    at += 1;
                    offset |= usize::from(b) << (8 * bit);
                }
            }
            for bit in 0..3 {
                if cmd & (1 << (bit + 4)) != 0 {
                    let b = *raw.get(at).ok_or(Issue::Unsupported)?;
                    at += 1;
                    len |= usize::from(b) << (8 * bit);
                }
            }
            if len == 0 {
                len = 0x10000;
            }
            base.get(offset..offset.checked_add(len).ok_or(Issue::Limit)?)
                .ok_or(Issue::Identity)?
        } else {
            if cmd == 0 {
                return Err(Issue::Unsupported);
            }
            let end = at.checked_add(usize::from(cmd)).ok_or(Issue::Limit)?;
            let part = raw.get(at..end).ok_or(Issue::Unsupported)?;
            at = end;
            part
        };
        if result
            .len()
            .checked_add(chunk.len())
            .is_none_or(|n| n > expected)
        {
            return Err(Issue::Identity);
        }
        result.extend_from_slice(chunk);
    }
    if result.len() != expected {
        return Err(Issue::Identity);
    }
    if !check() {
        return Err(Issue::Interrupted);
    }
    Ok(result)
}

#[cfg(test)]
#[path = "git_retained_ofs_index_tests.rs"]
mod tests;
