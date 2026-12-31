//! The operator chooses the last reduction, never a list of new payers.
//! A group is an all-or-nothing, ordered suffix of the existing consents.
use super::{Consent, Lease, Member, Result, Retirement, Snapshot, Terms, Value, changed, json};
use crate::orchestration::{
    budget_cycles::restricted::{OriginalFunding, Readmission, Returning},
    store::OrchestrationStore,
};
use std::collections::BTreeSet;

#[derive(Default, PartialEq, Eq)]
pub(super) struct ReturningGroup {
    mode: Option<Readmission>,
    items: Vec<Returning>,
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
            Readmission::Single(_) => candidates.len() == 1,
            Readmission::Group => (2..=6).contains(&candidates.len()),
        };
        if !valid
            || members.is_empty()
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
        for (_, member, scope) in &self.items {
            members.push(member.clone());
            scopes.push(scope.clone());
        }
    }

    fn aliases(&self) -> Vec<&str> {
        self.items
            .iter()
            .map(|(record, _, _)| record.account_alias.as_str())
            .collect()
    }

    pub(super) fn confirms(&self, one: Option<&String>, group: Option<&[String]>) -> bool {
        match (self.mode, one, group) {
            (None, None, None) => self.items.is_empty(),
            (Some(Readmission::Single(_)), Some(alias), None) => self.aliases() == [alias.as_str()],
            (Some(Readmission::Group), None, Some(aliases)) => self
                .aliases()
                .iter()
                .copied()
                .eq(aliases.iter().map(String::as_str)),
            _ => false,
        }
    }

    pub(super) fn receipt(&self, result: &mut Value) {
        match self.mode {
            Some(Readmission::Single(_)) => {
                result["readmittedAccount"] = json!(self.items[0].0.account_alias)
            }
            Some(Readmission::Group) => result["readmittedAccounts"] = json!(self.aliases()),
            None => {}
        }
    }
}
