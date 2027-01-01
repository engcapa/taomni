//! Conservative three-way merge of Notes bodies. A missing/ambiguous common
//! ancestor or an over-budget diff always falls back to explicit review.
use super::*;
use rusqlite::params;

pub(super) fn remember(db: &Connection, space: &str) -> Result<()> {
    // Keep only previously committed ciphertext, never plaintext or OTP data.
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_note_bases_v1(
        space TEXT NOT NULL, op TEXT NOT NULL, data TEXT NOT NULL, UNIQUE(space,op))",
    )
    .map_err(|_| "LOCAL_IO")?;
    db.execute(
        "INSERT OR IGNORE INTO sync_note_bases_v1(space,op,data)
        SELECT space,op,data FROM sync_heads_v1 WHERE space=? AND current=1 AND pending=0",
        [space],
    )
    .map_err(|_| "LOCAL_IO")?;
    db.execute(
        "DELETE FROM sync_note_bases_v1 WHERE space=? AND rowid NOT IN (
        SELECT rowid FROM (SELECT rowid, sum(length(data)) OVER (ORDER BY rowid DESC) bytes
        FROM sync_note_bases_v1 WHERE space=?) WHERE bytes<=33554432 ORDER BY rowid DESC LIMIT 8)",
        params![space, space],
    )
    .map_err(|_| "LOCAL_IO")?;
    Ok(())
}

pub(super) fn ancestor(
    db: &Connection,
    key: &Key,
    heads: &[Snapshot],
    base: Option<Snapshot>,
) -> Result<Option<Snapshot>> {
    let [left, right] = heads else {
        return Ok(None);
    };
    if key.kind != Kind::Notes {
        return Ok(None);
    }
    let common: BTreeSet<_> = left.parents.intersection(&right.parents).copied().collect();
    if common.is_empty() {
        return Ok(None);
    }
    if let Some(base) = base
        && base.ids() == common
    {
        return Ok(Some(base));
    }
    // Old installations may not have a cache yet. Multiple incomparable
    // ancestors must never be resolved by date, UUID or arrival order.
    if !db
        .table_exists(None, "sync_note_bases_v1")
        .map_err(|_| "LOCAL_IO")?
    {
        return Ok(None);
    }
    let mut stmt = db
        .prepare("SELECT op,data FROM sync_note_bases_v1 WHERE space=? ORDER BY rowid DESC")
        .map_err(|_| "LOCAL_IO")?;
    let mut rows = stmt.query([key.id.to_string()]).map_err(|_| "LOCAL_IO")?;
    while let Some(row) = rows.next().map_err(|_| "LOCAL_IO")? {
        let op = row
            .get::<_, String>(0)
            .map_err(|_| "LOCAL_IO")?
            .parse::<Uuid>()
            .map_err(|_| "INTEGRITY")?;
        if common.contains(&op) {
            let packet = Packet {
                op,
                data: row.get(1).map_err(|_| "LOCAL_IO")?,
            };
            let snap = key.unpack(&packet)?;
            if snap.ids() == common {
                return Ok(Some(snap));
            }
        }
    }
    Ok(None)
}

#[derive(PartialEq, Eq)]
struct Edit<'a> {
    start: usize,
    end: usize,
    new: &'a [&'a str],
}

// LCS with a shared per-plan work limit. Preserve CRLF and trailing newlines.
fn edits<'a>(a: &[&str], b: &'a [&str], budget: &mut usize) -> Option<Vec<Edit<'a>>> {
    let width = b.len() + 1;
    let cells = (a.len() + 1).checked_mul(width)?;
    *budget = budget.checked_sub(cells)?;
    let mut lengths = vec![0u32; cells];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let k = i * width + j;
            lengths[k] = if a[i] == b[j] {
                1 + lengths[k + width + 1]
            } else {
                lengths[k + 1].max(lengths[k + width])
            };
        }
    }
    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (start, offset) = (i, j);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                break;
            }
            let k = i * width + j;
            if j == b.len() || (i < a.len() && lengths[k + width] >= lengths[k + 1]) {
                i += 1
            } else {
                j += 1
            }
        }
        changes.push(Edit {
            start,
            end: i,
            new: &b[offset..j],
        });
    }
    Some(changes)
}

pub(super) fn merge(base: &str, left: &str, right: &str, budget: &mut usize) -> Option<String> {
    if [base, left, right]
        .iter()
        .any(|s| s.len() > 256 * 1024 || s.lines().count() > 4096)
    {
        return None;
    }
    let [original, a, b] = [base, left, right].map(|s| s.split_inclusive('\n').collect::<Vec<_>>());
    let mut changes = edits(&original, &a, budget)?;
    changes.extend(edits(&original, &b, budget)?);
    changes.sort_by_key(|e| (e.start, e.end));
    changes.dedup();
    let mut pos = 0;
    let mut text = String::new();
    let mut last = None;
    for edit in changes {
        if pos > edit.start || last == Some(edit.start) {
            return None;
        }
        text.extend(original[pos..edit.start].iter().copied());
        text.extend(edit.new.iter().copied());
        pos = edit.end;
        last = Some(edit.start);
    }
    text.extend(original[pos..].iter().copied());
    Some(text)
}

#[test]
fn conservative_hunks_keep_line_endings_and_bound_cost() {
    assert_eq!(
        merge("a\r\nb\r\nc", "甲\r\nb\r\nc", "a\r\nb\r\n乙", &mut 99).unwrap(),
        "甲\r\nb\r\n乙"
    );
    assert_eq!(
        merge("a\nb\nc\n", "a\nc\n", "a\nb\nc\nd\n", &mut 99).unwrap(),
        "a\nc\nd\n"
    );
    assert!(merge("x", "1\nx", "2\nx", &mut 99).is_none());
    assert!(merge("x", "a", "b", &mut 99).is_none());
    assert!(merge("a\nb", "A\nb", "a\nB", &mut 1).is_none());
}
