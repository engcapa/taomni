//! Require a small ordinary ZIP with mutually consistent local and central
//! headers. Check the physical directory before constructing a ZIP index
//! that might otherwise coalesce aliases or duplicate member names.
use super::*;
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
};

const MAX_MEMBERS: usize = 64;
pub(super) mod inventory;
#[cfg(test)]
mod inventory_parents;
struct Header {
    name: String,
    size: usize,
    compressed: usize,
    offset: usize,
    central: usize,
}
fn slice(raw: &[u8], p: usize, n: usize) -> Result<&[u8]> {
    raw.get(p..p.checked_add(n).ok_or(Unsupported)?)
        .ok_or(Unsupported)
}
fn short(raw: &[u8], p: usize) -> Result<usize> {
    let bytes = slice(raw, p, 2)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]) as usize)
}
fn long(raw: &[u8], p: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(slice(raw, p, 4)?.try_into().map_err(|_| Unsupported)?) as usize)
}

enum Purpose {
    Office,
    PublicInventory,
}

fn index(raw: &[u8], supported: fn(&str) -> bool, purpose: Purpose) -> Result<Vec<Header>> {
    let minimum = match purpose {
        Purpose::Office => 5,
        Purpose::PublicInventory => 1,
    };
    ensure((22..=MAX_FILE).contains(&raw.len()))?;
    let end = raw.len() - 22;
    let dir = &raw[end..];
    let count = short(dir, 10)?;
    let start = long(dir, 16)?;
    ensure(
        dir.starts_with(b"PK\x05\x06")
            && long(dir, 4)? == 0
            && short(dir, 8)? == count
            && (minimum..=MAX_MEMBERS).contains(&count)
            && short(dir, 20)? == 0
            && start.checked_add(long(dir, 12)?) == Some(end),
    )?;
    let mut headers = Vec::new();
    let mut names = BTreeSet::new();
    let mut total = 0usize;
    let mut pos = start;
    for _ in 0..count {
        let h = slice(raw, pos, 46)?;
        let size = long(h, 24)?;
        let compressed = long(h, 20)?;
        let n = short(h, 28)?;
        let offset = long(h, 42)?;
        ensure(
            h.starts_with(b"PK\x01\x02")
                && short(h, 8)? & !0x800 == 0
                && matches!(short(h, 10)?, 0 | 8)
                && size <= MAX_PART
                && compressed <= MAX_FILE
                && (1..=96).contains(&n)
                && short(h, 30)? == 0
                && short(h, 32)? == 0
                && short(h, 34)? == 0
                && offset < start,
        )?;
        total = total.checked_add(size).ok_or(Unsupported)?;
        ensure(total <= MAX_EXPANDED)?;
        let name = std::str::from_utf8(slice(raw, pos + 46, n)?).map_err(|_| Unsupported)?;
        ensure(name.is_ascii() && names.insert(name.to_ascii_lowercase()))?;
        if matches!(purpose, Purpose::PublicInventory) && name.ends_with('/') {
            // Count markers as physical records and keep them for the local
            // header, contiguity and attribute checks. Office never opts in.
            ensure(size == 0 && compressed == 0 && short(h, 10)? == 0 && long(h, 16)? == 0)?;
        } else {
            ensure(size > 0 && compressed > 0 && supported(name))?;
        }
        let local = slice(raw, offset, 30)?;
        ensure(
            local.starts_with(b"PK\x03\x04")
                && h[6..30] == local[4..28]
                && short(local, 28)? == 0
                && slice(raw, offset + 30, n)? == name.as_bytes(),
        )?;
        headers.push(Header {
            name: name.to_owned(),
            size,
            compressed,
            offset,
            central: pos,
        });
        pos += 46 + n;
    }
    ensure(pos == end)?;
    // Reject unlisted local headers, gaps, hidden data, overlapping
    // entries, data descriptors, ZIP64 and archive comments.
    let mut ordered = headers.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|e| e.offset);
    let mut cursor = 0;
    for h in ordered {
        ensure(h.offset == cursor)?;
        cursor += 30 + h.name.len() + h.compressed;
        ensure(cursor <= start)?;
    }
    ensure(cursor == start)?;
    Ok(headers)
}

pub(super) fn open(raw: &[u8], live: &dyn Fn() -> bool) -> Result<Parts> {
    open_for(raw, live, book::supported)
}

// The container rules are shared. Each caller supplies a closed, disjoint
// list of allowed part names and verifies its own types and relationships.
pub(super) fn open_for(
    raw: &[u8],
    live: &dyn Fn() -> bool,
    supported: fn(&str) -> bool,
) -> Result<Parts> {
    ensure(live())?;
    let headers = index(raw, supported, Purpose::Office)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(raw)).map_err(|_| Unsupported)?;
    ensure(archive.len() == headers.len())?;
    let mut parts = Parts::new();
    for (i, h) in headers.into_iter().enumerate() {
        ensure(live())?;
        let entry = archive.by_index(i).map_err(|_| Unsupported)?;
        ensure(
            !entry.is_dir()
                && !entry.is_symlink()
                && !entry.encrypted()
                && entry.name().map_err(|_| Unsupported)? == h.name.as_str()
                && entry.size() == h.size as u64
                && entry.compressed_size() == h.compressed as u64,
        )?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(h.size));
        let mut chunk = Zeroizing::new(vec![0u8; 16384]);
        let mut reader = entry.take((h.size + 1) as u64);
        loop {
            ensure(live())?;
            let n = reader.read(&mut chunk).map_err(|_| Unsupported)?;
            if n == 0 {
                break;
            }
            ensure(bytes.len() + n <= h.size)?;
            bytes.extend_from_slice(&chunk[..n]);
        }
        ensure(bytes.len() == h.size && parts.insert(h.name, bytes).is_none())?;
    }
    Ok(parts)
}
