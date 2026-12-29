//! Compare only the issuer's original base units. The net USD settlement
//! and the subscription coverage have different meanings. Never subtract
//! local rows a second time from the signed remaining balance.
use super::super::Statement;
use super::{Balance, OrchestrationStore, Result, amount, authenticate, invalid};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const MAX_TURNS: usize = 256;

pub(super) fn current(s: &OrchestrationStore, b: &Balance) -> Result<(Value, i64)> {
    // A new correction must invalidate a pending decision even when every
    // displayed total is unchanged. Statements are append-only.
    let watermark = s
        .conn
        .query_row(
            "SELECT COALESCE(MAX(rowid),0) FROM billing_turn_statements",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(|_| invalid())?;
    let view = verified(s, b).unwrap_or_else(|_| json!({"status":"unverified"}));
    Ok((view, watermark))
}

fn verified(s: &OrchestrationStore, b: &Balance) -> Result<Value> {
    // SQL only narrows the candidates. Reverify the signed payload, native
    // session, identity, revision, cycle and budget settlement for every row.
    let i = &b.identity;
    let mut query=s.conn.prepare(
        "SELECT t.dispatch_id,t.reservation_turn_id,t.revision,t.envelope,t.received_at_ms
         FROM billing_identities a JOIN billing_turn_statements t ON t.dispatch_id=a.dispatch_id
         WHERE a.profile_generation=?1 AND json_extract(a.identity_json,'$.provider')=?2
           AND json_extract(a.identity_json,'$.issuer')=?3 AND json_extract(a.identity_json,'$.account')=?4
           AND NOT EXISTS (SELECT 1 FROM billing_turn_statements newer
              WHERE newer.dispatch_id=t.dispatch_id AND newer.reservation_turn_id=t.reservation_turn_id
                AND newer.revision>t.revision)
           AND json_extract(json_extract(t.envelope,'$.payload'),'$.subscription.planId')=?5
           AND json_extract(json_extract(t.envelope,'$.payload'),'$.cycleStartMs')<?6
           AND json_extract(json_extract(t.envelope,'$.payload'),'$.cycleEndMs')>?7
         LIMIT ?8"
    ).map_err(|_|invalid())?;
    let mut candidates = query
        .query(params![
            s.generation(),
            i.provider,
            i.issuer,
            i.account,
            b.plan_id,
            b.cycle_end_ms,
            b.cycle_start_ms,
            (MAX_TURNS + 1) as i64
        ])
        .map_err(|_| invalid())?;
    let mut receipts = BTreeSet::new();
    let (mut covered, mut newer, mut held) = (0_u128, 0_usize, 0_usize);
    while let Some(row) = candidates.next().map_err(|_| invalid())? {
        if receipts.len() == MAX_TURNS {
            return Ok(json!({"status":"tooMany"}));
        }
        let raw: String = row.get(3).map_err(|_| invalid())?;
        let bill: Statement = authenticate(&raw)?;
        let (_, net) = bill.validate(s, row.get(4).map_err(|_| invalid())?)?;
        let credit = bill.subscription.as_ref().ok_or_else(invalid)?;
        if bill.profile_generation != s.generation()
            || bill.dispatch_id != row.get::<_, String>(0).map_err(|_| invalid())?
            || bill.reservation_turn_id != row.get::<_, String>(1).map_err(|_| invalid())?
            || bill.revision != row.get::<_, i64>(2).map_err(|_| invalid())?
            || bill.identity.issuer != i.issuer
            || bill.identity.provider != i.provider
            || bill.identity.account != i.account
            || bill.cycle_start_ms != b.cycle_start_ms
            || bill.cycle_end_ms != b.cycle_end_ms
            || bill.currency != b.currency
            || credit.plan_id != b.plan_id
            || !receipts.insert(bill.receipt_id.clone())
            || !s.current_bill_matches(&bill.dispatch_id, &bill.reservation_turn_id, net, 0)?
        {
            return Err(invalid());
        }
        let settled:bool=s.conn.query_row(
            "SELECT COUNT(*)>0 AND COUNT(*)=SUM(CASE WHEN state='settled' AND settled_nano=?3 THEN 1 ELSE 0 END)
             FROM budget_reservations WHERE dispatch_id=?1 AND turn_id=?2",
            params![bill.dispatch_id,bill.reservation_turn_id,net.to_string()],
            |r|r.get(0)
        ).map_err(|_|invalid())?;
        held += usize::from(!settled);
        newer += usize::from(bill.issued_at_ms > b.observed_at_ms);
        covered = covered
            .checked_add(amount(&credit.covered_nano)?)
            .ok_or_else(invalid)?;
    }
    Ok(
        json!({"status":"verified","coveredNano":covered.to_string(),
        "turns":receipts.len(),"newer":newer,"held":held,"aboveReported":covered>amount(&b.used_nano)?}),
    )
}
