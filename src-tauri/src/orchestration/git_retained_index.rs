//! Separate, bounded stage-0 readers for DIRC v2, v3 and v4.
//! The trailing SHA-1 and object IDs are Git format checks. Independent
//! SHA-256 seals bind the exact bytes and the canonical stage entries.
use super::*;
use sha1::Sha1;
use std::collections::{BTreeMap, BTreeSet};

#[path = "git_retained_compressed.rs"]
mod compressed;
#[path = "git_retained_conflict_rows.rs"]
mod conflicts;
pub(super) use conflicts::Unmerged;
#[path = "git_retained_extended.rs"]
mod extended;

pub(super) type Rows = BTreeMap<String, (u32, tree::Oid)>;
pub(in crate::orchestration) const MAX_INDEX_BYTES: usize = 128 * 1024;
const MAX_DEPTH: usize = 12;

fn take<'a>(raw: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (head, rest) = raw.split_at_checked(n).ok_or(Issue::Unsupported)?;
    *raw = rest;
    Ok(head)
}

fn number(raw: &[u8]) -> Result<usize> {
    let b: [u8; 4] = raw.try_into().map_err(|_| Issue::Unsupported)?;
    usize::try_from(u32::from_be_bytes(b)).map_err(|_| Issue::Limit)
}

pub(super) fn subpath(value: &str) -> bool {
    (1..=255).contains(&value.len())
        && !matches!(value, "." | "..")
        && !value.eq_ignore_ascii_case(".git")
        && !value.ends_with(['.', ' '])
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '_' | '-' | '.' | ' ' | '\u{4e00}'..='\u{9fff}')
        })
}

// File names, every intervening directory and component spelling must
// be unambiguous on both case-sensitive and case-folding filesystems.
fn names<'a>(paths: impl Iterator<Item = &'a String>, cap: usize) -> Result<()> {
    let mut used = BTreeMap::new();
    for path in paths {
        let mut rest = path.as_str();
        let mut count = 0;
        while !rest.is_empty() {
            count += 1;
            let (part, more) = rest
                .split_once('/')
                .map_or((rest, None), |(part, next)| (part, Some(next)));
            if count > MAX_DEPTH + 1 || !subpath(part) || more == Some("") {
                return Err(Issue::Unsupported);
            }
            let end = path.len() - rest.len() + part.len();
            let spelling = &path[..end];
            let old = used.insert(spelling.to_ascii_lowercase(), (spelling, more.is_some()));
            if old.is_some_and(|(prior, dir)| prior != spelling || !dir || more.is_none()) {
                return Err(Issue::Conflict);
            }
            if used.len() > cap {
                return Err(Issue::Limit);
            }
            rest = more.unwrap_or("");
        }
        if count == 0 || path.len() > 4094 {
            return Err(Issue::Unsupported);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Folder<'a> {
    children: BTreeMap<&'a str, Folder<'a>>,
    direct: Vec<(&'a str, u32, tree::Oid)>,
}

struct Cache {
    contains_intent: bool,
    entries: usize,
    oid: tree::Oid,
    children: BTreeMap<String, Cache>,
}

fn build(rows: &Rows) -> Result<Cache> {
    names(rows.keys(), MAX_ENTRIES)?;
    let mut root = Folder::default();
    for (path, (mode, oid)) in rows {
        let mut folder = &mut root;
        let mut remaining = path.as_str();
        while let Some((part, next)) = remaining.split_once('/') {
            folder = folder.children.entry(part).or_default();
            remaining = next;
        }
        folder.direct.push((remaining, *mode, *oid));
    }
    root.collect()
}

impl Folder<'_> {
    fn collect(self) -> Result<Cache> {
        let mut current = tree::Tree::default();
        let mut entries = self.direct.len();
        for (name, mode, oid) in self.direct {
            current.insert(name, mode, false, oid)?;
        }
        let mut children = BTreeMap::new();
        for (name, folder) in self.children {
            let child = folder.collect()?;
            entries += child.entries;
            current.insert(name, 0, true, child.oid)?;
            children.insert(name.to_owned(), child);
        }
        Ok(Cache {
            contains_intent: false,
            entries,
            oid: current.finish(true).ok_or(Issue::Unsupported)?,
            children,
        })
    }
}

fn token<'a>(raw: &mut &'a [u8], delimiter: u8, limit: usize) -> Result<&'a str> {
    let len = raw
        .iter()
        .take(limit + 1)
        .position(|c| *c == delimiter)
        .ok_or(Issue::Unsupported)?;
    let value = take(raw, len + 1)?;
    std::str::from_utf8(&value[..len]).map_err(|_| Issue::Unsupported)
}

