//! Comparison accepts raw names, including newlines or non-UTF-8 bytes.
//! The separate text inspection imposes stricter constraints on every path.
use super::{Result, changed};
use serde::Serialize;
use std::collections::BTreeSet;

const MAX_FILES: usize = 4096;
pub(super) const MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Changes {
    added: usize,
    deleted: usize,
    modified: usize,
    mode_only: usize,
    type_changed: usize,
    special: usize,
}

fn object(mode: &str, oid: &str, width: usize) -> bool {
    if oid.len() != width
        || !oid
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return false;
    }
    let empty = oid.bytes().all(|b| b == b'0');
    match mode {
        "000000" => empty,
        "100644" | "100755" | "120000" | "160000" => !empty,
        _ => false,
    }
}

#[cfg(test)]
fn parse(raw: &[u8], width: usize) -> Result<Changes> {
    inspect(raw, width).map(|(changes, _)| changes)
}

pub(super) fn inspect(raw: &[u8], width: usize) -> Result<(Changes, BTreeSet<&[u8]>)> {
    walk(raw, width, |_| Ok(()))
}

pub(super) struct Change<'a> {
    pub path: &'a [u8],
    pub old: Option<(&'a str, &'a str)>,
    pub new: Option<(&'a str, &'a str)>,
}

pub(super) fn walk<'a>(
    raw: &'a [u8],
    width: usize,
    mut record: impl FnMut(Change<'a>) -> Result<()>,
) -> Result<(Changes, BTreeSet<&'a [u8]>)> {
    if !matches!(width, 40 | 64) || raw.len() > MAX_BYTES {
        return Err(changed());
    }
    let mut result = Changes::default();
    let mut names = BTreeSet::new();
    if raw.is_empty() {
        return Ok((result, names));
    }
    let mut fields = raw
        .strip_suffix(&[0])
        .ok_or_else(changed)?
        .split(|b| *b == 0);
    while let Some(header) = fields.next() {
        let path = fields.next().ok_or_else(changed)?;
        if names.len() >= MAX_FILES
            || path.len() > 4096
            || path
                .split(|b| *b == b'/')
                .any(|part| matches!(part, b"" | b"." | b".."))
            || !names.insert(path)
        {
            return Err(changed());
        }
        let line = std::str::from_utf8(header)
            .map_err(|_| changed())?
            .strip_prefix(':')
            .ok_or_else(changed)?;
        let mut columns = line.split(' ');
        let [
            Some(before),
            Some(after),
            Some(old),
            Some(new),
            Some(kind),
            None,
        ] = std::array::from_fn(|_| columns.next())
        else {
            return Err(changed());
        };
        if !object(before, old, width) || !object(after, new, width) {
            return Err(changed());
        }
        let present = before != "000000" && after != "000000";
        let same_type = before[..3] == after[..3];
        match kind {
            "A" if before == "000000" && after != before => result.added += 1,
            "D" if after == "000000" && before != after => result.deleted += 1,
            "M" if present && same_type && old != new => result.modified += 1,
            "M" if present && same_type && old == new && before != after => result.mode_only += 1,
            "T" if present && !same_type => result.type_changed += 1,
            _ => return Err(changed()),
        }
        if [before, after]
            .iter()
            .any(|m| matches!(*m, "120000" | "160000"))
        {
            result.special += 1;
        }
        record(Change {
            path,
            old: (before != "000000").then_some((before, old)),
            new: (after != "000000").then_some((after, new)),
        })?;
    }
    Ok((result, names))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(before: &str, after: &str, old: char, new: char, kind: &str, name: &str) -> String {
        format!(
            ":{before} {after} {} {} {kind}\0{name}\0",
            old.to_string().repeat(40),
            new.to_string().repeat(40)
        )
    }

    #[test]
    fn r2782_counts_immutable_changes_without_projecting_a_single_filename() {
        let raw = [
            row("000000", "100644", '0', '1', "A", "private\nname"),
            row("120000", "000000", 'a', '0', "D", "link"),
            row("100644", "100755", 'a', 'b', "M", "changed"),
            row("100644", "100755", 'a', 'a', "M", "mode"),
            row("100644", "160000", 'a', 'b', "T", "module"),
        ]
        .concat();
        let counts = parse(raw.as_bytes(), 40).unwrap();
        assert_eq!(
            counts,
            Changes {
                added: 1,
                deleted: 1,
                modified: 1,
                mode_only: 1,
                type_changed: 1,
                special: 2
            }
        );
        assert_eq!(
            serde_json::to_value(counts).unwrap(),
            serde_json::json!({
                "added":1,"deleted":1,"modified":1,"modeOnly":1,"typeChanged":1,"special":2
            })
        );
        assert_eq!(parse(&[], 64).unwrap(), Changes::default());
        let mut bytes =
            format!(":100644 100644 {} {} M\0", "a".repeat(64), "b".repeat(64)).into_bytes();
        bytes.extend([0xff, 0]);
        assert_eq!(parse(&bytes, 64).unwrap().modified, 1);
        assert!(parse(&bytes, 40).is_err());
    }

    #[test]
    fn r2783_never_count_a_truncated_ambiguous_or_oversized_diff() {
        let valid = row("000000", "100644", '0', '1', "A", "entry");
        for raw in [
            valid.trim_end_matches('\0').to_owned(),
            valid.repeat(2),
            format!("{valid}\0"),
            row("000000", "100644", '1', 'a', "A", "wrong"),
            row("000000", "100644", '0', 'a', "D", "wrong"),
            row("100644", "100644", 'a', 'a', "M", "same"),
            row("100644", "120000", 'a', 'b', "M", "link"),
            row("100644", "100644", 'a', 'b', "R100", "old"),
            row("100644", "100644", 'a', 'b', "T", "same"),
            row("100644", "100644", 'a', 'b', "M", "../hidden"),
        ] {
            assert!(parse(raw.as_bytes(), 40).is_err());
        }
        assert!(parse(&vec![1; MAX_BYTES + 1], 40).is_err());
        let mut page = String::new();
        for i in 0..MAX_FILES {
            page.push_str(&row("000000", "100644", '0', 'a', "A", &i.to_string()));
        }
        assert_eq!(parse(page.as_bytes(), 40).unwrap().added, MAX_FILES);
        page.push_str(&valid);
        assert!(parse(page.as_bytes(), 40).is_err());
    }
}
