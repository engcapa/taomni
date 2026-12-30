//! A separate read-only decision. No retention, registration, cleanup,
//! stage replacement or file restoration operation accepts this ticket.
use super::*;
use crate::orchestration::{
    artifact_retirement::staging,
    git_branch_read::retained::{Index, IndexWitness, MAX_INDEX_BYTES},
};

#[derive(Serialize, PartialEq, Eq)]
pub(super) struct Evidence {
    prior: Option<IndexWitness>,
    hold: Option<String>,
}

impl Evidence {
    pub(super) fn load(
        s: &OrchestrationStore,
        candidate: &Candidate,
        hold: Option<String>,
    ) -> Result<Self> {
        let artifact = candidate.artifact.as_ref().ok_or_else(changed)?;
        let prior = staging::load(s, artifact)?;
        if let Some(proof) = &prior
            && !proof.valid(&candidate.anchor()).map_err(|_| changed())?
        {
            return Err(changed());
        }
        Ok(Self { prior, hold })
    }

    pub(super) fn scope(&self) -> Value {
        json!({"recorded":self.prior.is_some(),"hold":self.hold,"limitBytes":MAX_INDEX_BYTES})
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
    let index = probe.read_index(anchor, &mut live)?;
    let sample = probe.sample_tree(anchor.head, &mut live)?;
    let current = anchor.verify(&mut live)?;
    if current.stamp != probe.stamp {
        return Err(Issue::Identity);
    }
    let fresh = current.read_index(anchor, &mut live)?;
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
    if ticket.sample.is_some()
        || ticket.worktree != candidate.item.key
        || ticket.target != Basis::Index.target(claim.context)?
    {
        return Err(changed());
    }
    let observed = match observe(anchor, probe, evidence, artifact, claim) {
        Ok(v) => v,
        Err(issue) => return claim.reject(candidate, issue),
    };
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
