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
}
