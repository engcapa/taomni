//! Attribute every local claim inside an idle interval. A task revision on
//! initial claim is not an epoch. A resume owns its own admission and pin.
use super::*;
use crate::orchestration::billing_identity::{Identity, reservation_witness};
use serde_json::Value;

const MAX_CLAIMS: usize = 1024;

pub(super) fn verify(
    s: &OrchestrationStore,
    idle: &Login,
    start: i64,
    end: i64,
    after: i64,
    before: i64,
) -> Result<(usize, String)> {
    // Count both sides independently. A deleted event, an extra admission
    // or an unpinned dispatch cannot disappear through an inner join.
    let (pins, created): (i64, i64) = s
        .conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM dispatch_billing_pins
                  WHERE verified_at_ms>=?1 AND verified_at_ms<?2),
                (SELECT COUNT(*) FROM dispatches WHERE created_at>=?1 AND created_at<?2)",
            params![start, end],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| invalid())?;
    let pins = usize::try_from(pins).map_err(|_| invalid())?;
    let created = usize::try_from(created).map_err(|_| invalid())?;
    if pins > MAX_CLAIMS || created > pins {
        return Err(invalid());
    }
    let mut stmt = s
        .conn
        .prepare(
            "SELECT e.seq,e.entity_id,e.run_id,e.event_type,e.revision,e.created_at,
                CASE WHEN length(CAST(e.projection_json AS BLOB))<=4096 THEN e.projection_json END,
                d.task_id,d.attempt_seq,d.created_at,d.epoch,t.run_id,p.epoch,p.verified_at_ms,
                CASE WHEN length(CAST(p.identity_json AS BLOB))<=4096 THEN p.identity_json END,
                NOT EXISTS(SELECT 1 FROM billing_identities b WHERE b.dispatch_id=d.id
                   AND (b.identity_json<>p.identity_json OR b.profile_generation<>?1))
         FROM events e
         LEFT JOIN dispatches d ON d.id=e.entity_id
         LEFT JOIN tasks t ON t.id=d.task_id
         LEFT JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.profile_generation=?1
            AND p.epoch=CASE WHEN e.event_type='dispatch.claimed' THEN 1 ELSE e.revision END
         WHERE e.generation=?1 AND e.event_type IN ('dispatch.claimed','dispatch.resumed')
            AND ((e.seq>?2 AND e.seq<?3) OR (e.created_at>=?4 AND e.created_at<?5))
         ORDER BY e.seq LIMIT ?6",
        )
        .map_err(|_| invalid())?;
    let mut rows = stmt
        .query(params![
            s.generation(),
            after,
            before,
            start,
            end,
            (MAX_CLAIMS + 1) as i64
        ])
        .map_err(|_| invalid())?;
    let mut seen = BTreeSet::new();
    let mut initial = 0;
    let mut bindings = Vec::new();
    while let Some(r) = rows.next().map_err(|_| invalid())? {
        if bindings.len() >= pins {
            return Err(invalid());
        }
        let num = |i: usize| r.get::<_, i64>(i).map_err(|_| invalid());
        let text = |i: usize| r.get::<_, String>(i).map_err(|_| invalid());
        let seq = num(0)?;
        let dispatch = text(1)?;
        let run = text(2)?;
        let kind = text(3)?;
        let revision = num(4)?;
        let at = num(5)?;
        let raw = text(6)?;
        let projection: Value = serde_json::from_str(&raw).map_err(|_| invalid())?;
        let task = text(7)?;
        let epoch = num(12)?;
        if seq <= after
            || seq >= before
            || !(start..end).contains(&at)
            || revision < 1
            || run != text(11)?
            || num(9)? > at
            || num(10)? < epoch
            || num(13)? != at
            || num(15)? != 1
            || !seen.insert((dispatch.clone(), epoch))
            || projection["dispatchId"] != dispatch
            || projection["taskId"] != task
        {
            return Err(invalid());
        }
        if kind == "dispatch.claimed" {
            if epoch != 1
                || num(9)? != at
                || projection["slotHeld"] != true
                || projection["attemptSeq"] != num(8)?
            {
                return Err(invalid());
            }
            initial += 1;
        } else if epoch <= 1 || revision != epoch || projection["epoch"] != epoch {
            return Err(invalid());
        }

        let other: Identity = serde_json::from_str(&text(14)?).map_err(|_| invalid())?;
        if !other.trusted()
            || other.generation < 1
            || instance_key(&other) == instance_key(&idle.identity)
        {
            return Err(invalid());
        }
        let witness = reservation_witness(s, &dispatch, &other, at, &proof_key(&other)?)?
            .ok_or_else(invalid)?;
        // Only the count and a private digest influence the next review.
        // Never put the other login, task or run into the idle account view.
        bindings.push(hash(&json!([
            seq, dispatch, run, kind, revision, at, raw, epoch, witness
        ])));
    }
    if seen.len() != pins || initial != created {
        return Err(invalid());
    }
    Ok((
        pins,
        hash(&json!([
            "taomni.provider.idle-claims.v1",
            after,
            before,
            start,
            end,
            bindings
        ])),
    ))
}
