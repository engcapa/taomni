//! One partly spent, still-current personal limit. Its aggregate alone
//! never authorizes a new cycle. The paired settlement set must match the
//! exact signed turns, including immutable conversion and subscription use.
//! Only a digest, amount and count become part of the durable restriction.
use super::{Member, OrchestrationStore, Result, hash, reset_required};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

type Paid = BTreeMap<(String, String), u128>;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Opening {
    settled: String,
    turns: usize,
    digest: String,
}

pub(super) fn present<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Opening>, D::Error> {
    Opening::deserialize(d).map(Some)
}

fn amount(text: &str) -> Result<u128> {
    let value = text.parse::<u128>().map_err(|_| reset_required())?;
    if value.to_string() != text {
        return Err(reset_required());
    }
    Ok(value)
}

impl Member {
    /// Check only entries charged to the original closing run period.
    /// Future reservations on the same account can add rows, but can
    /// never change or erase an entry that financed this approval.
    fn paid(
        &self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
        original: Option<(&Paid, i64, i64)>,
    ) -> Result<Opening> {
        if self.scope != hash(account) || self.end <= closing || !run_scope.starts_with("run:") {
            return Err(reset_required());
        }
        let mut query = s
            .conn
            .prepare(
                "SELECT b.dispatch_id,b.turn_id,b.settled_nano,b.reserved_nano,b.updated_at_ms,
                    r.updated_at_ms,b.state='settled' AND r.state=b.state
                     AND r.settled_nano IS b.settled_nano AND r.reserved_nano=b.reserved_nano
                     AND b.limit_nano=?4 AND b.reset_at_ms=?5
             FROM budget_reservations b JOIN budget_reservations r
               ON b.dispatch_id=r.dispatch_id AND b.turn_id=r.turn_id
             WHERE b.scope_key=?1 AND r.scope_key=?2 AND r.reset_at_ms=?3
               AND b.dispatch_id!='__policy__'
             ORDER BY b.dispatch_id,b.turn_id LIMIT 1025",
            )
            .map_err(|_| reset_required())?;
        let mut rows = query
            .query(params![account, run_scope, closing, self.limit, self.end])
            .map_err(|_| reset_required())?;
        let mut digest = Sha256::new();
        digest.update(b"taomni.restricted.opening.v1");
        let mut total = 0u128;
        let mut turns = 0;
        while let Some(r) = rows.next().map_err(|_| reset_required())? {
            let dispatch: String = r.get(0).map_err(|_| reset_required())?;
            let turn: String = r.get(1).map_err(|_| reset_required())?;
            let spent: String = r.get(2).map_err(|_| reset_required())?;
            let reserved: String = r.get(3).map_err(|_| reset_required())?;
            let at: i64 = r.get(4).map_err(|_| reset_required())?;
            let posted: i64 = r.get(5).map_err(|_| reset_required())?;
            let paired: bool = r.get(6).map_err(|_| reset_required())?;
            let charge = amount(&spent)?;
            if turns >= 1024
                || !paired
                || dispatch.is_empty()
                || turn.is_empty()
                || dispatch.len() > 256
                || turn.len() > 256
                || spent.len() > 39
                || reserved.len() > 39
            {
                return Err(reset_required());
            }
            if let Some((authorized, issued, now)) = original
                && (!(issued..=now).contains(&at)
                    || !(issued..=now).contains(&posted)
                    || authorized.get(&(dispatch.clone(), turn.clone())) != Some(&charge))
            {
                return Err(reset_required());
            }
            amount(&reserved)?;
            total = total.checked_add(charge).ok_or_else(reset_required)?;
            digest.update(
                json!([dispatch, turn, spent, reserved, at, posted])
                    .to_string()
                    .as_bytes(),
            );
            turns += 1;
        }
        if turns == 0
            || original.is_some_and(|(expected, _, _)| expected.len() != turns)
            || total == 0
            || total >= amount(&self.limit)?
        {
            return Err(reset_required());
        }
        Ok(Opening {
            settled: total.to_string(),
            turns,
            digest: hex::encode(digest.finalize()),
        })
    }

    pub(in crate::orchestration) fn attach_paid(
        &mut self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
        turns: &Paid,
        issued: i64,
        now: i64,
    ) -> Result<()> {
        if self.opening.is_some()
            || issued >= closing
            || closing > now
            || now >= self.end
            || s.budget_scope_has_unresolved_actor(account)?
        {
            return Err(reset_required());
        }
        let previous = self.paid(s, account, run_scope, closing, Some((turns, issued, now)))?;
        self.opening = Some(previous);
        self.recheck_opening(s, account, run_scope, closing, true)
    }

    pub(in crate::orchestration) fn recheck_opening(
        &self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
        activating: bool,
    ) -> Result<()> {
        let Some(opening) = &self.opening else {
            return Ok(());
        };
        if &self.paid(s, account, run_scope, closing, None)? != opening {
            return Err(reset_required());
        }
        if activating {
            self.same(s, account)?;
            let b = s.query_budget_status(account)?;
            let isolated: bool = s
                .conn
                .query_row(
                    "SELECT (SELECT count(*) FROM budget_reservations WHERE scope_key=?1)=?2
                   AND NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE scope_key=?1)
                   AND NOT EXISTS(SELECT 1 FROM budget_blocks WHERE scope_key=?1)",
                    params![account, opening.turns as i64 + 1],
                    |r| r.get(0),
                )
                .map_err(|_| reset_required())?;
            if !isolated
                || b.previous_period_unresolved
                || b.reset_at_ms != Some(self.end)
                || b.limit_nano != self.limit
                || b.total_committed_nano != opening.settled
                || b.settled_nano != opening.settled
                || b.blocked
                || b.historical_settled_nano != "0"
                || b.late_settled_carry_nano != "0"
                || b.reserved_nano != "0"
                || b.unknown_nano != "0"
            {
                return Err(reset_required());
            }
        }
        Ok(())
    }

    pub(in crate::orchestration) fn capacity(&self) -> Result<u128> {
        let limit = amount(&self.limit)?;
        let Some(opening) = &self.opening else {
            return Ok(limit);
        };
        let used = amount(&opening.settled)?;
        if !(1..=1024).contains(&opening.turns)
            || used == 0
            || used >= limit
            || opening.digest.len() != 64
        {
            return Err(reset_required());
        }
        limit.checked_sub(used).ok_or_else(reset_required)
    }

    pub(in crate::orchestration) fn paid_summary(&self) -> Option<(String, usize)> {
        self.opening.as_ref().map(|o| (o.settled.clone(), o.turns))
    }
}

impl super::Funding {
    pub(in crate::orchestration) fn check_openings(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        accounts: &[String],
    ) -> Result<()> {
        if self.members.len() != accounts.len() || self.scope != hash(scope) {
            return Err(reset_required());
        }
        for (member, account) in self.members.iter().zip(accounts) {
            member.recheck_opening(s, account, scope, self.previous, true)?;
        }
        Ok(())
    }
}
