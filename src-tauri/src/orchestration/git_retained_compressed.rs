//! Read only a bounded DIRC v4 suffix and the retained bytes of the
//! immediately preceding reconstructed name. No name from here is used
//! as a filesystem operand, returned to IPC or persisted as text.
use super::*;
use serde_json::{Value, json};

fn strip_count(raw: &mut &[u8]) -> Result<usize> {
    // The index uses Git's OFS_DELTA encoding. Each continuation adds
    // one before the next left shift. A third byte always describes
    // more than the maximum supported 4094-byte previous name.
    let first = take(raw, 1)?[0];
    let high = usize::from(first & 0x7f);
    if first & 0x80 == 0 {
        return Ok(high);
    }
    let tail = take(raw, 1)?[0];
    if tail & 0x80 != 0 {
        return Err(Issue::Unsupported);
    }
    Ok(((high + 1) << 7) + usize::from(tail))
}

#[cfg(test)]
pub(super) fn path(previous: &str, size: usize, raw: &mut &[u8]) -> Result<String> {
    entry(previous, size, raw).map(|(name, _)| name)
}

// An offset table may only point to a name that can be decoded
// independently, without borrowing bytes from the preceding block.
pub(super) fn entry(previous: &str, size: usize, raw: &mut &[u8]) -> Result<(String, bool)> {
    if !(1..=4094).contains(&size) || previous.len() > 4094 {
        return Err(Issue::Unsupported);
    }
    let strip = strip_count(raw)?;
    let retained = previous
        .len()
        .checked_sub(strip)
        .ok_or(Issue::Unsupported)?;
    // The 12-bit field is the full decompressed byte length. Equal or
    // shorter would duplicate the previous name or precede it in order.
    let suffix = size
        .checked_sub(retained)
        .filter(|n| *n > 0)
        .ok_or(Issue::Unsupported)?;
    let encoded = take(raw, suffix + 1)?;
    let (append, nul) = encoded.split_at(suffix);
    if nul != [0] || append.contains(&0) {
        return Err(Issue::Unsupported);
    }
    let mut name = Vec::with_capacity(size);
    // Prefix compression works on bytes, so a valid common prefix can
    // end in the middle of a multibyte character. Validate only after
    // appending the suffix. Version 4 has no alignment padding.
    name.extend_from_slice(&previous.as_bytes()[..retained]);
    name.extend_from_slice(append);
    Ok((
        String::from_utf8(name).map_err(|_| Issue::Unsupported)?,
        retained == 0,
    ))
}

impl Parsed {
    pub(in super::super) fn v4(&self) -> bool {
        self.compressed
    }

    pub(in super::super) fn details(&self, disk: &Rows) -> Result<Value> {
        if !self.v4() {
            return Err(Issue::Unsupported);
        }
        let flags = self.extended.as_ref().ok_or(Issue::Unsupported)?;
        // Validate the joint namespace before projecting even an ordinal.
        // All staged records, including intent placeholders, retain their
        // source order. Remaining disk-only files form a separate suffix.
        let original: BTreeSet<_> = self.entries.keys().chain(flags.intent.keys()).collect();
        if original.len() != self.entries.len() + flags.intent.len() || original.len() > MAX_ENTRIES
        {
            return Err(Issue::Identity);
        }
        let union: BTreeSet<_> = original.iter().copied().chain(disk.keys()).collect();
        names(union.into_iter(), MAX_ENTRIES * 2)?;
        let mut rows = Vec::with_capacity(original.len() + disk.len());
        for name in original {
            let position = rows.len() + 1;
            if let Some(&(mode, oid)) = self.entries.get(name) {
                let role = if flags.skipped.contains(name) {
                    "skipped"
                } else {
                    "ordinary"
                };
                let state = extended::difference(mode, oid, disk.get(name));
                rows.push(json!({"position":position,"role":role,"state":state}));
            } else {
                let state = if disk.contains_key(name) {
                    "present"
                } else {
                    "missing"
                };
                rows.push(json!({"position":position,"role":"intent","state":state}));
            }
        }
        for name in disk.keys() {
            if !self.entries.contains_key(name) && !flags.intent.contains_key(name) {
                rows.push(json!({"position":rows.len()+1,"role":"disk","state":"diskOnly"}));
            }
        }
        if rows.len() > 2 * MAX_ENTRIES {
            return Err(Issue::Limit);
        }
        Ok(Value::Array(rows))
    }
}

#[cfg(test)]
#[path = "git_retained_compressed_tests.rs"]
mod tests;