fn count(s: &str) -> Result<usize> {
    let n = s.parse::<usize>().map_err(|_| Issue::Unsupported)?;
    if n > MAX_ENTRIES || s != n.to_string() {
        return Err(Issue::Unsupported);
    }
    Ok(n)
}

impl Cache {
    // An invalidated cache node has no OID. Never take an ID from the
    // optional extension as authority. Every valid node must agree with
    // the reconstructed rows. Unhandled extensions fail closed.
    fn validate(&self, data: &mut &[u8], parent_valid: bool) -> Result<()> {
        let n = token(data, b' ', 4)?;
        let children = count(token(data, b'\n', 3)?)?;
        let valid = n != "-1";
        if (valid && self.contains_intent)
            || (parent_valid && !valid)
            || children > self.children.len()
            || (valid
                && (count(n)? != self.entries
                    || children != self.children.len()
                    || take(data, 20)? != self.oid))
        {
            return Err(Issue::Unsupported);
        }
        let mut seen = BTreeSet::new();
        for _ in 0..children {
            let name = token(data, 0, 255)?;
            if !seen.insert(name) {
                return Err(Issue::Conflict);
            }
            self.children
                .get(name)
                .ok_or(Issue::Unsupported)?
                .validate(data, valid)?;
        }
        Ok(())
    }
}

pub(super) struct Parsed {
    pub(super) entries: Rows,
    pub(super) tree: String,
    extended: Option<extended::Flags>,
    compressed: bool,
}

pub(super) fn parse(bytes: &[u8], check: &mut impl FnMut() -> bool) -> Result<Parsed> {
    // The original reader never upgrades an old approval to another format.
    decode(bytes, 2, check)
}

pub(super) fn parse_v3(bytes: &[u8], check: &mut impl FnMut() -> bool) -> Result<Parsed> {
    decode(bytes, 3, check)
}

pub(super) fn parse_v4(bytes: &[u8], check: &mut impl FnMut() -> bool) -> Result<Parsed> {
    decode(bytes, 4, check)
}

fn decode(bytes: &[u8], version: usize, check: &mut impl FnMut() -> bool) -> Result<Parsed> {
    let extended_word = matches!(version, 3 | 4);
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(Issue::Limit);
    }
    if bytes.len() < 32 || &bytes[..4] != b"DIRC" || number(&bytes[4..8])? != version {
        return Err(Issue::Unsupported);
    }
    let (body, trailer) = bytes.split_at(bytes.len() - 20);
    if &Sha1::digest(body)[..] != trailer {
        return Err(Issue::Identity);
    }
    let n = number(&body[8..12])?;
    if n > MAX_ENTRIES {
        return Err(Issue::Limit);
    }
    let mut data = &body[12..];
    let mut entries = Rows::new();
    let mut extended = extended_word.then(extended::Flags::default);
    for _ in 0..n {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let record = take(&mut data, 62)?;
        let mode = number(&record[24..28])? as u32;
        let oid: tree::Oid = record[40..60].try_into().map_err(|_| Issue::Unsupported)?;
        let raw = u16::from_be_bytes([record[60], record[61]]);
        let size = usize::from(raw & 0x0fff);
        // CE_VALID and every conflict stage are unsupported. Never
        // treat the pathname escape as a literal length.
        if raw & 0xb000 != 0
            || size == 0
            || size == 0xfff
            || oid == [0; 20]
            || !matches!(mode, 0o100644 | 0o100755)
        {
            return Err(Issue::Unsupported);
        }
        let extra = if raw & 0x4000 != 0 {
            if !extended_word {
                return Err(Issue::Unsupported);
            }
            let bytes = take(&mut data, 2)?;
            Some(u16::from_be_bytes([bytes[0], bytes[1]]))
        } else {
            None
        };
        let path = if version == 4 {
            let previous = entries
                .last_key_value()
                .map_or("", |(path, _)| path.as_str());
            compressed::path(previous, size, &mut data)?
        } else {
            let plain =
                std::str::from_utf8(take(&mut data, size)?).map_err(|_| Issue::Unsupported)?;
            let base = if extra.is_some() { 64 } else { 62 };
            let padding = 8 - ((base + size) % 8);
            if take(&mut data, padding)?.iter().any(|v| *v != 0) {
                return Err(Issue::Unsupported);
            }
            plain.to_owned()
        };
        if entries
            .last_key_value()
            .is_some_and(|(p, _)| p.as_bytes() >= path.as_bytes())
        {
            return Err(Issue::Unsupported);
        }
        if let Some(bits) = extra {
            extended
                .as_mut()
                .ok_or(Issue::Unsupported)?
                .insert(&path, mode, oid, bits)?;
        }
        entries.insert(path, (mode, oid));
    }
    let mut tree = build(&entries)?;
    if let Some(flags) = &extended {
        flags.invalidate(&mut tree)?;
    }
    if !data.is_empty() {
        if take(&mut data, 4)? != b"TREE" {
            return Err(Issue::Unsupported);
        }
        let size = number(take(&mut data, 4)?)?;
        if size != data.len() || !token(&mut data, 0, 0)?.is_empty() {
            return Err(Issue::Unsupported);
        }
        tree.validate(&mut data, false)?;
        if !data.is_empty() {
            return Err(Issue::Unsupported);
        }
    }
    if !check() {
        return Err(Issue::Interrupted);
    }
    if let Some(flags) = &extended
        && !flags.intent.is_empty()
    {
        // Intent-to-add has a Git placeholder, never a staged blob.
        for path in flags.intent.keys() {
            entries.remove(path).ok_or(Issue::Identity)?;
        }
        tree = build(&entries)?;
    }
    Ok(Parsed {
        compressed: version == 4,
        extended,
        entries,
        tree: hex::encode(tree.oid),
    })
}

