//! A deliberately small SHA-1 pack v2 / index v2 reader. A match in an
//! index alone is not evidence that an object exists or has the right type.
use super::*;
use sha1::Sha1;
use std::collections::BTreeMap;

pub(super) const PACK_BYTES: usize = 8 * 1024 * 1024;
pub(super) const OBJECTS: usize = 4096;
pub(super) const INDEX_BYTES: usize = 8 + 256 * 4 + OBJECTS * 28 + 40;
const TRAILER: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Entry {
    pub(super) offset: usize,
    pub(super) end: usize,
    pub(super) crc: u32,
    pub(super) kind: Kind,
    pub(super) size: usize,
    pub(super) header: usize,
}

fn number(raw: &[u8], at: usize) -> Result<u32> {
    raw.get(at..at + 4)
        .and_then(|v| v.try_into().ok())
        .map(u32::from_be_bytes)
        .ok_or(Issue::Unsupported)
}

fn header(raw: &[u8]) -> Result<(Kind, usize, usize)> {
    let first = *raw.first().ok_or(Issue::Unsupported)?;
    let kind = match (first >> 4) & 7 {
        1 => Kind::Commit,
        2 => Kind::Tree,
        3 => Kind::Blob,
        // Ref/ofs deltas, tags, reserved types and thin packs are not
        // understood. Do not chase a delta base through another store.
        _ => return Err(Issue::Unsupported),
    };
    let (size, count) = record_size(raw)?;
    Ok((kind, size, count))
}

pub(super) fn record_size(raw: &[u8]) -> Result<(usize, usize)> {
    let first = *raw.first().ok_or(Issue::Unsupported)?;
    let mut size = usize::from(first & 15);
    let mut shift = 4u32;
    let mut byte = first;
    let mut count = 1;
    while byte & 128 != 0 {
        byte = *raw.get(count).ok_or(Issue::Unsupported)?;
        if shift >= usize::BITS || shift > 18 {
            return Err(Issue::Limit);
        }
        let part = usize::from(byte & 127)
            .checked_shl(shift)
            .ok_or(Issue::Limit)?;
        size = size.checked_add(part).ok_or(Issue::Limit)?;
        shift += 7;
        count += 1;
    }
    if size > DECODED || (count > 1 && byte & 127 == 0) {
        return Err(Issue::Unsupported);
    }
    Ok((size, count))
}

/// Validated single PACK v2 / idx v2 frame. The object-format reader
/// must still check CRCs, exact indexed extents and actual headers.
pub(super) fn indexed_rows(
    pack: &[u8],
    index: &[u8],
    expected: &tree::Oid,
    check: &mut impl FnMut() -> bool,
) -> Result<Vec<(usize, tree::Oid, u32)>> {
    if !(12 + TRAILER..=PACK_BYTES).contains(&pack.len())
        || !(8 + 256 * 4 + 40..=INDEX_BYTES).contains(&index.len())
        || &pack[..4] != b"PACK"
        || number(pack, 4)? != 2
        || &index[..4] != b"\xfftOc"
        || number(index, 4)? != 2
    {
        return Err(Issue::Unsupported);
    }
    let n = number(pack, 8)? as usize;
    if n == 0
        || n > OBJECTS
        || number(index, 8 + 255 * 4)? as usize != n
        || index.len() != 8 + 256 * 4 + n * 28 + 40
    {
        // No 64-bit offset table; the entire pack is already bounded.
        return Err(Issue::Limit);
    }
    let end = pack.len() - TRAILER;
    let index_end = index.len() - TRAILER;
    if &pack[end..] != expected
        || &index[index_end - TRAILER..index_end] != expected
        || &Sha1::digest(&pack[..end])[..] != expected
        || &Sha1::digest(&index[..index_end])[..] != &index[index_end..]
    {
        return Err(Issue::Identity);
    }
    let oid_at = 8 + 256 * 4;
    let crc_at = oid_at + n * 20;
    let offset_at = crc_at + n * 4;
    let mut index_rows = Vec::with_capacity(n);
    let mut histogram = [0u32; 256];
    let mut previous = None;
    for i in 0..n {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let at = oid_at + i * 20;
        let oid: tree::Oid = index[at..at + 20].try_into().map_err(|_| Issue::Identity)?;
        let offset = number(index, offset_at + i * 4)? as usize;
        if oid == [0; 20] || previous.is_some_and(|id| id >= oid) || !(12..end).contains(&offset) {
            return Err(Issue::Identity);
        }
        histogram[usize::from(oid[0])] += 1;
        previous = Some(oid);
        index_rows.push((offset, oid, number(index, crc_at + i * 4)?));
    }
    let mut cumulative = 0;
    for (i, count) in histogram.into_iter().enumerate() {
        cumulative += count;
        if number(index, 8 + i * 4)? != cumulative {
            return Err(Issue::Identity);
        }
    }
    index_rows.sort_unstable_by_key(|row| row.0);
    if index_rows[0].0 != 12 {
        return Err(Issue::Identity);
    }
    Ok(index_rows)
}

