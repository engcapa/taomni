use super::*;

pub(super) fn overlay(head: &mut Snapshot, doc: &Document, rev: Uuid) -> usize {
    let mut count = 0;
    for (id, row) in &mut head.rows {
        if row[LIVE].value == "1" && !doc.contains_key(id) {
            let removed = Cell::edit(rev, "0".into(), row.get(LIVE));
            row.clear();
            row.insert(LIVE.into(), removed);
            count += 1;
        }
    }
    for (id, values) in doc {
        let row = head.rows.entry(id.clone()).or_default();
        let mut changed = false;
        for (field, value) in values {
            if row.get(field).is_none_or(|c| &c.value != value) {
                row.insert(
                    field.clone(),
                    Cell::edit(rev, value.clone(), row.get(field)),
                );
                changed = true;
            }
        }
        if changed {
            row.insert(LIVE.into(), Cell::edit(rev, "1".into(), row.get(LIVE)));
            count += 1;
        }
    }
    count
}

fn combine(
    owner: &dyn Replica,
    heads: &[Snapshot],
    ancestor: Option<&Snapshot>,
    local: &Document,
    review: &mut Review,
    approval: Option<&Approval>,
    held: &mut BTreeSet<String>,
) -> Result<Snapshot> {
    let op = Uuid::now_v7();
    let parents = heads
        .iter()
        .flat_map(|h| h.ids())
        .filter(|id| !id.is_nil())
        .collect();
    let mut out = Snapshot {
        op,
        parents,
        ..Snapshot::default()
    };
    let mut budget = 4_000_000;
    let ids: BTreeSet<_> = heads.iter().flat_map(|h| h.rows.keys()).collect();
    for id in ids {
        let rows: Vec<_> = heads
            .iter()
            .filter_map(|h| h.rows.get(id).map(|row| (h, row)))
            .collect();
        let names: BTreeSet<_> = rows.iter().flat_map(|(_, r)| r.keys()).collect();
        let mut merged = Row::new();
        for name in names {
            // A value is superseded only by a branch that actually observed its
            // revision. Equal simultaneous writes collapse in this merge commit.
            let mut variants = Vec::<(&Cell, &Row)>::new();
            let mut stamps = BTreeSet::new();
            for (_, row) in &rows {
                let Some(cell) = row.get(name) else { continue };
                if rows.iter().any(|(head, other)| {
                    other.get(name).is_some_and(|c| {
                        c.origin() != cell.origin()
                            && (head.parents.contains(&cell.rev)
                                || head.parents.contains(&cell.origin())
                                || c.observed.contains(&cell.origin()))
                    })
                }) {
                    continue;
                }
                stamps.insert(cell.rev);
                if !variants.iter().any(|(v, _)| v.value == cell.value) {
                    variants.push((cell, row));
                }
            }
            let index = if variants.len() > 1 {
                let base = ancestor
                    .filter(|_| name == "body")
                    .and_then(|s| s.rows.get(id))
                    .and_then(|r| r.get(name))
                    .map(|c| &c.value);
                if let Some(original) = base
                    && variants.len() == 2
                    && let Some(value) = body::merge(
                        original,
                        &variants[0].0.value,
                        &variants[1].0.value,
                        &mut budget,
                    )
                {
                    merged.insert(name.clone(), Cell::edit(op, value, None));
                    review.merged_bodies += 1;
                    continue;
                }
                let mut options = vec![];
                let mut sources = vec![];
                let mut label = String::new();
                for (cell, row) in &variants {
                    let (title, value) = owner.describe(id, &fields(row), name, &cell.value)?;
                    if !title.is_empty() {
                        label = title
                    }
                    let from_local = if name == LIVE {
                        local.contains_key(id) == (cell.value == "1")
                    } else {
                        local.get(id).and_then(|f| f.get(name)) == Some(&cell.value)
                    };
                    sources.push((!from_local).then_some(cell.rev));
                    options.push(value);
                }
                let i = review.conflicts.len();
                held.insert(id.clone());
                review.conflicts.push(Conflict {
                    label,
                    base: base.cloned(),
                    field: name.clone(),
                    options,
                    sources,
                });
                match approval {
                    Some(answer) => *answer.choices.get(&i.to_string()).ok_or("CONFLICT")?,
                    None => 0,
                }
            } else {
                0
            };
            let mut cell = variants.get(index).ok_or("CONFLICT")?.0.clone();
            if stamps.len() > 1 || cell.rev.is_nil() {
                cell.rev = op;
            }
            merged.insert(name.clone(), cell);
        }
        if merged[LIVE].value == "0" {
            merged.retain(|field, _| field == LIVE)
        }
        out.rows.insert(id.clone(), merged);
    }
    Ok(out)
}

