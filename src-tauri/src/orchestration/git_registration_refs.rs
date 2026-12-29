//! A peer's HEAD can indirectly refer to another branch. Only one
//! canonical direct name may be investigated per owner. No reference
//! names, owner identities or filenames are published from this check.
use super::*;

pub(super) fn inspect(
    seen: &mut BTreeMap<String, String>,
    common: &File,
    dev: u64,
    head: &str,
    blocked: &str,
) -> Result<()> {
    reference(head, blocked)?;
    let Some(branch) = head.strip_prefix("ref: refs/heads/") else {
        return Ok(());
    };
    // A symbolic ref in the other owner's direct slot might redirect
    // back to this branch even with a different literal HEAD. Reject it.
    let (folder, proof) = branch_path(common, branch, dev)?;
    if let Some(folder) = folder {
        let leaf = branch.rsplit('/').next().ok_or(Issue::Unsupported)?;
        if member(&folder, leaf, dev)?.is_some() && !oid(&link(&folder, leaf)?.0) {
            return Err(Issue::Conflict);
        }
    }
    if branch_path(common, branch, dev)?.1 != proof
        || seen.insert(branch.to_owned(), proof).is_some()
    {
        return Err(Issue::Conflict);
    }
    Ok(())
}

pub(super) fn aliases(common: &File, branch: &str, check: &mut impl FnMut() -> bool) -> Result<()> {
    let Some(refs) = subdir(common, "refs")? else {
        return Ok(());
    };
    let Some(mut dir) = subdir(&refs, "heads")? else {
        return Ok(());
    };
    let mut total = 0usize;
    let mut components = branch.split('/').peekable();
    while let Some(part) = components.next() {
        for raw in Dir::read_from(&dir).map_err(|_| Issue::Linkage)? {
            let entry = raw.map_err(|_| Issue::Linkage)?;
            let name = entry.file_name().to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            total += 1;
            if total > 2048 {
                return Err(Issue::Limit);
            }
            if total % 32 == 1 && !check() {
                return Err(Issue::Interrupted);
            }
            if name != part.as_bytes() && name.eq_ignore_ascii_case(part.as_bytes()) {
                return Err(Issue::Conflict);
            }
        }
        if components.peek().is_none() {
            break;
        }
        let Some(next) = subdir(&dir, part)? else {
            break;
        };
        dir = next;
    }
    Ok(())
}
