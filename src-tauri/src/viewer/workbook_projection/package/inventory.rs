//! A separate file inventory can contain a single ordinary member. The
//! SpreadsheetML and WordprocessingML callers still require at least five
//! parts. Never return decompressed bytes or trust directory lengths alone.
use super::*;
use crc32fast::Hasher;
use flate2::{Decompress, FlushDecompress, Status};

// A directory is optional metadata for a prefix that a permitted file
// already discloses. Check the exact spelling even for out-of-order
// records. A directory alone cannot add a name to the owner's inventory.
fn parent_marker(h: &[u8], name: &str, headers: &[Header]) -> Result<()> {
    let dos = short(h, 38)?;
    let unix = short(h, 40)?;
    ensure(
        short(h, 36)? == 0
            && matches!(short(h, 6)?, 10 | 20)
            && dos & !0x31 == 0
            && match h[5] {
                0 => unix == 0 && dos & 0x10 != 0,
                3 => unix & !0o777 == 0o040000,
                _ => false,
            },
    )?;
    let path = name.strip_suffix('/').ok_or(Unsupported)?;
    ensure(path.split('/').all(|part| !matches!(part, "" | "." | "..")))?;
    ensure(
        headers
            .iter()
            .any(|file| file.size > 0 && file.name.starts_with(name)),
    )
}

pub(crate) fn checked_inventory(
    raw: &[u8],
    supported: fn(&str) -> bool,
    live: &dyn Fn() -> bool,
) -> Result<Vec<(String, usize)>> {
    ensure(live())?;
    let mut entries = Vec::new();
    let headers = index(raw, supported, Purpose::PublicInventory)?;
    for member in &headers {
        ensure(live())?;
        let h = slice(raw, member.central, 46)?;
        if member.name.ends_with('/') {
            parent_marker(h, &member.name, &headers)?;
            continue;
        }
        let method = short(h, 10)?;
        let version = short(h, 6)?;
        let mode = short(h, 40)?;
        // Accept regular files with ordinary Unix mode bits, or DOS
        // files with no foreign file type. No executable, system, hidden,
        // volume label, directory, reparse, link or special-device bits.
        ensure(
            matches!(h[5], 0 | 3)
                && (h[5] == 3 || mode == 0)
                && mode & !0o100666 == 0
                && short(h, 38)? & !0x21 == 0
                && short(h, 36)? <= 1
                && (version == 20 || (method == 0 && version == 10)),
        )?;
        let compressed = slice(
            raw,
            member.offset + 30 + member.name.len(),
            member.compressed,
        )?;
        let crc = if method == 0 {
            ensure(compressed.len() == member.size)?;
            let mut hasher = Hasher::new();
            for chunk in compressed.chunks(16384) {
                ensure(live())?;
                hasher.update(chunk);
            }
            hasher.finalize()
        } else {
            inflate_crc(compressed, member.size, live)?
        };
        ensure(crc as usize == long(h, 16)? && live())?;
        entries.push((member.name.clone(), member.size));
    }
    entries.sort_unstable();
    ensure(!entries.is_empty() && live())?;
    Ok(entries)
}

fn inflate_crc(input: &[u8], size: usize, live: &dyn Fn() -> bool) -> Result<u32> {
    let mut stream = Decompress::new(false);
    let mut buffer = Zeroizing::new(vec![0u8; 16384]);
    let mut hasher = Hasher::new();
    loop {
        ensure(live())?;
        let start = stream.total_in() as usize;
        let before = stream.total_out();
        let status = stream
            .decompress(
                input.get(start..).ok_or(Unsupported)?,
                &mut buffer,
                FlushDecompress::None,
            )
            .map_err(|_| Unsupported)?;
        ensure(stream.total_out() <= size as u64)?;
        let chunk = stream.total_out().checked_sub(before).ok_or(Unsupported)?;
        hasher.update(buffer.get(..chunk as usize).ok_or(Unsupported)?);
        if status == Status::StreamEnd {
            // An apparent second stream, garbage tail or short file must
            // not be disguised by an otherwise correct CRC and prefix.
            ensure(stream.total_in() == input.len() as u64 && stream.total_out() == size as u64)?;
            return Ok(hasher.finalize());
        }
        ensure(chunk > 0 || stream.total_in() > start as u64)?;
    }
}