pub(super) fn plan(
    owner: &dyn Replica,
    db: &Connection,
    key: &Key,
    base: Option<Snapshot>,
    mut incoming: Vec<Snapshot>,
    approval: Option<Approval>,
    advance: Option<String>,
) -> Result<(Outcome, Option<Uuid>)> {
    let mut local = owner.read(db, key)?;
    let result = calculate(
        owner,
        db,
        key,
        base,
        &mut incoming,
        (approval, advance),
        &local,
    );
    for fields in local.values_mut() {
        for value in fields.values_mut() {
            value.zeroize()
        }
    }
    result
}

fn calculate(
    owner: &dyn Replica,
    db: &Connection,
    key: &Key,
    base: Option<Snapshot>,
    incoming: &mut Vec<Snapshot>,
    request: (Option<Approval>, Option<String>),
    local: &Document,
) -> Result<(Outcome, Option<Uuid>)> {
    let excluded = owner.excluded(db)?;
    let basis = Zeroizing::new(
        serde_json::to_vec(&(&base, &incoming, local, excluded)).map_err(|_| "INTEGRITY")?,
    );
    let proof = key.identity(b"review", &basis)?;
    let (approval, advance) = request;
    if approval.as_ref().is_some_and(|a| a.proof != proof)
        || advance.as_ref().is_some_and(|p| p != &proof)
    {
        return Err("STALE_REVIEW".into());
    }
    let mut review = Review {
        proof,
        local: owner.count(local),
        excluded,
        ..Default::default()
    };
    let initial = advance.as_ref().and_then(|_| base.clone());
    let prior = base.as_ref().map(|s| s.op);
    let mut held = BTreeSet::new();
    let previous = if key.kind == Kind::Notes && !incoming.is_empty() {
        base.clone()
    } else {
        None
    };
    let mut own = base.unwrap_or_default();
    review.removals = own
        .rows
        .iter()
        .filter(|(id, row)| row[LIVE].value == "1" && !local.contains_key(*id))
        .count();
    review.uploads = overlay(&mut own, local, Uuid::nil());
    if advance.is_some() {
        held.extend(
            own.rows
                .iter()
                .filter(|(_, r)| r[LIVE].rev.is_nil() && r[LIVE].value == "0")
                .map(|(id, _)| id.clone()),
        );
    }
    if review.uploads > 0 {
        if !own.op.is_nil() {
            own.parents.insert(own.op);
        }
        own.op = Uuid::nil();
    }
    if !own.op.is_nil() || review.uploads > 0 {
        incoming.insert(0, own)
    }
    let dominated: BTreeSet<Uuid> = incoming
        .iter()
        .flat_map(|h| h.parents.iter().copied())
        .collect();
    incoming.retain(|h| !dominated.contains(&h.op));
    if incoming.len() > 32 {
        return Err("LIMIT".into());
    }
    let mut new = incoming.len() != 1 || review.uploads > 0;
    let mut merged = if new {
        let ancestor = body::ancestor(db, key, incoming, previous)?;
        combine(
            owner,
            incoming,
            ancestor.as_ref(),
            local,
            &mut review,
            approval.as_ref(),
            &mut held,
        )?
    } else {
        incoming[0].clone()
    };
    if approval
        .as_ref()
        .is_some_and(|a| a.choices.len() != review.conflicts.len())
    {
        return Err("CONFLICT".into());
    }
    let mut target = merged.visible();
    if let Err(error) = owner.normalize(&mut target) {
        if error != "TAG_CONFLICT" || approval.is_some() {
            return Err(error);
        }
        review.tag_conflict = true;
    }
    if advance.is_some() {
        return partial::advance(
            owner,
            db,
            key,
            initial.ok_or("FIRST_REVIEW")?,
            local,
            target,
            (review, held, incoming),
        );
    }
    let op = merged.op;
    if target != merged.visible() {
        if !new {
            merged.parents.insert(op);
            merged.op = Uuid::now_v7();
            new = true;
        }
        let op = merged.op;
        overlay(&mut merged, &target, op);
    }
    review.checkpoint = Some(merged.op) != prior;
    review.additions = target.keys().filter(|id| !local.contains_key(*id)).count();
    review.updates = target
        .iter()
        .filter(|(id, v)| local.get(*id).is_some_and(|old| old != *v))
        .count();
    review.deletions = local.keys().filter(|id| !target.contains_key(*id)).count();
    let packet = if new { Some(key.pack(&merged)?) } else { None };
    let changed = if approval.is_some() {
        owner.write(db, key, local, &target)?
    } else {
        vec![]
    };
    for fields in target.values_mut() {
        for value in fields.values_mut() {
            value.zeroize()
        }
    }
    let known = merged.ids();
    let mut outcome = Outcome {
        known,
        review: Some(review),
        changed,
        ..Default::default()
    };
    if approval.is_none() {
        return Ok((outcome, None));
    }
    if new {
        outcome.pending = packet;
        Ok((outcome, None))
    } else {
        Ok((outcome, Some(merged.op)))
    }
}

use zeroize::Zeroizing;
