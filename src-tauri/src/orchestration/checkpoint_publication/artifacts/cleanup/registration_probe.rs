//! Retained files and a retained registration are opposite observations.
//! Use distinct filesystem proofs, decisions and responses for each case.
use super::*;
use crate::orchestration::git_branch_read::retained::{Available, Compared, Registration, Witness};

pub(super) enum Observation {
    Registration(Registration),
    Unregistered(Available),
}

pub(super) enum Proof {
    Registration(Witness),
    Unregistered(Compared),
}

impl Observation {
    pub(super) fn open(source: &Source) -> std::result::Result<Self, Issue> {
        let anchor = source.base.anchor();
        match source.side {
            Side::Registration => anchor.registration().map(Self::Registration),
            Side::Unregistered => {
                let linked = source
                    .base
                    .prior
                    .as_ref()
                    .and_then(|v| v.linked.as_ref())
                    .ok_or(Issue::Identity)?;
                anchor.unregistered(linked).map(Self::Unregistered)
            }
        }
    }

    pub(super) fn side(&self) -> Side {
        match self {
            Self::Registration(_) => Side::Registration,
            Self::Unregistered(_) => Side::Unregistered,
        }
    }

    pub(super) fn stamp(&self) -> &str {
        match self {
            Self::Registration(v) => &v.stamp,
            Self::Unregistered(v) => &v.stamp,
        }
    }

    pub(super) fn directory(&self) -> Option<bool> {
        match self {
            Self::Registration(_) => None,
            Self::Unregistered(v) => Some(v.directory()),
        }
    }

    pub(super) fn locked(&self, base: &Candidate) -> Result<bool> {
        match self {
            Self::Registration(v) => Ok(v.locked),
            Self::Unregistered(_) => Ok(base.prior.as_ref().ok_or_else(changed)?.locked),
        }
    }

    pub(super) fn current(&self, anchor: &Anchor<'_>) -> std::result::Result<(), Issue> {
        match self {
            Self::Registration(v) => v.current(anchor),
            Self::Unregistered(v) => v.current(anchor),
        }
    }

    pub(super) fn verify(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> std::result::Result<Proof, Issue> {
        match self {
            Self::Registration(v) => v.verify(anchor, check).map(Proof::Registration),
            Self::Unregistered(v) => v.verify(anchor, check).map(Proof::Unregistered),
        }
    }

    pub(super) fn inspection(&self, source: &Source, ticket: &Approval) -> Result<Value> {
        let item = &source.base.item;
        if let Self::Unregistered(current) = self {
            let prior = source.base.prior.as_ref().ok_or_else(changed)?;
            // The exact archived Run, task and dispatch identify this single
            // pre-approved object. No file, path, object ID or branch text.
            return Ok(json!({
                "status":"unregisteredInspection","worktreeId":item.key,"taskId":item.task,
                "dispatchId":item.dispatch,"startedAtMs":item.created,"quarantined":true,
                "lockedAtBaseline":prior.locked,"currentLockKnown":false,"retainedAtMs":prior.time,
                "previousAtMs":source.previous(),"review":ticket.id,"expiresAtMs":ticket.created+TTL,
                "directoryPresent":current.directory(),"files":prior.files,"bytes":prior.bytes,
                "limitEntries":MAX_ENTRIES,"limitBytes":MAX_BYTES,
            }));
        }
        let o = &item.receipt.origin;
        Ok(json!({
            "status":"registrationInspection","worktreeId":item.key,"taskId":item.task,
            "dispatchId":item.dispatch,"checkout":o.checkout,"repoRoot":o.repo.root,
            "head":o.head,"branch":o.branch,"startedAtMs":item.created,
            "quarantined":true,"gitLocked":self.locked(&source.base)?,"retainedAtMs":source.retained(),
            "previousAtMs":source.previous(),"review":ticket.id,"expiresAtMs":ticket.created+TTL,
        }))
    }

    pub(super) fn result(
        &self,
        source: &Source,
        id: &str,
        next: Option<String>,
        expiry: i64,
        same: bool,
    ) -> Result<Value> {
        let key = &source.base.item.key;
        if let Self::Unregistered(current) = self {
            let prior = source.base.prior.as_ref().ok_or_else(changed)?;
            let status = if next.is_some() {
                "unregisteredReady"
            } else if same {
                "unregisteredSame"
            } else {
                "unregisteredChanged"
            };
            return Ok(json!({
                "status":status,"inspection":id,"worktreeId":key,"lockedAtBaseline":prior.locked,
                "currentLockKnown":false,"files":prior.files,"bytes":prior.bytes,"directoryPresent":current.directory(),
                "quarantined":true,"checkoutPresent":true,"adminMissingHere":true,"filesChanged":false,
                "retainedAtMs":prior.time,"previousAtMs":source.previous(),"review":next,"expiresAtMs":expiry,
            }));
        }
        let status = if next.is_some() {
            "registrationReady"
        } else if same {
            "registrationSame"
        } else {
            "registrationChanged"
        };
        Ok(json!({
            "status":status,"inspection":id,"worktreeId":key,"gitLocked":self.locked(&source.base)?,
            "quarantined":true,"checkoutMissingHere":true,"adminPresent":true,
            "retainedAtMs":source.retained(),"previousAtMs":source.previous(),
            "review":next,"expiresAtMs":expiry,
        }))
    }
}

impl Proof {
    pub(super) fn stamp(&self) -> &str {
        match self {
            Self::Registration(v) => &v.stamp,
            Self::Unregistered(v) => &v.stamp,
        }
    }

    pub(super) fn matched(&self, base: &Candidate) -> bool {
        match self {
            Self::Registration(_) => true,
            Self::Unregistered(v) => {
                v.sample.content == base.fingerprint
                    && base.prior.as_ref().is_some_and(|p| p.matches(&v.sample))
            }
        }
    }

    pub(super) fn recheck(
        &self,
        anchor: &Anchor<'_>,
        source: &Observation,
    ) -> std::result::Result<(), Issue> {
        match (self, source) {
            (Self::Registration(v), Observation::Registration(probe)) => v.recheck(anchor, probe),
            (Self::Unregistered(v), Observation::Unregistered(probe)) => v.recheck(anchor, probe),
            _ => Err(Issue::Identity),
        }
    }
}