#[derive(Default, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration) struct Difference {
    unchanged: usize,
    content_only: usize,
    mode_only: usize,
    content_and_mode: usize,
    index_only: usize,
    disk_only: usize,
}

impl Parsed {
    // Include intent placeholders in the reported ordinal, while never
    // treating their empty object reference as a staged version.
    pub(super) fn public_slot(&self) -> Result<(&str, tree::Oid, u16)> {
        let mut paths = self.entries.keys().collect::<BTreeSet<_>>();
        if let Some(flags) = &self.extended {
            paths.extend(flags.intent.keys());
        }
        let mut selected = paths.into_iter().enumerate().filter(|(_, name)| {
            !name.contains('/') && name.to_ascii_lowercase().ends_with(".public.txt")
        });
        let (offset, name) = selected.next().ok_or(Issue::Unsupported)?;
        if selected.next().is_some()
            || !name.ends_with(".public.txt")
            || !crate::orchestration::worktree_mgr::inputs::public::candidate(name)
            || self
                .extended
                .as_ref()
                .is_some_and(|f| f.skipped.contains(name) || f.intent.contains_key(name))
        {
            return Err(Issue::Unsupported);
        }
        let &(0o100644, oid) = self.entries.get(name).ok_or(Issue::Identity)? else {
            return Err(Issue::Unsupported);
        };
        Ok((
            name,
            oid,
            u16::try_from(offset + 1).map_err(|_| Issue::Limit)?,
        ))
    }

    pub(super) fn compare(&self, disk: &Rows) -> Result<Difference> {
        if self.extended.is_some() {
            return Err(Issue::Unsupported);
        }
        names(disk.keys(), MAX_ENTRIES)?;
        let union: BTreeSet<_> = self.entries.keys().chain(disk.keys()).collect();
        names(union.into_iter(), MAX_ENTRIES * 2)?;
        let mut delta = Difference::default();
        for (path, (mode, oid)) in &self.entries {
            let Some((other, blob)) = disk.get(path) else {
                delta.index_only += 1;
                continue;
            };
            match (other == mode, blob == oid) {
                (true, true) => delta.unchanged += 1,
                (true, false) => delta.content_only += 1,
                (false, true) => delta.mode_only += 1,
                (false, false) => delta.content_and_mode += 1,
            }
        }
        delta.disk_only = disk
            .keys()
            .filter(|key| !self.entries.contains_key(*key))
            .count();
        Ok(delta)
    }
}

#[cfg(test)]
#[path = "git_retained_index_tests.rs"]
mod tests;
