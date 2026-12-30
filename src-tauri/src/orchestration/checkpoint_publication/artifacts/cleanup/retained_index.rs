//! V2 stays read-only. A v3 verification receipt needs a distinct
//! owner decision. Neither can authorize restoration or cleanup.
use super::*;
use crate::orchestration::{
    artifact_retirement::staging,
    git_branch_read::retained::{Index, IndexWitness, MAX_INDEX_BYTES},
};

#[path = "index_observation.rs"]
mod history;

#[derive(Serialize, PartialEq, Eq)]
pub(super) struct Evidence {
    prior: Option<IndexWitness>,
    hold: Option<String>,
    // Omitted for v2. Preserve the old evidence shape and fingerprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    v3: Option<history::History>,
}

impl Evidence {
    pub(super) fn load(
        s: &OrchestrationStore,
        candidate: &Candidate,
        hold: Option<String>,
        basis: Basis,
        now: i64,
    ) -> Result<Self> {
        let artifact = candidate.artifact.as_ref().ok_or_else(changed)?;
        let prior = staging::load(s, artifact)?;
        if let Some(proof) = &prior
            && (proof.v3() != (basis == Basis::IndexV3)
                || !proof.valid(&candidate.anchor()).map_err(|_| changed())?)
        {
            return Err(changed());
        }
        let v3 = if basis == Basis::IndexV3 {
            Some(history::load(s, candidate, prior.as_ref(), now)?)
        } else {
            None
        };
        Ok(Self { prior, hold, v3 })
    }

    pub(super) fn basis(&self) -> Basis {
        if self.v3.is_some() {
            Basis::IndexV3
        } else {
            Basis::Index
        }
    }

    fn read(
        &self,
        probe: &Probe,
        anchor: &Anchor<'_>,
        live: &mut impl FnMut() -> bool,
    ) -> std::result::Result<Index, Issue> {
        if self.v3.is_some() {
            probe.read_index_v3(anchor, live)
        } else {
            probe.read_index(anchor, live)
        }
    }

    pub(super) fn scope(&self) -> Value {
        let mut scope =
            json!({"recorded":self.prior.is_some(),"hold":self.hold,"limitBytes":MAX_INDEX_BYTES});
        if let Some(history) = &self.v3 {
            scope["format"] = json!(3);
            scope["observedAtMs"] = json!(history.time());
        }
        scope
    }
}

struct Observed {
    index: Index,
    sample: Sample,
    report: Value,
}

fn observe(
    anchor: &Anchor<'_>,
    probe: &Probe,
    evidence: &Evidence,
    artifact: &Entry,
    claim: &Claim<'_, '_>,
) -> std::result::Result<Observed, Issue> {
    let mut live = || claim.live();
    let index = evidence.read(probe, anchor, &mut live)?;
    let sample = probe.sample_tree(anchor.head, &mut live)?;
    let current = anchor.verify(&mut live)?;
    if current.stamp != probe.stamp {
        return Err(Issue::Identity);
    }
    let fresh = evidence.read(&current, anchor, &mut live)?;
    if !index.same(&fresh) {
        return Err(Issue::Identity);
    }
    sample.stable_check(&current, &mut live)?;
    index.recheck(&current)?;
    let report = index.report(&sample, &artifact.tree, evidence.prior.as_ref())?;
    Ok(Observed {
        index,
        sample,
        report,
    })
}

pub(super) fn compare(
    candidate: &Candidate,
    anchor: &Anchor<'_>,
    probe: &Probe,
    claim: &Claim<'_, '_>,
    ticket: &Ticket,
) -> Result<Value> {
    let evidence = candidate.index.as_ref().ok_or_else(changed)?;
    let artifact = candidate.artifact.as_ref().ok_or_else(changed)?;
    if (ticket.sample.is_some() && evidence.v3.is_none())
        || ticket.worktree != candidate.item.key
        || ticket.target != evidence.basis().target(claim.context)?
    {
        return Err(changed());
    }
    let observed = match observe(anchor, probe, evidence, artifact, claim) {
        Ok(v) => v,
        Err(issue) => return claim.reject(candidate, issue),
    };
    if let Some(history) = &evidence.v3 {
        return history::finish(candidate, history, probe, claim, ticket, observed);
    }
    let ctx = claim.context;
    // Only identity and metadata are revalidated under the writer.
    // Both complete index reads and all file bytes were inspected above.
    ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
        let now = claim.check(s)?;
        candidate.current(s, ctx.run, now, probe, &ticket.stamp)?;
        observed.sample.recheck(probe).map_err(|_| changed())?;
        observed.index.recheck(probe).map_err(|_| changed())?;
        let finished = claim.check(s)?;
        clear(s)?;
        let view = json!({"status":"indexReport","worktreeId":ticket.worktree,
            "inspection":ticket.id,"review":Value::Null,"expiresAtMs":ticket.created+TTL,
            "comparedAtMs":finished,"files":observed.sample.files,"bytes":observed.sample.bytes,
            "gitLocked":probe.locked,"previousAtMs":candidate.prior.as_ref().map(|p|p.time),
            "quarantined":true,"staging":observed.report});
        Ok(candidate.project(view, Some(observed.sample.omitted)))
    })
}
