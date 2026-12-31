//! Unmerged entries are not a tree. Keep all stages, including absent
//! sides, and never pass this index to a stage-0 reader or export path.
use super::*;
use serde_json::{Value, json};

type Item = (u32, tree::Oid);
type Stages = [Option<Item>; 4];

pub(in super::super) struct Unmerged {
    pub(in super::super) format: u8,
    pub(in super::super) records: usize,
    pub(in super::super) groups: usize,
    files: BTreeMap<String, Stages>,
    flags: extended::Flags,
}

fn parse_path(
    format: u8,
    size: usize,
    previous: &str,
    extra: bool,
    data: &mut &[u8],
) -> Result<(String, bool)> {
    if format == 4 {
        // Strip zero bytes, append the empty suffix. Only ordered,
        // nonzero stages of this exact path may use the repeated name.
        if data.starts_with(&[0, 0]) && !previous.is_empty() && size == previous.len() {
            take(data, 2)?;
            return Ok((previous.to_owned(), false));
        }
        let (path, independent) = compressed::entry(previous, size, data)?;
        // In a block, another stage uses the empty suffix above. At
        // a restart it must spell out the whole path, never part of it.
        if previous == path && !independent {
            return Err(Issue::Unsupported);
        }
        return Ok((path, independent));
    }
    let name = std::str::from_utf8(take(data, size)?).map_err(|_| Issue::Unsupported)?;
    let base = if extra { 64 } else { 62 };
    if take(data, 8 - (base + size) % 8)?.iter().any(|v| *v != 0) {
        return Err(Issue::Unsupported);
    }
    Ok((name.to_owned(), true))
}

