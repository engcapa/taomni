//! Recover candidates only from the last verified reduction. A second
//! review may omit specific candidates but cannot add or reorder members.
use super::{Consent, Lease, Member, Result, Retirement, Snapshot, Terms, Value, changed, json};
use crate::orchestration::{
    budget_cycles::restricted::{OriginalFunding, Readmission, ReplacementHistory, Returning},
    store::OrchestrationStore,
};
use std::collections::BTreeSet;

#[derive(Default, PartialEq, Eq)]
pub(super) struct ReturningGroup {
    mode: Option<Readmission>,
    items: Vec<Returning>,
    choice: Option<Choice>,
}

impl ReturningGroup {
    pub(super) fn prepare(
        mode: Readmission,
        candidates: Vec<Returning>,
        members: &[Member],
        scopes: &[String],
        rows: &[Value],
    ) -> Result<Self> {
        let valid = match mode {
            Readmission::Single(_)
            | Readmission::SingleGap(_)
            | Readmission::Remaining(_)
            | Readmission::Staggered(_)
            | Readmission::Replacement { .. } => candidates.len() == 1,
            Readmission::Absent(_) | Readmission::Repeated(_) => {
                (1..=6).contains(&candidates.len())
            }
            Readmission::Series(count) => (count..=6).contains(&candidates.len()),
            Readmission::Group | Readmission::Window(_) | Readmission::Rejoined(_) => {
                (2..=6).contains(&candidates.len())
            }
        };
        if !valid
            || mode.review_depth(members.len()).is_none()
            || members.len() + candidates.len() > 7
            || members.len() != scopes.len()
            || rows.len() != members.len()
            || members.iter().any(|payer| payer.paid_summary().is_none())
        {
            return Err(changed());
        }
        let mut seen = scopes.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let mut last = None;
        for (record, _, scope) in &candidates {
            let alias = record.account_alias.as_str();
            if !seen.insert(scope)
                || last.is_some_and(|prior| prior >= alias)
                || rows.iter().any(|row| row["accountAlias"] == alias)
            {
                return Err(changed());
            }
            last = Some(alias);
        }
        members
            .iter()
            .chain(candidates.iter().map(|(_, member, _)| member))
            .try_fold(0usize, |count, payer| {
                count
                    .checked_add(payer.billed_turns()?)
                    .filter(|turns| *turns <= 1024)
                    .ok_or_else(changed)
            })?;
        Ok(Self {
            mode: Some(mode),
            choice: None,
            items: candidates,
        })
    }

    pub(super) fn review(
        &self,
        lease: &Lease,
        snapshot: &Snapshot,
        terms: &Terms,
        consents: &mut Vec<Consent>,
        total: &mut u128,
        until: &mut i64,
    ) -> Result<()> {
        for (record, member, _) in &self.items {
            *total = total.checked_add(member.capacity()?).ok_or_else(changed)?;
            *until = (*until).min(record.reset_at_ms);
            let kind = if member.paid_summary().is_some() {
                Retirement::Inactive
            } else {
                Retirement::Unused
            };
            consents.push(Consent::readmit(
                kind, record, member, lease, snapshot, terms,
            )?);
        }
        Ok(())
    }

    // This decision is neither a subset of a group return nor an
    // additional retirement. Match the unique former member and its
    // exact evidence after the current payers' closing rows.
    pub(super) fn single_replacement(&self, suffix: &[Consent]) -> bool {
        let [(record, _, _)] = self.items.as_slice() else {
            return false;
        };
        match (self.mode, suffix) {
            (
                Some(Readmission::Replacement {
                    kind: Retirement::Unused,
                    ..
                }),
                [Consent::Readmit { original, .. }],
            )
            | (
                Some(Readmission::Replacement {
                    kind: Retirement::Inactive,
                    ..
                }),
                [Consent::ReadmitInactive { original, .. }],
            ) => self.choice.is_none() && original == record,
            _ => false,
        }
    }

