//! Resolve exactly the original contributor set after the restricted
//! run closes. Its approval constrains a new decision, never grants one.
use super::{
    Funding, Identity, Member, OrchestrationStore, Result, billing_admission, hash, latest,
    reset_required,
};
use rusqlite::params;
use std::collections::BTreeSet;

#[path = "restricted_unused.rs"]
mod unused;
pub(in crate::orchestration) use unused::{Retirement, Unused};

pub(in crate::orchestration) struct OriginalFunding {
    scope: String,
    previous: i64,
    closing: i64,
    approved: i64,
    group_digest: String,
    members: Vec<Member>,
}

impl OriginalFunding {
    pub(in crate::orchestration) fn load(
        s: &OrchestrationStore,
        scope: &str,
        closing: i64,
        review: &str,
        count: usize,
        now: i64,
    ) -> Result<Self> {
        Self::read_group(s, scope, closing, review, count, now, false)
    }

    pub(in crate::orchestration) fn load_lapsed(
        s: &OrchestrationStore,
        scope: &str,
        closing: i64,
        review: &str,
        count: usize,
        now: i64,
    ) -> Result<Self> {
        if count < 2 {
            return Err(reset_required());
        }
        Self::read_group(s, scope, closing, review, count, now, true)
    }

    fn read_group(
        s: &OrchestrationStore,
        scope: &str,
        closing: i64,
        review: &str,
        count: usize,
        now: i64,
        lapsed: bool,
    ) -> Result<Self> {
        let old = latest(s, scope)?.ok_or_else(reset_required)?;
        if old.previous > old.at || old.at >= closing || old.next != closing || closing > now {
            return Err(reset_required());
        }
        let grant: Funding = serde_json::from_str(&old.raw).map_err(|_| reset_required())?;
        if !(1..=7).contains(&count)
            || grant.members.len() != count
            || grant.review != review
            || grant.members.iter().any(|member| member.end <= now) != lapsed
            || grant.members.iter().any(|member| member.end < closing)
            || grant.members.iter().all(|member| member.end <= now)
        {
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
        // Validate the original decision at approval time, including its
        // distinct proof keys, personal scopes and original run cap.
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
        Ok(Self {
            scope: scope.to_owned(),
            previous: old.previous,
            closing,
            approved: old.at,
            group_digest: hash(&old.raw),
            members: grant.members,
        })
    }

    pub(super) fn joint_parent(&self) -> (&str, i64) {
        (&self.group_digest, self.approved)
    }

    fn find(&self, proof: &str) -> Result<&Member> {
        self.members
            .iter()
            .find(|member| member.key == proof)
            .ok_or_else(reset_required)
    }

    pub(in crate::orchestration) fn payer(&self, identity: &Identity) -> Result<(Member, i64)> {
        let proof = billing_admission::proof_key(identity)?;
        Ok((self.find(&proof)?.clone(), self.previous))
    }

    pub(in crate::orchestration) fn verify_member(
        &self,
        s: &OrchestrationStore,
        account: &str,
        current: &Member,
    ) -> Result<()> {
        let prior = self.find(&current.key)?;
        current.follows(prior, self.previous)?;
        prior.same(s, account)?;
        current.recheck_opening(s, account, &self.scope, self.closing, true)
    }

    // The row order in the desktop view is the order of the account
    // aliases. It need not match the original grant. Never zip two sets
    // of identities or transfer a historical payment by position.
    pub(in crate::orchestration) fn verify_members(
        &self,
        s: &OrchestrationStore,
        accounts: &[String],
        members: &[Member],
    ) -> Result<()> {
        if self.members.len() != members.len() || accounts.len() != members.len() {
            return Err(reset_required());
        }
        let mut seen = BTreeSet::new();
        let mut total = 0usize;
        for (member, account) in members.iter().zip(accounts) {
            if !seen.insert(&member.key) {
                return Err(reset_required());
            }
            total = total
                .checked_add(member.billed_turns()?)
                .filter(|count| *count <= 1024)
                .ok_or_else(reset_required)?;
            self.verify_member(s, account, member)?;
        }
        Ok(())
    }
}
