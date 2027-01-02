//! Never put an unreviewed remote head in a new packet's ancestry. A partial
//! commit forks the last confirmed checkpoint. Both copies of every disputed
//! row stay intact, and its unsent local edit remains a delta on the next pass.
use super::*;

pub(super) fn advance(
    owner: &dyn Replica,
    db: &Connection,
    key: &Key,
    mut base: Snapshot,
    local: &Document,
    mut target: Document,
    (mut review, mut held, heads): (Review, BTreeSet<String>, &[Snapshot]),
) -> Result<(Outcome, Option<Uuid>)> {
    let mut approved = base.visible();
    // This includes received tombstones and cascaded removals of tag links.
    held.extend(local.keys().filter(|id| !target.contains_key(*id)).cloned());
    held.extend(
        approved
            .keys()
            .filter(|id| !target.contains_key(*id))
            .cloned(),
    );
    if key.kind == Kind::Notes {
        let tags_blocked = review.tag_conflict || held.iter().any(|id| id.starts_with("t:"));
        for id in local.keys().chain(target.keys()).chain(approved.keys()) {
            if tags_blocked && id.starts_with("t:") {
                held.insert(id.clone());
            }
            if let Some((note, _)) = id.strip_prefix("l:").and_then(|v| v.split_once(':'))
                && (tags_blocked || held.contains(&format!("n:{note}")))
            {
                held.insert(id.clone());
            }
        }
    }
    if held.is_empty() {
        return Err("STALE_REVIEW".into());
    }
    review.deferred = held.len();
    // No background delete, including when the local side was already removed.
    for (id, fields) in &target {
        if !held.contains(id) {
            approved.insert(id.clone(), fields.clone());
        }
    }
    for id in held {
        match local.get(&id) {
            Some(row) => {
                target.insert(id, row.clone());
            }
            None => {
                target.remove(&id);
            }
        }
    }
    let mut normalized = target.clone();
    owner.normalize(&mut normalized)?;
    if normalized != target {
        return Err("TAG_CONFLICT".into());
    }
    let op = Uuid::now_v7();
    let mut result = Outcome {
        review: Some(review),
        ..Default::default()
    };
    let previous = base.op;
    let mut existing = Some(previous);
    if merge::overlay(&mut base, &approved, op) != 0 {
        base.parents.insert(previous);
        base.op = op;
        track_sources(&mut base, heads);
        result.pending = Some(key.pack(&base)?);
        existing = None;
    }
    if *local != target {
        result.changed = owner.write(db, key, local, &target)?;
    }
    result.known = base.ids();
    for doc in [&mut target, &mut approved, &mut normalized] {
        for row in doc.values_mut() {
            for value in row.values_mut() {
                value.zeroize();
            }
        }
    }
    Ok((result, existing))
}

impl Cell {
    pub(super) fn origin(&self) -> Uuid {
        self.source.unwrap_or(self.rev)
    }

    pub(super) fn edit(rev: Uuid, value: String, old: Option<&Cell>) -> Self {
        let mut observed = BTreeSet::new();
        if let Some(old) = old {
            observed.extend(old.observed.iter().copied());
            observed.extend(old.source);
        }
        Self {
            rev,
            value,
            source: None,
            observed,
        }
    }
}

// When B relays a safe field from A during a conflict, it is still A's
// edit. A's next version supersedes that copy. Conversely a new edit made
// by B after reading A must supersede A only for the field it actually saw.
fn track_sources(partial: &mut Snapshot, heads: &[Snapshot]) {
    for (id, row) in &mut partial.rows {
        for (name, cell) in row {
            if cell.rev != partial.op {
                continue;
            }
            let mut matching = BTreeSet::new();
            for head in heads {
                let Some(from) = head.rows.get(id).and_then(|r| r.get(name)) else {
                    continue;
                };
                if from.rev.is_nil() || partial.parents.contains(&from.rev) {
                    continue;
                }
                cell.observed.insert(from.origin());
                cell.observed.extend(from.observed.iter().copied());
                if cell.value == from.value {
                    matching.insert(from.origin());
                }
            }
            // Multiple independent equal writes are a merge, not a copy.
            if matching.len() == 1 {
                cell.source = matching.first().copied();
            }
            cell.observed.remove(&cell.origin());
            cell.observed.retain(|op| !partial.parents.contains(op));
        }
    }
}