    pub(super) fn recheck(
        &self,
        s: &OrchestrationStore,
        original: Option<&OriginalFunding>,
        now: i64,
    ) -> Result<()> {
        if let Some(mode) = self.mode
            && original.ok_or_else(changed)?.readmit(s, now, mode)? != self.items
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn include(&self, members: &mut Vec<Member>, scopes: &mut Vec<String>) {
        for (record, member, scope) in &self.items {
            if !self.chosen(&record.account_alias) {
                continue;
            }
            members.push(member.clone());
            scopes.push(scope.clone());
        }
    }

    fn chosen(&self, alias: &str) -> bool {
        self.choice
            .as_ref()
            .is_none_or(|c| c.aliases.iter().any(|k| k == alias))
    }

    pub(super) fn reductions(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Series(depth)) => Some(depth),
            _ => None,
        }
    }

    pub(super) fn reviewed_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Window(count)) => Some(count),
            _ => None,
        }
    }

    pub(super) fn single_gap_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::SingleGap(count)) => Some(count),
            _ => None,
        }
    }

    pub(super) fn replacement_gap_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Replacement {
                history: ReplacementHistory::SingleExit(n),
                ..
            }) => Some(n),
            _ => None,
        }
    }

    pub(super) fn replacement_remaining_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Replacement {
                history: ReplacementHistory::JointExit(n),
                ..
            }) => Some(n),
            _ => None,
        }
    }

    pub(super) fn remaining_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Remaining(count)) => Some(count),
            _ => None,
        }
    }

    pub(super) fn staggered_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Staggered(count)) => Some(count),
            _ => None,
        }
    }

    pub(super) fn rejoined_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Rejoined(count)) => Some(count),
            _ => None,
        }
    }

    pub(super) fn repeated_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Repeated(count)) => Some(count),
            _ => None,
        }
    }

    pub(super) fn absent_periods(&self) -> Option<usize> {
        match self.mode {
            Some(Readmission::Absent(count)) => Some(count),
            _ => None,
        }
    }

    pub(super) fn parent_review(&self) -> Option<&str> {
        self.choice.as_ref().map(|c| c.parent.as_str())
    }

    fn aliases(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter(|(record, _, _)| self.chosen(&record.account_alias))
            .map(|(record, _, _)| record.account_alias.as_str())
            .collect()
    }

    pub(super) fn confirms(&self, one: Option<&String>, group: Option<&[String]>) -> bool {
        match (self.mode, one, group) {
            (None, None, None) => self.items.is_empty(),
            (Some(Readmission::Single(_) | Readmission::Replacement { .. }), Some(alias), None) => {
                self.aliases() == [alias.as_str()]
            }
            (
                Some(
                    Readmission::Group
                    | Readmission::Series(_)
                    | Readmission::Window(_)
                    | Readmission::SingleGap(_)
                    | Readmission::Remaining(_)
                    | Readmission::Staggered(_)
                    | Readmission::Rejoined(_)
                    | Readmission::Repeated(_)
                    | Readmission::Absent(_),
                ),
                None,
                Some(aliases),
            ) => self
                .aliases()
                .iter()
                .copied()
                .eq(aliases.iter().map(String::as_str)),
            _ => false,
        }
    }

    pub(super) fn receipt(&self, result: &mut Value) {
        if let Some(original) = self.parent_review() {
            result["groupReview"] = json!(original);
        }
        match self.mode {
            Some(Readmission::Single(_) | Readmission::Replacement { .. }) => {
                result["readmittedAccount"] = json!(self.items[0].0.account_alias);
                if let Some(count) = self.replacement_gap_periods() {
                    result["replacementGapPeriods"] = json!(count);
                }
                if let Some(count) = self.replacement_remaining_periods() {
                    result["replacementRemainingPeriods"] = json!(count);
                }
            }
            Some(
                Readmission::Group
                | Readmission::Series(_)
                | Readmission::Window(_)
                | Readmission::SingleGap(_)
                | Readmission::Remaining(_)
                | Readmission::Staggered(_)
                | Readmission::Rejoined(_)
                | Readmission::Repeated(_)
                | Readmission::Absent(_),
            ) => {
                result["readmittedAccounts"] = json!(self.aliases());
                if let Some(depth) = self.reductions() {
                    result["reductions"] = json!(depth);
                }
                if let Some(count) = self.reviewed_periods() {
                    result["reviewedPeriods"] = json!(count);
                }
                if let Some(count) = self.single_gap_periods() {
                    result["singleGapPeriods"] = json!(count);
                }
                if let Some(count) = self.remaining_periods() {
                    result["remainingPeriods"] = json!(count);
                }
                if let Some(count) = self.staggered_periods() {
                    result["staggeredPeriods"] = json!(count);
                }
                if let Some(count) = self.absent_periods() {
                    result["absentPeriods"] = json!(count);
                }
                if let Some(count) = self.repeated_periods() {
                    result["repeatedPeriods"] = json!(count);
                }
                if let Some(count) = self.rejoined_periods() {
                    result["rejoinedPeriods"] = json!(count);
                }
            }
            None => {}
        }
    }
}

