//! A new decision can continue the sole original payer after each
//! restricted period closes. The prior approval is a constraint, never
//! authorization to write, replenish the account or choose another login.
use super::{Funding, Member, OrchestrationStore, Result, latest, reset_required};
use rusqlite::params;

impl Member {
    pub(in crate::orchestration) fn predecessor(
        s: &OrchestrationStore,
        scope: &str,
        closing: i64,
        predecessor: &str,
        now: i64,
    ) -> Result<(Self, i64)> {
        let old = latest(s, scope)?.ok_or_else(reset_required)?;
        if old.previous > old.at || old.at >= closing || old.next != closing || closing > now {
            return Err(reset_required());
        }
        let grant: Funding = serde_json::from_str(&old.raw).map_err(|_| reset_required())?;
        let [member] = grant.members.as_slice() else {
            return Err(reset_required());
        };
        if grant.review != predecessor || member.end <= now {
            return Err(reset_required());
        }
        let limit: String = s
            .conn
            .query_row(
                "SELECT limit_nano FROM budget_reservations WHERE scope_key=?1 AND state='policy'
             AND dispatch_id='__policy__' AND turn_id='__policy__' AND reset_at_ms=?2",
                params![scope, closing],
                |row| row.get(0),
            )
            .map_err(|_| reset_required())?;
        // Validate the recorded decision at its actual approval time.
        // Requiring the current clock here would reject every expired grant.
        if grant.validate(
            s,
            scope,
            old.previous,
            closing,
            limit.parse().map_err(|_| reset_required())?,
            old.at,
            None,
        )? != old.raw
        {
            return Err(reset_required());
        }
        grant.verify(s, old.at)?;
        Ok((member.clone(), old.previous))
    }

    pub(in crate::orchestration) fn verify_predecessor(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        account: &str,
        closing: i64,
        predecessor: &str,
        now: i64,
    ) -> Result<()> {
        let (prior, period) = Self::predecessor(s, scope, closing, predecessor, now)?;
        self.follows(&prior, period)?;
        prior.same(s, account)?;
        self.recheck_opening(s, account, scope, closing, true)
    }
}