impl Unmerged {
    pub(in super::super) fn parse(bytes: &[u8], check: &mut impl FnMut() -> bool) -> Result<Self> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(Issue::Limit);
        }
        if bytes.len() < 32 || &bytes[..4] != b"DIRC" || !matches!(number(&bytes[4..8])?, 2..=4) {
            return Err(Issue::Unsupported);
        }
        let format = bytes[7];
        let (body, trailer) = bytes.split_at(bytes.len() - 20);
        if &Sha1::digest(body)[..] != trailer {
            return Err(Issue::Identity);
        }
        let records = number(&body[8..12])?;
        if !(2..=MAX_ENTRIES).contains(&records) {
            return Err(Issue::Limit);
        }
        let mut data = &body[12..];
        let mut files = BTreeMap::<String, Stages>::new();
        let mut flags = extended::Flags::default();
        let mut last = 0;
        let mut boundaries = Vec::with_capacity(records);
        for _ in 0..records {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let offset = body.len() - data.len();
            let row = take(&mut data, 62)?;
            let mode = number(&row[24..28])? as u32;
            let oid: tree::Oid = row[40..60].try_into().map_err(|_| Issue::Unsupported)?;
            let word = u16::from_be_bytes([row[60], row[61]]);
            let len = usize::from(word & 0x0fff);
            let stage = usize::from((word >> 12) & 3);
            let extra = word & 0x4000 != 0;
            if !(1..=4094).contains(&len)
                || word & 0x8000 != 0
                || oid == [0; 20]
                || !matches!(mode, 0o100644 | 0o100755)
                || (extra && (format == 2 || stage != 0))
            {
                return Err(Issue::Unsupported);
            }
            let attr = if extra {
                let raw = take(&mut data, 2)?;
                Some(u16::from_be_bytes([raw[0], raw[1]]))
            } else {
                None
            };
            let previous = files.last_key_value().map_or("", |(k, _)| k.as_str());
            let (path, independent) = parse_path(format, len, previous, extra, &mut data)?;
            boundaries.push(offsets::Boundary {
                offset,
                independent,
                needs_block_start: format == 4 && previous == path && independent,
            });
            if previous > path.as_str() || (previous == path && (last == 0 || stage <= last)) {
                return Err(Issue::Conflict);
            }
            if let Some(bits) = attr {
                flags.insert(&path, mode, oid, bits)?;
            }
            let entry = files.entry(path).or_default();
            if entry[stage].replace((mode, oid)).is_some() {
                return Err(Issue::Conflict);
            }
            last = stage;
        }
        let mut groups = 0;
        for slots in files.values() {
            match slots {
                [Some(_), None, None, None] => (),
                [None, Some(_), Some(_), Some(_)]
                | [None, None, Some(_), Some(_)]
                | [None, Some(_), None, Some(_)]
                | [None, Some(_), Some(_), None] => groups += 1,
                // A lone stage can also represent an unresolved rename
                // or an incomplete group. Neither has a supported view.
                _ => return Err(Issue::Unsupported),
            }
        }
        if groups == 0 {
            return Err(Issue::Unsupported);
        }
        let parsed = Self {
            format,
            groups,
            records,
            files,
            flags,
        };
        parsed.validate_extension(data, body.len() - data.len(), &boundaries, check)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(parsed)
    }

    fn validate_extension(
        &self,
        data: &[u8],
        end_of_entries: usize,
        boundaries: &[offsets::Boundary],
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        names(self.files.keys(), MAX_ENTRIES)?;
        if data.is_empty() {
            return if boundaries.iter().any(|entry| entry.needs_block_start) {
                Err(Issue::Unsupported)
            } else {
                Ok(())
            };
        }
        // Use a representative solely for shape. Every ancestor of an
        // unresolved entry is invalidated before checking cache records.
        // Only fully staged siblings can have a verifiable cache ID.
        let mut rows = Rows::new();
        for (path, slots) in &self.files {
            let item = slots.iter().flatten().next().ok_or(Issue::Unsupported)?;
            rows.insert(path.to_owned(), *item);
        }
        let mut cache = build(&rows)?;
        self.flags.invalidate(&mut cache)?;
        for (path, slots) in &self.files {
            if slots[0].is_some() {
                continue;
            }
            let mut current = &mut cache;
            current.contains_intent = true;
            let mut part = path.as_str();
            while let Some((dir, rest)) = part.split_once('/') {
                current = current.children.get_mut(dir).ok_or(Issue::Identity)?;
                current.contains_intent = true;
                part = rest;
            }
        }
        offsets::validate(data, end_of_entries, boundaries, &cache, check)
    }

    pub(in super::super) fn semantic(&self) -> Result<String> {
        hash(&(
            "retained.conflict.stages.v1",
            self.format,
            &self.files,
            &self.flags,
        ))
    }

    pub(in super::super) fn objects(&self) -> BTreeSet<tree::Oid> {
        self.files
            .values()
            .flat_map(|v| v[1..].iter().flatten().map(|slot| slot.1))
            .collect()
    }

    // This returns index positions and identities only. Selection of a
    // particular stage is a separate operation on an original publication.
    pub(in super::super) fn public_sides(&self) -> Result<(&str, [Option<tree::Oid>; 3], u16)> {
        let mut root = self.files.iter().enumerate().filter(|(_, (name, _))| {
            !name.contains('/') && name.to_ascii_lowercase().ends_with(".public.txt")
        });
        let (offset, (name, slots)) = root.next().ok_or(Issue::Unsupported)?;
        if root.next().is_some()
            || !name.ends_with(".public.txt")
            || slots[0].is_some()
            || !crate::orchestration::worktree_mgr::inputs::public::candidate(name)
        {
            return Err(Issue::Unsupported);
        }
        let mut ids = [None; 3];
        let mut selected = BTreeSet::new();
        for (index, item) in slots[1..].iter().enumerate() {
            if let Some((mode, object)) = item {
                if *mode != 0o100644 || !selected.insert(*object) {
                    return Err(Issue::Unsupported);
                }
                ids[index] = Some(*object);
            }
        }
        // A repeated object under another role or path makes the intended
        // label ambiguous. Do not export even one of these occurrences.
        if selected.len() < 2
            || self.files.iter().any(|(other, rows)| {
                other != name && rows.iter().flatten().any(|(_, id)| selected.contains(id))
            })
        {
            return Err(Issue::Conflict);
        }
        Ok((
            name,
            ids,
            u16::try_from(offset + 1).map_err(|_| Issue::Limit)?,
        ))
    }

    pub(in super::super) fn details(&self, disk: &Rows) -> Result<Value> {
        names(disk.keys(), MAX_ENTRIES)?;
        let union: BTreeSet<_> = self.files.keys().chain(disk.keys()).collect();
        names(union.into_iter(), MAX_ENTRIES * 2)?;
        let mut rows = Vec::with_capacity(self.files.len() + disk.len());
        for (name, slots) in &self.files {
            let position = rows.len() + 1;
            let current = disk.get(name);
            let item = if let Some((mode, id)) = slots[0] {
                if self.flags.intent.contains_key(name) {
                    let state = if current.is_some() {
                        "present"
                    } else {
                        "missing"
                    };
                    json!({"position":position,"role":"intent","state":state})
                } else {
                    let role = if self.flags.skipped.contains(name) {
                        "skipped"
                    } else {
                        "ordinary"
                    };
                    json!({"position":position,"role":role,"state":extended::difference(mode,id,current)})
                }
            } else {
                let status = |slot: Option<Item>| match slot {
                    Some((mode, id)) => json!(extended::difference(mode, id, current)),
                    None => json!("absent"),
                };
                json!({"position":position,"role":"unmerged","base":status(slots[1]),
                    "ours":status(slots[2]),"theirs":status(slots[3])})
            };
            rows.push(item);
        }
        for name in disk.keys() {
            if !self.files.contains_key(name) {
                rows.push(json!({"position":rows.len()+1,"role":"disk","state":"diskOnly"}));
            }
        }
        if rows.len() > MAX_ENTRIES * 2 {
            return Err(Issue::Limit);
        }
        Ok(json!(rows))
    }
}

#[cfg(test)]
#[path = "git_retained_conflict_rows_tests.rs"]
mod tests;
