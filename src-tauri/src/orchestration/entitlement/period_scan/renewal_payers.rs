//! Separate reviewing every closing payment from granting the next period.
//! A departing account receives neither a grant nor a transferable balance.
use super::{Deserialize, Member, Offer, Result, Retirement, Serialize, changed, invalid};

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
    Readmit {
        original: super::Unused,
        reference: String,
    },
    ReadmitInactive {
        original: super::Unused,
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
    Lapsed {
        original: super::Unused,
        reference: String,
    },
    Exclude {
        account_alias: String,
        reference: String,
    },
}

impl Consent {
    pub(super) fn readmit(
        kind: Retirement,
        record: &super::Unused,
        member: &Member,
        lease: &super::Lease,
        snapshot: &super::Snapshot,
        terms: &super::Terms,
    ) -> Result<Self> {
        let domain = match kind {
            Retirement::Unused => "taomni.restricted.consent.readmit.v1",
            Retirement::Inactive => "taomni.restricted.consent.readmit-inactive.v1",
            Retirement::Lapsed => return Err(changed()),
        };
        let original = record.clone();
        let reference = hex::encode(super::fingerprint(&serde_json::json!([
            domain,
            lease.id,
            snapshot.proof,
            record,
            member,
            terms
        ])));
        match kind {
            Retirement::Unused => Ok(Self::Readmit {
                original,
                reference,
            }),
            Retirement::Inactive => Ok(Self::ReadmitInactive {
                original,
                reference,
            }),
            Retirement::Lapsed => Err(changed()),
        }
    }

    pub(super) fn retire(
        kind: Retirement,
        original: super::Unused,
        lease: &super::Lease,
        snapshot: &super::Snapshot,
        terms: &super::Terms,
    ) -> Self {
        let domain = match kind {
            Retirement::Unused => "taomni.renewal.unused.v1",
            Retirement::Inactive => "taomni.renewal.inactive.v1",
            Retirement::Lapsed => "taomni.renewal.lapsed.v1",
        };
        let reference = hex::encode(super::fingerprint(&serde_json::json!([
            domain,
            lease.id,
            snapshot.proof,
            original,
            terms
        ])));
        match kind {
            Retirement::Unused => Self::Unused {
                original,
                reference,
            },
            Retirement::Inactive => Self::Inactive {
                original,
                reference,
            },
            Retirement::Lapsed => Self::Lapsed {
                original,
                reference,
            },
        }
    }
}

impl Offer {
    pub(super) fn approved_funding(
        &self,
        s: &crate::orchestration::store::OrchestrationStore,
        original: Option<&crate::orchestration::budget_cycles::restricted::OriginalFunding>,
        members: Vec<Member>,
        at: i64,
    ) -> Result<super::Funding> {
        let mut grant = super::Funding::new(
            s,
            self.review.clone(),
            &self.intent.scope,
            self.previous,
            self.terms.reset_at_ms,
            self.terms.limit_nano.clone(),
            members,
        );
        if let Some(depth) = self.returning.replacement_remaining_periods() {
            grant.capture_joint_seats(
                s,
                original.ok_or_else(changed)?,
                depth,
                &self.members,
                &serde_json::json!(self.consents),
                at,
            )?;
        }
        Ok(grant)
    }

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
        // Closing decisions must cover all current accounts, including
        // the one leaving. Never zip away the returning or retiring rows.
        let previous = self.predecessor.as_ref().ok_or_else(changed)?;
        let (closing, suffix) = self
            .consents
            .split_at_checked(self.members.len())
            .ok_or_else(changed)?;
        if previous.readmit.is_some() {
            if exits.len() != 1
                || previous.retiring()
                || !self.unused.is_empty()
                || !self.returning.single_replacement(suffix)
            {
                return Err(changed());
            }
        } else {
            if suffix.len() != self.unused.len() || previous.retiring() != !self.unused.is_empty() {
                return Err(changed());
            }
            for (row, entry) in suffix.iter().zip(&self.unused) {
                match (row, self.retirement()?) {
                    (Consent::Unused { original, .. }, Retirement::Unused)
                    | (Consent::Inactive { original, .. }, Retirement::Inactive)
                    | (Consent::Lapsed { original, .. }, Retirement::Lapsed)
                        if original == entry => {}
                    _ => return Err(changed()),
                }
            }
        }
        let mut expected = exits.iter();
        let mut kept = Vec::new();
        let mut scopes = Vec::new();
        for (row, (member, scope)) in closing.iter().zip(self.members.iter().zip(&self.scopes)) {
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
