//! A separate file inventory can contain a single ordinary member. The
//! SpreadsheetML and WordprocessingML callers still require at least five
//! parts. Never return decompressed bytes or trust directory lengths alone.
use super::*;
use crc32fast::Hasher;
use flate2::{Decompress, FlushDecompress, Status};

pub(crate) fn checked_inventory(
    raw: &[u8],
    supported: fn(&str) -> bool,
    live: &dyn Fn() -> bool,
) -> Result<Vec<(String, usize)>> {
    ensure(live())?;
    let mut entries = Vec::new();
    for member in index(raw, supported, 1)? {
        ensure(live())?;
        let h = slice(raw, member.central, 46)?;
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
        entries.push((member.name, member.size));
    }
    entries.sort_unstable();
    ensure(live())?;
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
