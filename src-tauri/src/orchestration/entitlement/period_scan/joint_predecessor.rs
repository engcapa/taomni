//! Reconfirming a group is distinct from comparing independent accounts.
//! Bind the expected population at the start of each scan. The single
//! account contract never interprets a group as a one-payer continuation.
use super::{Funding, Result, changed, invalid, limits};
use crate::orchestration::{budget_cycles::restricted::OriginalFunding, store::OrchestrationStore};
use serde_json::{Value, json};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Previous {
    pub(super) review: String,
    count: usize,
}

impl Previous {
    pub(super) fn confirmed(review: &str, group: Option<usize>) -> Result<Self> {
        if review.len() != 64
            || !review
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            || group.is_some_and(|count| !(2..=7).contains(&count))
        {
            return Err(invalid());
        }
        Ok(Self {
            review: review.to_owned(),
            count: group.unwrap_or(1),
        })
    }

    pub(super) fn group(&self) -> Option<usize> {
        (self.count > 1).then_some(self.count)
    }

    pub(super) fn accepts(&self, count: usize) -> bool {
        self.count == count
    }

    pub(super) fn read(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        reset: i64,
        now: i64,
    ) -> Result<OriginalFunding> {
        OriginalFunding::load(s, scope, reset, &self.review, self.count, now)
    }

    // The original ledger remains private. Show only a signed-in
    // participant's own earlier payments and the exact number of turns.
    pub(super) fn disclose(
        &self,
        s: &OrchestrationStore,
        run_id: &str,
        reset: i64,
        funds: &Funding,
        accounts: &[Value],
        now: i64,
        view: &mut Value,
    ) -> Result<()> {
        if !self.accepts(accounts.len()) {
            return Err(changed());
        }
        let source = self.read(s, &format!("run:{run_id}"), reset, now)?;
        let mut history = Vec::new();
        let mut combined = 0usize;
        for row in accounts {
            if row["state"] != "current" {
                return Err(changed());
            }
            let alias = row["accountAlias"].as_str().ok_or_else(changed)?;
            let (member, _, _, _) = limits::current_member(
                s,
                run_id,
                reset,
                funds.get(alias)?,
                row,
                now,
                Some(&source),
            )?;
            combined = combined
                .checked_add(member.billed_turns()?)
                .filter(|count| *count <= 1024)
                .ok_or_else(changed)?;
            let prior = member.prior_summary()?.map(|(settled, turns, periods)|
                json!({"settledNano":settled,"turns":turns,"periods":periods}));
            if self.group().is_some() {
                history.push(json!({"accountAlias":alias, "earlier":prior}));
            } else if let Some(earlier) = prior {
                view["priorUsage"] = earlier;
            }
        }
        if self.group().is_some() {
            view["payerHistory"] = json!(history);
        }
        view["previousFunding"] = json!(self.review);
        Ok(())
    }
}