#[derive(PartialEq, Eq)]
struct Choice {
    parent: String,
    aliases: Vec<String>,
}

impl super::Offer {
    fn restrict_returns(&mut self, parent: &str, aliases: &[String]) -> Result<()> {
        let now = super::now_ms();
        if self.returning.choice.is_some()
            || !self.returning.mode.is_some_and(Readmission::grouped)
            || self.review != parent
            || now >= self.until
            || aliases.is_empty()
            || aliases.len() >= self.returning.items.len()
        {
            return Err(changed());
        }

        // Iterating the original ordered evidence rejects substitutions,
        // duplicates and permutations without repairing the submitted choice.
        let mut wanted = aliases.iter().peekable();
        let mut total = self.members.iter().try_fold(0u128, |sum, payer| {
            sum.checked_add(payer.capacity()?).ok_or_else(changed)
        })?;
        for (record, member, _) in &self.returning.items {
            if wanted
                .next_if(|alias| *alias == &record.account_alias)
                .is_some()
            {
                total = total.checked_add(member.capacity()?).ok_or_else(changed)?;
            }
        }
        if wanted.next().is_some() || total < self.terms.check(now)? {
            return Err(changed());
        }

        // Retain *all* candidates as evidence for the next replay and both
        // transactional rechecks. Only selected contributors may grant funds.
        self.consents.retain(|consent| match consent {
            Consent::Readmit { original, .. } | Consent::ReadmitInactive { original, .. } => {
                aliases.contains(&original.account_alias)
            }
            _ => true,
        });
        if self.consents.len() != self.members.len() + aliases.len() {
            return Err(changed());
        }
        self.returning.choice = Some(Choice {
            parent: parent.into(),
            aliases: aliases.to_vec(),
        });
        self.review = hex::encode(super::fingerprint(&json!([
            "taomni.restricted.return-subset.v1",
            parent,
            aliases,
            self.terms,
            self.consents
        ])));
        Ok(())
    }

    pub(super) fn reapply_selection(&self, fresh: &mut Self) -> Result<()> {
        if let Some(choice) = &self.returning.choice {
            fresh.restrict_returns(&choice.parent, &choice.aliases)?;
        }
        Ok(())
    }
}

pub(super) fn narrow(
    owner: &super::OrchestrationService,
    epoch: u64,
    ticket: &str,
    review: &str,
    aliases: &[String],
) -> Result<Value> {
    use super::Phase;
    let queue = &owner.period_scans.restricted;
    let (lease, Phase::Review(offer)) = queue.take(ticket, epoch, |phase| {
        matches!(phase, Phase::Review(o) if o.review == review
            && o.returning.choice.is_none() && o.returning.mode.is_some_and(Readmission::grouped))
    })?
    else {
        return Err(changed());
    };
    let result = (|| {
        let mut fresh = offer.replay(owner, &lease)?;
        fresh.restrict_returns(review, aliases)?;
        lease.check(owner)?;
        let reply = json!({
            "status":"narrowed","ticket":ticket,"groupReview":review,
            "review":fresh.review,"readmittedAccounts":aliases,
            "validUntilMs":fresh.until,"terms":fresh.terms,"consents":fresh.consents
        });
        let _guard = owner.authority_guard(super::COMMAND, epoch)?;
        queue.publish(&lease, Phase::Review(Box::new(fresh)))?;
        Ok(reply)
    })();
    if result.is_err() {
        queue.remove(&lease.id, epoch);
    }
    result
}
