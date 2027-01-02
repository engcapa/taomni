//! Advisory checkout status only. This snapshot cannot reserve a branch.
//! Never follow a listed path or disclose a path, ref, OID or lock reason.
use super::*;
use std::collections::BTreeSet;
use unicode_normalization::UnicodeNormalization;

const MAX_BYTES: usize = 1024 * 1024;
const MAX_WORKTREES: usize = 4096;
const MAX_PATH: usize = 4096;
const MAX_REASON: usize = 1024;

pub(super) fn inspect(
    repo: &Repo,
    reference: &str,
    width: usize,
    check: &impl Fn() -> Result<()>,
) -> Result<&'static str> {
    let root = checked_path(&repo.root).map_err(|_| changed())?;
    let status = classify(root, reference, width, || {
        objects::read_object(
            repo,
            &["worktree", "list", "--porcelain", "-z"],
            MAX_BYTES,
            check,
        )
    })?;
    check()?;
    Ok(status)
}

// Compare the main checkout exactly, allowing Git's slash spelling of a
// Windows drive path and the verbatim prefix returned by canonicalize().
fn checkout(raw: &str, windows: bool) -> Result<String> {
    if raw.len() > MAX_PATH || raw.chars().any(char::is_control) {
        return Err(changed());
    }
    let path = if windows {
        let slashes = raw.replace('\\', "/");
        let drive = slashes.strip_prefix("//?/").unwrap_or(&slashes);
        if !drive
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            || drive.get(1..3) != Some(":/")
        {
            return Err(changed());
        }
        let mut path = drive.to_owned();
        path[..1].make_ascii_uppercase();
        path
    } else {
        if !raw.starts_with('/') || raw.contains('\\') {
            return Err(changed());
        }
        raw.to_owned()
    };
    let relative = &path[if windows { 3 } else { 1 }..];
    if relative.split('/').any(|part| {
        matches!(part, "" | "." | "..")
            || (windows
                && (part.ends_with(['.', ' '])
                    || part.contains([':', '?', '*', '"', '|', '<', '>'])))
    }) {
        return Err(changed());
    }
    Ok(path)
}

fn classify(
    root: &str,
    reference: &str,
    width: usize,
    list: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<&'static str> {
    if !matches!(width, 40 | 64)
        || !branch::local_ref(reference).is_ok_and(|name| name == reference)
    {
        return Err(changed());
    }
    let windows = !root.starts_with('/') || root.starts_with("//?/");
    let root = checkout(root, windows)?;
    let bytes = list()?;
    if bytes.len() > MAX_BYTES {
        return Err(changed());
    }
    let records = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.strip_suffix("\0\0"))
        .ok_or_else(changed)?;
    let mut paths = BTreeSet::new();
    let mut branches = BTreeSet::new();
    let mut occupied = false;
    for record in records.split("\0\0") {
        if paths.len() >= MAX_WORKTREES {
            return Err(changed());
        }
        let mut fields = record.split('\0');
        let path = fields
            .next()
            .and_then(|s| s.strip_prefix("worktree "))
            .ok_or_else(changed)?;
        let path = checkout(path, windows)?;
        let key: String = path.nfd().flat_map(char::to_lowercase).nfd().collect();
        if (paths.is_empty() && path != root) || !paths.insert(key) {
            return Err(changed());
        }
        let head = fields
            .next()
            .and_then(|s| s.strip_prefix("HEAD "))
            .ok_or_else(changed)?;
        if head.len() != width || !refs::oid(head) {
            return Err(changed());
        }
        // A detached HEAD can hide the branch being rebased or bisected.
        // Other worktrees may legitimately use the reserved attempt namespace.
        let branch = fields
            .next()
            .and_then(|s| s.strip_prefix("branch "))
            .ok_or_else(changed)?;
        let name = branch.strip_prefix("refs/heads/").ok_or_else(changed)?;
        if name.len() > 255
            || name == "HEAD"
            || name.starts_with("refs/")
            || name.split('/').count() > 32
            || !name.split('/').all(refs::segment)
            || !branches.insert(branch.to_ascii_lowercase())
            || (branch != reference && branch.eq_ignore_ascii_case(reference))
        {
            return Err(changed());
        }
        let target = branch == reference;
        // Only a lock on the exact target still proves occupancy. Prunable
        // registrations, additional fields and unknown states are ambiguous.
        if let Some(field) = fields.next() {
            let locked = field == "locked"
                || field.strip_prefix("locked ").is_some_and(|reason| {
                    !reason.trim().is_empty()
                        && reason.len() <= MAX_REASON
                        && !reason.chars().any(char::is_control)
                });
            if !target || !locked || fields.next().is_some() {
                return Err(changed());
            }
        }
        // Even a positive match must not mask a malformed later entry.
        occupied |= target;
    }
    Ok(if occupied { "inUse" } else { "free" })
}

#[cfg(test)]
#[path = "occupancy_tests.rs"]
mod tests;
