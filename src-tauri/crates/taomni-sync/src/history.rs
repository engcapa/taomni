//! Restore is a new revision on the current verified head. The old snapshot
//! stays immutable. The renderer receives counts and a one-state proof only.
use super::*;
use zeroize::Zeroizing;

pub(super) fn restore(
    owner: &dyn Replica,
    db: &Connection,
    key: &Key,
    mut base: Snapshot,
    listed: &BTreeSet<Uuid>,
    packet: Packet,
    approval: Option<String>,
) -> Result<(Outcome, Option<Uuid>)> {
    if !listed.contains(&packet.op) || base.ids() != *listed {
        return Err("SYNC_FIRST".into());
    }
    let old = key.unpack(&packet)?;
    if !old.parents.is_subset(listed) {
        return Err("HISTORY_MISSING".into());
    }
    let mut local = owner.read(db, key)?;
    let mut target = old.visible();
    let result = (|| {
        if local != base.visible() {
            return Err("SYNC_FIRST".into());
        }
        owner.normalize(&mut target)?;
        let excluded = owner.excluded(db)?;
        let basis = Zeroizing::new(
            serde_json::to_vec(&(&base, &old, &local, excluded)).map_err(|_| "INTEGRITY")?,
        );
        let proof = key.identity(b"restore-v1", &basis)?;
        if approval.as_ref().is_some_and(|p| *p != proof) {
            return Err("STALE_REVIEW".into());
        }
        let mut review = Review {
            proof,
            local: owner.count(&local),
            snapshot_count: Some(owner.count(&target)),
            excluded,
            additions: target.keys().filter(|k| !local.contains_key(*k)).count(),
            updates: target
                .iter()
                .filter(|(k, v)| local.get(*k).is_some_and(|a| a != *v))
                .count(),
            deletions: local.keys().filter(|k| !target.contains_key(*k)).count(),
            ..Default::default()
        };
        let op = Uuid::now_v7();
        review.uploads = merge::overlay(&mut base, &target, op);
        let commit = approval.is_some() && review.uploads > 0;
        let mut out = Outcome {
            review: Some(review),
            known: listed.clone(),
            ..Default::default()
        };
        if !commit {
            return Ok((out, Some(base.op)));
        }
        base.parents.insert(base.op);
        base.op = op;
        out.pending = Some(key.pack(&base)?);
        out.known.insert(op);
        out.changed = owner.write(db, key, &local, &target)?;
        Ok((out, None))
    })();
    for doc in [&mut local, &mut target] {
        for row in doc.values_mut() {
            for value in row.values_mut() {
                value.zeroize();
            }
        }
    }
    result
}
