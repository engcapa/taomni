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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earlier: Vec<Earlier>,
    // A returning payer did not contribute at the immediately preceding close.
    // Keep the original settlement boundary until a new paid turn is recorded.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "paid_close"
    )]
    last_paid_close: Option<i64>,
}

fn paid_close<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<i64>, D::Error> {
    let close = i64::deserialize(d)?;
    if close <= 0 {
        return Err(serde::de::Error::custom("invalid paid close"));
    }
    Ok(Some(close))
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Earlier {
    closing: i64,
    settled: String,
    turns: usize,
    digest: String,
}

const MAX_PERIODS: usize = 32;
const MAX_TURNS: usize = 1024;

fn check_entry(settled: &str, turns: usize, digest: &str) -> Result<u128> {
    let value = amount(settled)?;
    if value == 0
        || !(1..=MAX_TURNS).contains(&turns)
        || digest.len() != 64
        || !digest
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    {
        return Err(reset_required());
    }
    Ok(value)
}

impl Opening {
    fn totals(&self) -> Result<(u128, usize)> {
        let mut total = check_entry(&self.settled, self.turns, &self.digest)?;
        let mut turns = self.turns;
        if self.earlier.len() >= MAX_PERIODS {
            return Err(reset_required());
        }
        let mut previous = 0;
        for item in &self.earlier {
            if item.closing <= previous {
                return Err(reset_required());
            }
            let signed = check_entry(&item.settled, item.turns, &item.digest)?;
            total = total.checked_add(signed).ok_or_else(reset_required)?;
            turns = turns
                .checked_add(item.turns)
                .filter(|n| *n <= MAX_TURNS)
                .ok_or_else(reset_required)?;
            previous = item.closing;
        }
        Ok((total, turns))
    }

    fn settlement_close(&self, previous: i64) -> Result<i64> {
        let close = self.last_paid_close.unwrap_or(previous);
        if close <= 0
            || self.last_paid_close.is_some_and(|paid| paid >= previous)
            || self
                .earlier
                .last()
                .is_some_and(|entry| entry.closing >= close)
        {
            return Err(reset_required());
        }
        Ok(close)
    }

    fn prior(&self, closing: i64) -> Result<Vec<Earlier>> {
        self.totals()?;
        let closing = self.settlement_close(closing)?;
        if self.earlier.len() + 1 >= MAX_PERIODS {
            return Err(reset_required());
        }
        let mut earlier = self.earlier.clone();
        earlier.push(Earlier {
            closing,
            settled: self.settled.clone(),
            turns: self.turns,
            digest: self.digest.clone(),
        });
        Ok(earlier)
    }

    fn exact(&self, other: &Self) -> bool {
        self.settled == other.settled && self.turns == other.turns && self.digest == other.digest
    }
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
        if self.scope != hash(account) || self.end < closing || !run_scope.starts_with("run:") {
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
            || total > amount(&self.limit)?
        {
            return Err(reset_required());
        }
        Ok(Opening {
            settled: total.to_string(),
            turns,
            digest: hex::encode(digest.finalize()),
            earlier: Vec::new(),
            last_paid_close: None,
        })
    }

    pub(in crate::orchestration) fn attach_paid(
        &mut self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
        turns: &Paid,
        baseline: Option<&(Member, i64)>,
        issued: i64,
        now: i64,
    ) -> Result<()> {
        if now >= self.end {
            return Err(reset_required());
        }
        self.record_closed_payment(s, account, run_scope, closing, turns, baseline, issued, now)
    }

    // Allow an elapsed personal policy only for the closing payment of
    // its original member. This cannot create a new source or advance
    // this policy. A live grant must always cover the full next period.
    pub(in crate::orchestration) fn attach_expired_exit(
        &mut self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
        turns: &Paid,
        baseline: Option<&(Member, i64)>,
        issued: i64,
        now: i64,
    ) -> Result<()> {
        if baseline.is_none() || self.end < closing || self.end > now {
            return Err(reset_required());
        }
        self.record_closed_payment(s, account, run_scope, closing, turns, baseline, issued, now)
    }

    fn record_closed_payment(
        &mut self,
        s: &OrchestrationStore,
        account: &str,
        run_scope: &str,
        closing: i64,
        turns: &Paid,
        baseline: Option<&(Member, i64)>,
        issued: i64,
        now: i64,
    ) -> Result<()> {
        if self.opening.is_some()
            || issued >= closing
            || closing > now
            || s.restricted_actor_unresolved(account, run_scope, &self.key)?
        {
            return Err(reset_required());
        }
        let mut previous = self.paid(s, account, run_scope, closing, Some((turns, issued, now)))?;
        if let Some((prior, period)) = baseline {
            if *period >= closing {
                return Err(reset_required());
            }
            previous.earlier = prior.history_before(*period)?;
        } else if previous.totals()?.0 == amount(&self.limit)? {
            // Only the original restricted group can account for a zero
            // balance at closing. It cannot create a first grant.
            return Err(reset_required());
        }
        self.opening = Some(previous);
        self.recheck_opening(s, account, run_scope, closing, true)
    }

    pub(super) fn restore_inactive(&mut self, paid: i64) -> Result<()> {
        self.capacity()?;
        let opening = self.opening.as_mut().ok_or_else(reset_required)?;
        if opening.last_paid_close.is_some() {
            return Err(reset_required());
        }
        opening.last_paid_close = Some(opening.settlement_close(paid)?);
        Ok(())
    }

    /// Only the full departure / return history may reuse a carried debit.
    /// The caller must still match the earlier return to an older departure
    /// of this same member, down to the exact recorded payment boundary.
    pub(super) fn restore_from_history(&mut self, paid: i64) -> Result<bool> {
        if self
            .opening
            .as_ref()
            .is_some_and(|old| old.last_paid_close.is_some())
        {
            self.capacity()?;
            self.check_paid_close(paid)?;
            return Ok(true);
        }
        self.restore_inactive(paid)?;
        Ok(false)
    }

    pub(super) fn check_paid_close(&self, previous: i64) -> Result<()> {
        if let Some(opening) = &self.opening {
            opening.settlement_close(previous)?;
        }
        Ok(())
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
        let closing = opening.settlement_close(closing)?;
        let (used, turns) = opening.totals()?;
        let limit = amount(&self.limit)?;
        if used > limit
            || (!activating && used == limit)
            || !opening.exact(&self.paid(s, account, run_scope, closing, None)?)
        {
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
        if activating {
            self.same(s, account)?;
            let b = s.query_budget_status(account)?;
            let isolated: bool = s
                .conn
                .query_row(
                    "SELECT (SELECT count(*) FROM budget_reservations WHERE scope_key=?1)=?2
                   AND NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE scope_key=?1)
                   AND NOT EXISTS(SELECT 1 FROM budget_blocks WHERE scope_key=?1)",
                    params![account, turns as i64 + 1],
                    |r| r.get(0),
                )
                .map_err(|_| reset_required())?;
            if !isolated
                || b.previous_period_unresolved
                || b.reset_at_ms != Some(self.end)
                || b.limit_nano != self.limit
                || b.total_committed_nano != used.to_string()
                || b.settled_nano != used.to_string()
                || b.blocked != (used == limit)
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

    // A consumed ceiling is valid evidence of a completed debit. It is
    // never eligible as a member of the next grant, even for one unit.
    pub(in crate::orchestration) fn closing_balance(&self) -> Result<u128> {
        let limit = amount(&self.limit)?;
        let Some(opening) = &self.opening else {
            return Ok(limit);
        };
        let (used, _) = opening.totals()?;
        limit.checked_sub(used).ok_or_else(reset_required)
    }

    pub(in crate::orchestration) fn capacity(&self) -> Result<u128> {
        let left = self.closing_balance()?;
        if left == 0 {
            return Err(reset_required());
        }
        Ok(left)
    }

    fn history_before(&self, previous: i64) -> Result<Vec<Earlier>> {
        self.opening
            .as_ref()
            .map(|o| o.prior(previous))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub(super) fn follows(&self, prior: &Self, previous: i64) -> Result<()> {
        let Some(opening) = self.opening.as_ref() else {
            return Err(reset_required());
        };
        if opening.last_paid_close.is_some() || opening.earlier != prior.history_before(previous)? {
            return Err(reset_required());
        }
        let mut initial = self.clone();
        initial.opening = prior.opening.clone();
        if &initial != prior {
            return Err(reset_required());
        }
        Ok(())
    }

    pub(super) fn opening_history(&self) -> Result<(String, usize, usize)> {
        let opening = self.opening.as_ref().ok_or_else(reset_required)?;
        let (total, turns) = opening.totals()?;
        Ok((total.to_string(), turns, opening.earlier.len() + 1))
    }

    pub(in crate::orchestration) fn billed_turns(&self) -> Result<usize> {
        self.opening
            .as_ref()
            .map_or(Ok(0), |o| o.totals().map(|(_, turns)| turns))
    }

    pub(in crate::orchestration) fn prior_summary(&self) -> Result<Option<(String, usize, usize)>> {
        let Some(o) = &self.opening else {
            return Ok(None);
        };
        if o.earlier.is_empty() {
            return Ok(None);
        }
        let (total, turns) = o.totals()?;
        let earlier = total
            .checked_sub(amount(&o.settled)?)
            .ok_or_else(reset_required)?;
        Ok(Some((
            earlier.to_string(),
            turns - o.turns,
            o.earlier.len(),
        )))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn earlier(closing: i64) -> Earlier {
        Earlier {
            closing,
            turns: 1,
            settled: "7".into(),
            digest: "a".repeat(64),
        }
    }

    fn billed() -> Opening {
        Opening {
            settled: "2".into(),
            turns: 1,
            digest: "b".repeat(64),
            earlier: vec![],
            last_paid_close: None,
        }
    }

    #[test]
    fn r1246_returning_payment_retains_its_actual_close_across_the_next_paid_period() {
        let mut o = billed();
        o.earlier.push(earlier(100));
        o.last_paid_close = Some(200);
        let json = json!(o);
        assert_eq!(json["lastPaidClose"], 200);
        let decoded: Opening = serde_json::from_value(json).unwrap();
        assert!(decoded == o);
        assert_eq!(decoded.settlement_close(400).unwrap(), 200);
        let prior = decoded.prior(400).unwrap();
        assert_eq!(prior.len(), 2);
        assert_eq!(prior[1].closing, 200);
        assert_eq!(prior[1].settled, "2");
        assert!(decoded.prior(200).is_err());
        assert!(decoded.prior(150).is_err());
        o.last_paid_close = Some(100);
        assert!(o.prior(400).is_err());
    }

    #[test]
    fn r1246_explicit_null_zero_text_or_negative_paid_close_is_not_an_absent_anchor() {
        for bad in [json!(null), json!(0), json!(-1), json!("200"), json!(true)] {
            let mut raw = json!(billed());
            raw["lastPaidClose"] = bad;
            assert!(serde_json::from_value::<Opening>(raw).is_err());
        }
    }

    #[test]
    fn r781_single_opening_keeps_its_original_canonical_encoding_but_null_history_is_invalid() {
        let original = billed();
        let value = json!({"settled":"2","turns":1,"digest":"b".repeat(64)});
        assert_eq!(json!(original), value);
        assert!(serde_json::from_value::<Opening>(value.clone()).unwrap() == original);
        for bad in [serde_json::Value::Null, json!({}), json!([{"closing":2}])] {
            let mut changed = value.clone();
            changed["earlier"] = bad;
            assert!(serde_json::from_value::<Opening>(changed).is_err());
        }
    }

    #[test]
    fn r781_paid_history_has_bounded_ordered_closings_and_cannot_overflow_or_truncate() {
        let mut initial = billed();
        initial.earlier = (1..=31).map(earlier).collect();
        assert_eq!(initial.totals().unwrap(), (219, 32));
        assert!(initial.prior(32).is_err());
        let mut changed = initial.clone();
        changed.earlier.push(earlier(32));
        assert!(changed.totals().is_err());
        for index in 0..8 {
            let mut invalid = initial.clone();
            match index {
                0 => invalid.earlier[1].closing = 1,
                1 => invalid.earlier[0].closing = 0,
                2 => invalid.earlier[2].turns = 1024,
                3 => invalid.earlier[2].turns = 0,
                4 => invalid.earlier[10].settled = "07".into(),
                5 => invalid.earlier[30].settled = u128::MAX.to_string(),
                6 => invalid.earlier[1].digest = "X".repeat(64),
                _ => invalid.settled = "0".into(),
            }
            assert!(invalid.totals().is_err());
        }
        initial.earlier.clear();
        initial.turns = 1023;
        initial.earlier.push(earlier(10));
        assert_eq!(initial.totals().unwrap(), (9, 1024));
        assert!(initial.prior(10).is_err());
        assert!(initial.prior(9).is_err());
    }
}
