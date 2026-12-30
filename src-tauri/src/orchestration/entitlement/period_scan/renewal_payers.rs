//! Separate reviewing every closing payment from granting the next period.
//! A departing account receives neither a grant nor a transferable balance.
use super::{Deserialize, Member, Offer, Result, Serialize, changed, invalid};

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(in crate::orchestration::billing_receipts::entitlement) enum Consent {
    Include {
        account_alias: String,
        limit_nano: String,
        reset_at_ms: i64,
        reference: String,
    },
    Continue {
        account_alias: String,
        limit_nano: String,
        settled_nano: String,
        remaining_nano: String,
        turns: usize,
        reset_at_ms: i64,
        reference: String,
    },
    Carry {
        account_alias: String,
        limit_nano: String,
        settled_nano: String,
        remaining_nano: String,
        turns: usize,
        earlier_nano: String,
        earlier_turns: usize,
        earlier_periods: usize,
        reset_at_ms: i64,
        reference: String,
    },
    Leave {
        account_alias: String,
        limit_nano: String,
        settled_nano: String,
        remaining_nano: String,
        turns: usize,
        earlier_nano: String,
        earlier_turns: usize,
        earlier_periods: usize,
        reset_at_ms: i64,
        reference: String,
    },
    Unused {
        original: super::Unused,
        reference: String,
    },
    Inactive {
        original: super::Unused,
        reference: String,
    },
    Exclude {
        account_alias: String,
        reference: String,
    },
}

impl Offer {
    /// This runs only after the original full set has been verified in the
    /// writer. Each exiting participant still needs a reviewed payment row.
    pub(super) fn retained(&self) -> Result<(Vec<Member>, Vec<String>)> {
        if self.members.is_empty() || self.members.len() != self.scopes.len() {
            return Err(changed());
        }
        let Some(exits) = self.predecessor.as_ref().and_then(|p| p.exits()) else {
            if self
                .consents
                .iter()
                .any(|row| matches!(row, Consent::Leave { .. }))
            {
                return Err(invalid());
            }
            return Ok((self.members.clone(), self.scopes.clone()));
        };
        if self.members.len() != self.consents.len() {
            return Err(changed());
        }
        let mut expected = exits.iter();
        let mut kept = Vec::new();
        let mut scopes = Vec::new();
        for (row, (member, scope)) in self
            .consents
            .iter()
            .zip(self.members.iter().zip(&self.scopes))
        {
            match row {
                Consent::Leave { account_alias, .. } if expected.next() == Some(account_alias) => {}
                Consent::Continue { account_alias, .. } | Consent::Carry { account_alias, .. }
                    if !exits.contains(account_alias) =>
                {
                    kept.push(member.clone());
                    scopes.push(scope.clone());
                }
                _ => return Err(changed()),
            }
        }
        if kept.is_empty()
            || expected.next().is_some()
            || kept.len() + exits.len() != self.members.len()
        {
            return Err(changed());
        }
        Ok((kept, scopes))
    }
}
