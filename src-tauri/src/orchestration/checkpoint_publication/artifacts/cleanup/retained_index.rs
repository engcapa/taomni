//! V2 stays read-only. V3 and v4 verification receipts need a distinct
//! owner decision. Neither can authorize restoration or cleanup.
use super::*;
use crate::orchestration::{
    artifact_retirement::staging,
    git_branch_read::retained::{Index, IndexWitness, MAX_INDEX_BYTES},
};

#[path = "index_observation.rs"]
mod history;
#[path = "recovery.rs"]
pub(in super::super) mod recovery;

// The owner must return precisely the ordered, redacted entries that
// were shown. There is no unchecked caller-supplied name or object ID.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct ReviewedEntry {
    position: u16,
    role: Role,
    state: State,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Role {
    Ordinary,
    Skipped,
    Intent,
    Disk,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum State {
    Unchanged,
    ContentOnly,
    ModeOnly,
    ContentAndMode,
    IndexOnly,
    Present,
    Missing,
    DiskOnly,
}

#[derive(Serialize, PartialEq, Eq)]
pub(super) struct Evidence {
    prior: Option<IndexWitness>,
    hold: Option<String>,
    // Omitted for v2. Preserve the old evidence shape and fingerprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    v3: Option<history::History>,
    #[serde(skip_serializing_if = "Option::is_none")]
    v4: Option<history::History>,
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
        // No mixed owner operation is implemented in this publication
        // slice. Reject even a valid new receipt before any projection.
        if prior.as_ref().is_some_and(IndexWitness::mixed_conflicts) {
            return Err(changed());
        }
        // Explicit mode is required even for a valid canonical new REF
        // receipt. Old scopes and missing/older proof cannot fall through.
        if prior.as_ref().is_some_and(IndexWitness::ref_conflicts)
            != (basis == Basis::PackedRefConflicts)
        {
            return Err(changed());
        }
        if matches!(
            basis,
            Basis::Conflicts
                | Basis::PackedConflicts
                | Basis::PackedOfsConflicts
                | Basis::PackedRefConflicts
        ) {
            let proof = prior
                .as_ref()
                .filter(|p| {
                    p.conflicted()
                        && match basis {
                            Basis::Conflicts => !p.packed_conflicts() && !p.ofs_conflicts(),
                            Basis::PackedConflicts => p.packed_conflicts() && !p.ofs_conflicts(),
                            Basis::PackedOfsConflicts => p.packed_conflicts() && p.ofs_conflicts(),
                            Basis::PackedRefConflicts => {
                                p.ref_receipt_ready() && p.packed_conflicts() && !p.ofs_conflicts()
                            }
                            _ => false,
                        }
                })
                .ok_or_else(changed)?;
            if hold.as_deref() != Some("unresolved")
                || candidate.prior.is_some()
                || !proof.valid(&candidate.anchor()).map_err(|_| changed())?
            {
                return Err(changed());
            }
            return Ok(Self {
                prior,
                hold,
                v3: None,
                v4: None,
            });
        }
        if let Some(proof) = &prior
            && (proof.conflicted()
                || proof.v3() != (basis == Basis::IndexV3)
                || proof.v4() != (basis == Basis::IndexV4)
                || !proof.valid(&candidate.anchor()).map_err(|_| changed())?)
        {
            return Err(changed());
        }
        let load_history = |version| history::load(s, candidate, prior.as_ref(), now, version);
        let (v3, v4) = match basis {
            Basis::Index => (None, None),
            Basis::IndexV3 => (Some(load_history(history::V3)?), None),
            Basis::IndexV4 => (None, Some(load_history(history::V4)?)),
            _ => return Err(changed()),
        };
        Ok(Self {
            prior,
            hold,
            v3,
            v4,
        })
    }

    pub(super) fn basis(&self) -> Basis {
        if self.prior.as_ref().is_some_and(IndexWitness::ref_conflicts) {
            Basis::PackedRefConflicts
        } else if self.prior.as_ref().is_some_and(IndexWitness::ofs_conflicts) {
            Basis::PackedOfsConflicts
        } else if self
            .prior
            .as_ref()
            .is_some_and(IndexWitness::packed_conflicts)
        {
            Basis::PackedConflicts
        } else if self.prior.as_ref().is_some_and(IndexWitness::conflicted) {
            Basis::Conflicts
        } else if self.v4.is_some() {
            Basis::IndexV4
        } else if self.v3.is_some() {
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
        if self.v4.is_some() {
            probe.read_index_v4(anchor, live)
        } else if self.v3.is_some() {
            probe.read_index_v3(anchor, live)
        } else {
            probe.read_index(anchor, live)
        }
    }

    pub(super) fn scope(&self) -> Value {
        let mut scope =
            json!({"recorded":self.prior.is_some(),"hold":self.hold,"limitBytes":MAX_INDEX_BYTES});
        if let Some(details) = self.prior.as_ref().and_then(IndexWitness::conflict_scope) {
            scope["conflicts"] = details;
        }
        if let Some(history) = self.v3.as_ref().or(self.v4.as_ref()) {
            scope["format"] = json!(if self.v4.is_some() { 4 } else { 3 });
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
    reviewed: Option<&[ReviewedEntry]>,
) -> Result<Value> {
    let evidence = candidate.index.as_ref().ok_or_else(changed)?;
    let artifact = candidate.artifact.as_ref().ok_or_else(changed)?;
    if (ticket.sample.is_some() && evidence.v3.is_none() && evidence.v4.is_none())
        || ticket.worktree != candidate.item.key
        || ticket.target != evidence.basis().target(claim.context)?
    {
        return Err(changed());
    }
    let observed = match observe(anchor, probe, evidence, artifact, claim) {
        Ok(v) => v,
        Err(issue) => return claim.reject(candidate, issue),
    };
    if let Some(approved) = reviewed
        && (evidence.v4.is_none() || observed.report.get("details") != Some(&json!(approved)))
    {
        return Err(changed());
    }
    if let Some(history) = evidence.v3.as_ref().or(evidence.v4.as_ref()) {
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

pub(super) fn inspect_ofs_origin(
    candidate: &Candidate,
    probe: &Probe,
    check: &mut impl FnMut() -> bool,
) -> std::result::Result<crate::orchestration::git_branch_read::retained::CheckedOfsOrigin, Issue> {
    let origin = candidate.index.as_ref().ok_or(Issue::Identity)?;
    let prior = origin.prior.as_ref().ok_or(Issue::Identity)?;
    let artifact = candidate.artifact.as_ref().ok_or(Issue::Identity)?;
    if origin.basis() != Basis::PackedOfsConflicts {
        return Err(Issue::Identity);
    }
    probe.inspect_ofs_origin(
        &candidate.anchor(),
        prior,
        &artifact.reference,
        &artifact.tree,
        check,
    )
}

pub(super) fn inspect_ref_origin(
    candidate: &Candidate,
    probe: &Probe,
    check: &mut impl FnMut() -> bool,
) -> std::result::Result<crate::orchestration::git_branch_read::retained::CheckedRefOrigin, Issue> {
    let origin = candidate.index.as_ref().ok_or(Issue::Identity)?;
    let prior = origin.prior.as_ref().ok_or(Issue::Identity)?;
    let artifact = candidate.artifact.as_ref().ok_or(Issue::Identity)?;
    if origin.basis() != Basis::PackedRefConflicts || !prior.ref_receipt_ready() {
        return Err(Issue::Identity);
    }
    probe.inspect_ref_origin(
        &candidate.anchor(),
        prior,
        &artifact.reference,
        &artifact.tree,
        check,
    )
}

// Explicit new REF owner scope only. Old compare_conflicts never accepts
// REF, even if a caller could forge an old mode or generic ticket shape.
pub(super) fn compare_ref(
    candidate: &Candidate,
    anchor: &Anchor<'_>,
    probe: &Probe,
    claim: &Claim<'_, '_>,
    ticket: &Ticket,
) -> Result<Value> {
    let evidence = candidate.index.as_ref().ok_or_else(changed)?;
    let artifact = candidate.artifact.as_ref().ok_or_else(changed)?;
    let prior = evidence.prior.as_ref().ok_or_else(changed)?;
    let ctx = claim.context;
    if claim.basis != Basis::PackedRefConflicts
        || evidence.basis() != Basis::PackedRefConflicts
        || !prior.ref_receipt_ready()
        || ticket.sample.is_some()
        || ticket.worktree != candidate.item.key
        || ticket.target != Basis::PackedRefConflicts.target(ctx)?
    {
        return Err(changed());
    }
    let measured = match probe.verify_ref_conflicts(
        anchor,
        prior,
        &artifact.reference,
        &artifact.tree,
        &mut || claim.live(),
    ) {
        Ok(v) => v,
        Err(issue) => return claim.reject(candidate, issue),
    };
    claim.commit(|s| {
        let now = claim.check(s)?;
        candidate.current(s, ctx.run, now, probe, &ticket.stamp)?;
        measured.recheck(probe).map_err(|_| changed())?;
        let finished = claim.check(s)?;
        let sample = &measured.sample;
        let response = candidate.project(json!({
            "status":"conflictsReport","worktreeId":ticket.worktree,
            "inspection":ticket.id,"review":Value::Null,"expiresAtMs":ticket.created+TTL,
            "comparedAtMs":finished,"files":sample.files,"bytes":sample.bytes,"gitLocked":probe.locked,
            "previousAtMs":Value::Null,"quarantined":true,"entries":measured.details
        }),Some(0));
        // The dedicated commit helper pins the exact owner and epoch
        // through SQLite COMMIT, and rechecks this original monotonic
        // lifetime at the final guard boundary. No body or paths projected.
        clear(s)?;
        Ok(response)
    })
}

// Current comparison only. The independent capture is mandatory and
// no observation, object lookup token or further decision is returned.
pub(super) fn compare_conflicts(
    candidate: &Candidate,
    anchor: &Anchor<'_>,
    probe: &Probe,
    claim: &Claim<'_, '_>,
    ticket: &Ticket,
) -> Result<Value> {
    let evidence = candidate.index.as_ref().ok_or_else(changed)?;
    let artifact = candidate.artifact.as_ref().ok_or_else(changed)?;
    let prior = evidence.prior.as_ref().ok_or_else(changed)?;
    let ctx = claim.context;
    let basis = evidence.basis();
    if ticket.sample.is_some()
        || ticket.worktree != candidate.item.key
        || !matches!(
            basis,
            Basis::Conflicts | Basis::PackedConflicts | Basis::PackedOfsConflicts
        )
        || ticket.target != basis.target(ctx)?
    {
        return Err(changed());
    }
    let result = match basis {
        Basis::Conflicts => probe.verify_conflicts(
            anchor,
            prior,
            &artifact.reference,
            &artifact.tree,
            &mut || claim.live(),
        ),
        Basis::PackedConflicts => probe.verify_packed_conflicts(
            anchor,
            prior,
            &artifact.reference,
            &artifact.tree,
            &mut || claim.live(),
        ),
        Basis::PackedOfsConflicts => probe.verify_ofs_conflicts(
            anchor,
            prior,
            &artifact.reference,
            &artifact.tree,
            &mut || claim.live(),
        ),
        _ => return Err(changed()),
    };
    let measured = match result {
        Ok(v) => v,
        Err(issue) => return claim.reject(candidate, issue),
    };
    claim.commit(|s|{
        let now=claim.check(s)?;
        candidate.current(s,ctx.run,now,probe,&ticket.stamp)?;
        measured.recheck(probe).map_err(|_| changed())?;
        let finished=claim.check(s)?;
        let sub=ctx.index_owner.ok_or_else(changed)?;
        let sample=&measured.sample;
        let response=candidate.project(json!({
            "status":"conflictsReport","worktreeId":ticket.worktree,
            "inspection":ticket.id,"review":Value::Null,"expiresAtMs":ticket.created+TTL,
            "comparedAtMs":finished,"files":sample.files,"bytes":sample.bytes,"gitLocked":probe.locked,
            "previousAtMs":Value::Null,"quarantined":true,"entries":measured.details
        }),Some(0));
        ctx.service.with_owner_subscription(sub,||{
            if !(ticket.created..ticket.created.saturating_add(TTL)).contains(&now_ms()) {
                return Err(changed())
            }
            clear(s)?;
            Ok(response)
        })
    })
}
