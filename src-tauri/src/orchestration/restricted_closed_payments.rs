//! Reconciliation of historical, not current, personal balances.
use super::*;
impl Member {
    // Replay the exact closed payment rows without mistaking later periods
    // for activity before approval. This does not authorize a new claim.
    pub(in crate::orchestration::budget_cycles::restricted) fn recheck_historical_opening(
        &self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
    ) -> Result<Option<(u128, usize)>> {
        let Some(opening) = &self.opening else {
            return Ok(None);
        };
        let closing = opening.settlement_close(closing)?;
        let (used, turns) = opening.totals()?;
        let limit = amount(&self.limit)?;
        if used > limit || !opening.exact(&self.paid(s, account, run_scope, closing, None)?) {
            return Err(reset_required());
        }
        // Re-read both ledger rows for each prior closing, including on
        // later dispatch. An unchanged grand total alone cannot authorize it.
        for entry in &opening.earlier {
            if entry.closing >= closing {
                return Err(reset_required());
            }
            let old = self.paid(s, account, run_scope, entry.closing, None)?;
            if old.turns != entry.turns
                || old.settled != entry.settled
                || old.digest != entry.digest
            {
                return Err(reset_required());
            }
        }
        Ok(Some((used, turns)))
    }

    // Every historical personal row must belong to its matching run turn.
    // A later paired payment can exist now; it was not part of the approved
    // opening. An orphan or a newly backdated earlier charge is a conflict.
    pub(in crate::orchestration::budget_cycles::restricted) fn check_charge_history(
        &self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
    ) -> Result<()> {
        let history = self.recheck_historical_opening(s, account, run_scope, closing)?;
        let expected = history.map_or(0, |(_, turns)| turns);
        let (all,paired,older):(i64,i64,i64)=s.conn.query_row(
            "SELECT count(*),count(CASE WHEN r.reset_at_ms>0 AND p.reset_at_ms=?4 AND p.limit_nano=?5
                 AND r.reserved_nano=p.reserved_nano AND r.settled_nano IS p.settled_nano
                 AND r.state=p.state AND r.state IN ('reserved','unknown','released','settled')
                 AND (r.reset_at_ms>?3 OR r.state='settled') THEN 1 END),
                 count(CASE WHEN r.reset_at_ms<=?3 THEN 1 END)
             FROM (SELECT dispatch_id,turn_id,reset_at_ms,limit_nano,state,reserved_nano,settled_nano
                   FROM budget_reservations WHERE scope_key=?1
                     AND NOT(dispatch_id='__policy__' AND turn_id='__policy__') LIMIT 1025) p
             LEFT JOIN budget_reservations r ON r.scope_key=?2 AND r.dispatch_id=p.dispatch_id AND r.turn_id=p.turn_id",
            params![account,run_scope,closing,self.end,self.limit],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).map_err(|_|reset_required())?;
        if all > MAX_TURNS as i64 || paired != all || older != expected as i64 {
            return Err(reset_required());
        }
        Ok(())
    }
}