pub(super) struct Catalog {
    pub(super) entries: BTreeMap<tree::Oid, Entry>,
    pub(super) pack_oid: tree::Oid,
    pub(super) index_sha256: String,
    pub(super) pack_sha256: String,
}

impl Catalog {
    pub(super) fn parse(
        pack: &[u8],
        index: &[u8],
        expected: &tree::Oid,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let index_rows = indexed_rows(pack, index, expected, check)?;
        let end = pack.len() - TRAILER;
        let mut entries = BTreeMap::new();
        for (i, &(offset, oid, crc)) in index_rows.iter().enumerate() {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let next = index_rows.get(i + 1).map_or(end, |r| r.0);
            if next <= offset {
                return Err(Issue::Identity);
            }
            let raw = pack.get(offset..next).ok_or(Issue::Identity)?;
            // CRC excludes ambiguity in the indexed record extent. Do not
            // inflate an unrelated object during capture or verification.
            if crc32fast::hash(raw) != crc {
                return Err(Issue::Identity);
            }
            let (kind, size, header) = header(raw)?;
            if raw.len() <= header {
                return Err(Issue::Identity);
            }
            if entries
                .insert(
                    oid,
                    Entry {
                        offset,
                        end: next,
                        crc,
                        kind,
                        size,
                        header,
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
}

impl Entry {
    pub(super) fn verify(&self, pack: &[u8], expected: &tree::Oid, kind: Kind) -> Result<()> {
        let raw = pack.get(self.offset..self.end).ok_or(Issue::Identity)?;
        if self.kind != kind
            || crc32fast::hash(raw) != self.crc
            || header(raw)? != (kind, self.size, self.header)
            || raw
                .len()
                .checked_sub(self.header)
                .is_none_or(|n| n == 0 || n > WIRE as usize)
        {
            return Err(Issue::Identity);
        }
        let compressed = raw.get(self.header..).ok_or(Issue::Identity)?;
        let mut stream = Decompress::new(true);
        let mut bytes = Zeroizing::new(vec![0u8; self.size + 1]);
        let status = stream
            .decompress(compressed, &mut bytes, FlushDecompress::Finish)
            .map_err(|_| Issue::Unsupported)?;
        if status != Status::StreamEnd
            || stream.total_in() != compressed.len() as u64
            || stream.total_out() != self.size as u64
        {
            return Err(Issue::Identity);
        }
        verify_decoded(&bytes[..self.size], expected, kind)
    }
}

pub(super) fn verify_decoded(body: &[u8], expected: &tree::Oid, kind: Kind) -> Result<()> {
    let mut hash = Sha1::new();
    hash.update(format!("{} {}\0", kind.name(), body.len()));
    hash.update(body);
    if &hash.finalize()[..] != expected {
        return Err(Issue::Identity);
    }
    match kind {
        Kind::Blob => Ok(()),
        Kind::Commit => valid_commit(body),
        Kind::Tree => valid_tree(body, expected),
    }
}

#[cfg(test)]
#[path = "git_retained_packed_index_tests.rs"]
pub(super) mod tests;
