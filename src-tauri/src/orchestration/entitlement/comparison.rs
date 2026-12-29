//! Compare only the issuer's original base units. The net USD settlement
//! and the subscription coverage have different meanings. Never subtract
//! local rows a second time from the signed remaining balance.
use super::{
    Balance, OrchestrationStore, Result, Statement, accepted_charge, amount, authenticate, invalid,
};
use rusqlite::{Row, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const MAX_TURNS: usize = 256;

// SQL only narrows the candidates. The exact signed cycle and all other
// attribution fields are checked on each row, including partially overlapping
// cycles which must invalidate a result rather than disappear from the sum.
const SOURCE:&str="
    FROM billing_identities a JOIN billing_turn_statements t ON t.dispatch_id=a.dispatch_id
    WHERE a.profile_generation=?1 AND json_extract(a.identity_json,'$.provider')=?2
      AND json_extract(a.identity_json,'$.issuer')=?3 AND json_extract(a.identity_json,'$.account')=?4
      AND NOT EXISTS(SELECT 1 FROM billing_turn_statements newer
        WHERE newer.dispatch_id=t.dispatch_id AND newer.reservation_turn_id=t.reservation_turn_id
          AND newer.revision>t.revision)
      AND json_extract(json_extract(t.envelope,'$.payload'),'$.subscription.planId')=?5
      AND json_extract(json_extract(t.envelope,'$.payload'),'$.cycleStartMs')<?6
      AND json_extract(json_extract(t.envelope,'$.payload'),'$.cycleEndMs')>?7";
const COLUMNS: &str = "t.dispatch_id,t.reservation_turn_id,t.revision,t.envelope,t.received_at_ms";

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
    let i = &b.identity;
    let mut query = s
        .conn
        .prepare(&format!("SELECT {COLUMNS} {SOURCE} LIMIT ?8"))
        .map_err(|_| invalid())?;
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
    let mut total = Aggregate::default();
    while let Some(row) = candidates.next().map_err(|_| invalid())? {
        if total.len() == MAX_TURNS {
            return Ok(json!({"status":"tooMany"}));
        }
        let candidate = Candidate::read(row).map_err(|_| invalid())?;
        let statement = candidate.verify()?;
        total.add(s, b, candidate, statement)?;
    }
    Ok(total.finish(b)?.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Window {
    pub turns: usize,
    newest: i64,
}

pub(super) fn window(s: &OrchestrationStore, b: &Balance) -> Result<Window> {
    let i = &b.identity;
    let (count, newest) = s
        .conn
        .query_row(
            &format!("SELECT COUNT(*),COALESCE(MAX(t.rowid),0) {SOURCE}"),
            params![
                s.generation(),
                i.provider,
                i.issuer,
                i.account,
                b.plan_id,
                b.cycle_end_ms,
                b.cycle_start_ms
            ],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .map_err(|_| invalid())?;
    Ok(Window {
        turns: usize::try_from(count).map_err(|_| invalid())?,
        newest,
    })
}

pub(super) struct Candidate {
    dispatch: String,
    turn: String,
    revision: i64,
    raw: String,
    received: i64,
}

impl Candidate {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            dispatch: row.get(0)?,
            turn: row.get(1)?,
            revision: row.get(2)?,
            raw: row.get(3)?,
            received: row.get(4)?,
        })
    }
    pub fn verify(&self) -> Result<Statement> {
        authenticate(&self.raw)
    }
}

#[derive(Default)]
pub(super) struct Aggregate {
    receipts: BTreeSet<[u8; 32]>,
    after: Option<(String, String)>,
    covered: u128,
    newer: usize,
    held: usize,
    evidence: Sha256,
}

impl Aggregate {
    pub fn len(&self) -> usize {
        self.receipts.len()
    }

    pub fn page(
        &self,
        s: &OrchestrationStore,
        b: &Balance,
        limit: usize,
    ) -> Result<Vec<Candidate>> {
        let i = &b.identity;
        let mut query = s
            .conn
            .prepare(&format!(
                "SELECT {COLUMNS} {SOURCE}
             AND (?8 IS NULL OR (t.dispatch_id,t.reservation_turn_id)>(?8,?9))
             ORDER BY t.dispatch_id,t.reservation_turn_id LIMIT ?10"
            ))
            .map_err(|_| invalid())?;
        query
            .query_map(
                params![
                    s.generation(),
                    i.provider,
                    i.issuer,
                    i.account,
                    b.plan_id,
                    b.cycle_end_ms,
                    b.cycle_start_ms,
                    self.after.as_ref().map(|p| p.0.as_str()),
                    self.after.as_ref().map(|p| p.1.as_str()),
                    i64::try_from(limit).map_err(|_| invalid())?
                ],
                Candidate::read,
            )
            .map_err(|_| invalid())?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|_| invalid())
    }

    pub fn add(
        &mut self,
        s: &OrchestrationStore,
        b: &Balance,
        row: Candidate,
        bill: Statement,
    ) -> Result<()> {
        let (_, net) = bill.validate(s, row.received)?;
        let credit = bill.subscription.as_ref().ok_or_else(invalid)?;
        if bill.profile_generation != s.generation()
            || bill.dispatch_id != row.dispatch
            || bill.reservation_turn_id != row.turn
            || bill.revision != row.revision
            || bill.identity.issuer != b.identity.issuer
            || bill.identity.provider != b.identity.provider
            || bill.identity.account != b.identity.account
            || bill.cycle_start_ms != b.cycle_start_ms
            || bill.cycle_end_ms != b.cycle_end_ms
            || bill.currency != b.currency
            || credit.plan_id != b.plan_id
            || !self
                .receipts
                .insert(Sha256::digest(&bill.receipt_id).into())
            || !accepted_charge(s, &bill, net)?
        {
            return Err(invalid());
        }
        let settled:bool=s.conn.query_row(
            "SELECT COUNT(*)>0 AND COUNT(*)=SUM(CASE WHEN state='settled' AND settled_nano=?3 THEN 1 ELSE 0 END)
             FROM budget_reservations WHERE dispatch_id=?1 AND turn_id=?2",
            params![bill.dispatch_id,bill.reservation_turn_id,net.to_string()],
            |r|r.get(0),
        ).map_err(|_|invalid())?;
        self.held += usize::from(!settled);
        self.newer += usize::from(bill.issued_at_ms > b.observed_at_ms);
        self.covered = self
            .covered
            .checked_add(amount(&credit.covered_nano)?)
            .ok_or_else(invalid)?;
        self.evidence.update(Sha256::digest(row.raw.as_bytes()));
        self.evidence.update(row.received.to_be_bytes());
        self.evidence.update([u8::from(settled)]);
        self.after = Some((row.dispatch, row.turn));
        Ok(())
    }

    pub fn finish(self, b: &Balance) -> Result<(Value, [u8; 32])> {
        let detail = json!({"status":"verified","coveredNano":self.covered.to_string(),"turns":self.len(),
            "newer":self.newer,"held":self.held,"aboveReported":self.covered>amount(&b.used_nano)?});
        Ok((detail, self.evidence.finalize().into()))
    }
}
