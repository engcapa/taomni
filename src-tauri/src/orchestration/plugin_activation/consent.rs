//! A subscription owns one nontransferable review. Commands contain no path,
//! enabled flag or installation material. A matching approval is consumed
//! before any asynchronous or fallible verification.
use super::*;
use std::time::{Duration, Instant};

const TTL_MS: i64 = 60_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Approval {
    confirmation: String,
    module_id: String,
    version: String,
    archive_sha256: String,
    permission: String,
    confirmed: bool,
}

/// Never accepted by the existing enable wire type. Even a false checkbox
/// consumes a correctly addressed review and cannot be retried with it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct DisableApproval {
    evidence: Approval,
    exclusive_session: bool,
    preserve_data: bool,
}

impl DisableApproval {
    pub(super) fn into_approval(self) -> Approval {
        let mut evidence = self.evidence;
        evidence.confirmed &= self.exclusive_session && self.preserve_data;
        evidence
    }
}

pub(super) struct Ticket {
    owner: Owner,
    pub proof: Proof,
    confirmation: String,
    created: i64,
    deadline: Instant,
}

impl Ticket {
    pub(super) fn new(owner: Owner, proof: Proof) -> Result<Self> {
        if owner.binding.module != proof.target()
            || owner.intent.before() != proof.enabled()
            || !owner.intent.supports(proof.target())
        {
            return Err(denied());
        }
        Ok(Self {
            owner,
            proof,
            confirmation: fresh(),
            created: now_ms(),
            deadline: Instant::now() + Duration::from_millis(TTL_MS as u64),
        })
    }

    fn expires(&self) -> i64 {
        self.created.saturating_add(TTL_MS)
    }
    fn valid_at(&self, clock: i64, monotonic: Instant) -> bool {
        (self.created..self.expires()).contains(&clock) && monotonic < self.deadline
    }
    pub(super) fn live(&self) -> bool {
        self.valid_at(now_ms(), Instant::now())
    }

    pub(super) fn view(&self) -> Value {
        json!({"status":self.owner.intent.review(),"package":projection(&self.proof),
            "confirmation":self.confirmation,"expiresAtMs":self.expires()})
    }

    fn accepts(&self, owner: &Owner, approval: &Approval) -> bool {
        let target = self.proof.target();
        self.live()
            && &self.owner == owner
            && approval.confirmed
            && approval.confirmation == self.confirmation
            && approval.module_id == target.id()
            && approval.version == target.version()
            && approval.permission == PERMISSION
            && approval.archive_sha256 == self.proof.archive()
    }
}

enum Phase {
    Checking(Owner, Instant),
    Waiting(Ticket),
    Applying(Owner, String, Instant),
}
impl Phase {
    fn owner(&self) -> &Owner {
        match self {
            Self::Checking(o, _) | Self::Applying(o, _, _) => o,
            Self::Waiting(t) => &t.owner,
        }
    }
    fn current(&self, applicant: &Owner) -> bool {
        let original = self.owner();
        original.epoch == applicant.epoch
            && original.renderer == applicant.renderer
            && match self {
                Self::Waiting(t) => t.live(),
                Self::Checking(_, end) | Self::Applying(_, _, end) => Instant::now() < *end,
            }
    }
}

#[derive(Default)]
pub(in crate::orchestration) struct Pending(Option<Phase>);
impl Pending {
    pub(super) fn begin(&mut self, owner: &Owner) -> Result<()> {
        if self.0.as_ref().is_some_and(|phase| phase.current(owner)) {
            return Err(denied());
        }
        self.0 = Some(Phase::Checking(
            owner.clone(),
            Instant::now() + Duration::from_secs(60),
        ));
        Ok(())
    }
    pub(super) fn end_check(&mut self, owner: &Owner) -> Result<()> {
        if !matches!(self.0.as_ref(),Some(Phase::Checking(o,end)) if o==owner && Instant::now()<*end)
        {
            return Err(denied());
        }
        self.0 = None;
        Ok(())
    }
    pub(super) fn publish(&mut self, t: Ticket) -> Result<()> {
        self.end_check(&t.owner)?;
        self.0 = Some(Phase::Waiting(t));
        Ok(())
    }
    pub(super) fn claim(&mut self, owner: &Owner, approval: &Approval) -> Result<Ticket> {
        if !matches!(self.0.as_ref(),Some(Phase::Waiting(t)) if &t.owner==owner) {
            return Err(denied());
        }
        let Some(Phase::Waiting(t)) = self.0.take() else {
            return Err(denied());
        };
        if !t.accepts(owner, approval) {
            return Err(denied());
        }
        self.0 = Some(Phase::Applying(
            owner.clone(),
            t.confirmation.clone(),
            t.deadline,
        ));
        Ok(t)
    }
    pub(super) fn submitting(&self, owner: &Owner, t: &Ticket) -> Result<()> {
        if matches!(self.0.as_ref(),Some(Phase::Applying(o,id,_))
            if o==owner && &t.owner==owner && id==&t.confirmation && t.live())
        {
            Ok(())
        } else {
            Err(denied())
        }
    }
    pub(super) fn withdraw(&mut self, owner: &Owner) {
        if !matches!(&self.0, Some(Phase::Applying(..))) {
            self.discard(owner);
        }
    }
    pub(super) fn discard(&mut self, owner: &Owner) {
        if self.0.as_ref().is_some_and(|p| p.owner() == owner) {
            self.0 = None;
        }
    }
}

#[cfg(test)]
#[path = "consent_tests.rs"]
mod tests;
