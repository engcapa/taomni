//! Git's optional entry offset table and end-of-entries marker can describe
//! a parallel reader. Never seek using these hints. Derive boundaries from
//! the sequentially validated records, then compare the complete table.
use super::{Cache, Digest, Issue, Result, Sha1, number, take, token};

// Unmerged paths may occur in several consecutive stage records. A
// fully repeated v4 name is canonical only at a declared block start.
pub(super) struct Boundary {
    pub(super) offset: usize,
    pub(super) independent: bool,
    pub(super) needs_block_start: bool,
}

fn table(mut payload: &[u8], entries: &[Boundary], check: &mut impl FnMut() -> bool) -> Result<()> {
    if number(take(&mut payload, 4)?)? != 1
        || payload.is_empty()
        || !payload.len().is_multiple_of(8)
        || payload.len() / 8 > entries.len()
    {
        return Err(Issue::Unsupported);
    }
    let mut next = 0_usize;
    while !payload.is_empty() {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let offset = number(take(&mut payload, 4)?)?;
        let count = number(take(&mut payload, 4)?)?;
        let start = entries.get(next).ok_or(Issue::Unsupported)?;
        if count == 0 || start.offset != offset || !start.independent {
            return Err(Issue::Unsupported);
        }
        let end = next
            .checked_add(count)
            .filter(|&end| end <= entries.len())
            .ok_or(Issue::Unsupported)?;
        if entries[next + 1..end]
            .iter()
            .any(|entry| entry.needs_block_start)
        {
            return Err(Issue::Unsupported);
        }
        next = end;
    }
    if next != entries.len() {
        return Err(Issue::Unsupported);
    }
    Ok(())
}

pub(super) fn validate(
    mut data: &[u8],
    end_of_entries: usize,
    entries: &[Boundary],
    tree: &Cache,
    check: &mut impl FnMut() -> bool,
) -> Result<()> {
    let requires_table = entries.iter().any(|entry| entry.needs_block_start);
    let mut headers = Sha1::new();
    let mut has_table = false;
    let mut has_tree = false;
    while !data.is_empty() {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let header = take(&mut data, 8)?;
        let size = number(&header[4..])?;
        let mut payload = take(&mut data, size)?;
        match &header[..4] {
            b"IEOT" if !has_table && !has_tree => {
                table(payload, entries, check)?;
                has_table = true;
            }
            b"TREE" if !has_tree => {
                if !token(&mut payload, 0, 0)?.is_empty() {
                    return Err(Issue::Unsupported);
                }
                tree.validate(&mut payload, false)?;
                if !payload.is_empty() {
                    return Err(Issue::Unsupported);
                }
                has_tree = true;
            }
            b"EOIE" if data.is_empty() && size == 24 && (!requires_table || has_table) => {
                // The end marker covers only the preceding extension
                // signatures and sizes. The index trailer covers all bytes.
                if number(&payload[..4])? != end_of_entries
                    || headers.finalize()[..] != payload[4..]
                {
                    return Err(Issue::Identity);
                }
                return Ok(());
            }
            _ => return Err(Issue::Unsupported),
        }
        headers.update(header);
    }
    // A legacy index may end at the entries or its single TREE cache.
    // For a new offset table require the independently checked end marker.
    if has_table || requires_table {
        return Err(Issue::Unsupported);
    }
    Ok(())
}
