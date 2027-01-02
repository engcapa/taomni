//! Shared format-independent bounded direct/instruction stream and delta
//! decoding. REF and OFS provenance, graph validation and fingerprints
//! are intentionally separate from this pure private byte interpreter.
use super::*;

pub(super) const MAX_TOTAL: usize = 16 * 1024 * 1024;

pub(super) fn charge(total: &mut usize, bytes: usize) -> Result<()> {
    *total = total
        .checked_add(bytes)
        .filter(|v| *v <= MAX_TOTAL)
        .ok_or(Issue::Limit)?;
    Ok(())
}

pub(super) fn inflate(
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

pub(super) fn apply_delta(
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
