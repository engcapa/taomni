//! Re-establish the original published tree, index, private profile and
//! loose object. File and decompression work stays outside the writer.
use super::*;
use crate::orchestration::git_branch_read::retained::{RecoveryBlob, VerifiedConflicts};

pub(super) struct Site {
    candidate: Candidate,
    probe: Probe,
    publication: String,
    stamp: String,
    archived: i64,
    side: Option<ConflictSide>,
    pub source: String,
    pub home: files::Home,
    pub format: u8,
    pub position: u16,
}

enum Observation {
    Stage(Observed),
    Conflict(VerifiedConflicts),
}
pub(super) struct Checked {
    observed: Observation,
    pub blob: RecoveryBlob,
}

impl Site {
    pub(super) fn slot(&self) -> ledger::Slot<'_> {
        ledger::Slot {
            tree: &self.candidate.item.key,
            side: self.side,
        }
    }

    pub(super) fn open(
        claim: &Claim<'_, '_>,
        key: &str,
        side: Option<ConflictSide>,
    ) -> Result<Self> {
        let ctx = claim.context;
        let (candidate, archived, format, position) = {
            let s = ctx.service.store_guard()?;
            let now = claim.check(&s)?;
            let archived = owned(&s, ctx.run, now)?;
            let artifact = Entry::retained(&s, key)?;
            if artifact.run != ctx.run || !artifact.dirty || artifact.preserved > archived {
                return Err(changed());
            }
            let proof = staging::load(&s, &artifact)?.ok_or_else(changed)?;
            let (format, position, basis, hold) = if let Some(part) = side {
                let (format, position) = proof.conflict_slot(part).ok_or_else(changed)?;
                (format, position, Basis::Conflicts, "unresolved")
            } else {
                let (format, position) = proof.recovery_slot().ok_or_else(changed)?;
                let basis = match format {
                    2 => Basis::Index,
                    3 => Basis::IndexV3,
                    4 => Basis::IndexV4,
                    _ => return Err(changed()),
                };
                (format, position, basis, "overlap")
            };
            let c = Candidate::load(&s, ctx.run, key, now, basis)?;
            let evidence = c.index.as_ref().ok_or_else(changed)?;
            // An unresolved hold may only enter through the separate
            // conflict route with its own original compressed witness.
            if evidence.hold.as_deref() != Some(hold) || evidence.prior.as_ref() != Some(&proof) {
                return Err(changed());
            }
            (c, archived, format, position)
        };
        let probe = candidate
            .anchor()
            .verify(&mut || claim.live())
            .map_err(|_| changed())?;
        if probe.locked {
            return Err(changed());
        }
        let publication = candidate
            .witness(&probe)
            .map_err(|_| changed())?
            .ok_or_else(changed)?;
        let stamp = candidate.stamp(&probe)?;
        let home = files::Home::pin(ctx, &candidate)?;
        let source = digest(&(
            "staged.public.owner.v1",
            &candidate.generation,
            &candidate.run,
            &candidate.item.key,
            &candidate.item.stamp,
            &candidate.artifact,
            &candidate.index.as_ref().ok_or_else(changed)?.prior,
            archived,
            &publication,
            &home.binding,
        ))?;
        let source = match side {
            Some(part) => digest(&("conflict.public.owner.v1", source, part, position))?,
            None => source,
        };
        Ok(Self {
            candidate,
            side,
            probe,
            publication,
            stamp,
            archived,
            source,
            home,
            format,
            position,
        })
    }

    pub(super) fn challenge(
        &self,
        created: i64,
        previous: Option<&ledger::Record>,
    ) -> Result<String> {
        digest(&(
            "staged.public.review.v1",
            created,
            &self.source,
            &self.stamp,
            previous,
        ))
    }

    pub(super) fn provenance(&self) -> Result<(&str, &str, i64)> {
        let item = &self.candidate.item;
        let published = self.candidate.artifact.as_ref().ok_or_else(changed)?;
        Ok((&item.task, &item.dispatch, published.preserved))
    }

    pub(super) fn scope(&self, ticket: &Approval) -> Result<Value> {
        let c = &self.candidate;
        let a = c.artifact.as_ref().ok_or_else(changed)?;
        Ok(json!({
            "status":"scope","worktreeId":c.item.key,"taskId":c.item.task,"dispatchId":c.item.dispatch,
            "format": self.format, "position":self.position, "stored":ticket.stored,
            "review":ticket.id, "expiresAtMs":ticket.created+TTL,
            "preservedAtMs":a.preserved,"limitBytes":8192,"quarantined":true
        }))
    }

    pub(super) fn current(
        &self,
        s: &OrchestrationStore,
        claim: &Claim<'_, '_>,
        now: i64,
    ) -> Result<()> {
        if self.archived != owned(s, claim.context.run, now)? {
            return Err(changed());
        }
        self.home.check()?;
        self.candidate
            .current(s, claim.context.run, now, &self.probe, &self.stamp)
    }

    pub(super) fn read(&self, claim: &Claim<'_, '_>) -> Result<Checked> {
        let c = &self.candidate;
        let a = c.artifact.as_ref().ok_or_else(changed)?;
        let proof = c.index.as_ref().ok_or_else(changed)?;
        if let Some(part) = self.side {
            let prior = proof.prior.as_ref().ok_or_else(changed)?;
            let observed = self
                .probe
                .verify_conflicts(&c.anchor(), prior, &a.reference, &a.tree, &mut || {
                    claim.live()
                })
                .map_err(|_| changed())?;
            let blob = observed
                .recover_side(
                    &self.probe,
                    prior,
                    &self.publication,
                    part,
                    claim.context.epoch,
                    &mut || claim.live(),
                )
                .map_err(|_| changed())?;
            if !claim.live() {
                return Err(changed());
            }
            return Ok(Checked {
                observed: Observation::Conflict(observed),
                blob,
            });
        }
        let observed = observe(&c.anchor(), &self.probe, proof, a, claim).map_err(|_| changed())?;
        if observed.report["original"] != "exact"
            || observed.report["diskMatchesPublished"] != true
            || observed.sample.tree.as_deref() != Some(a.tree.as_str())
            || observed.sample.omitted != 0
        {
            return Err(changed());
        }
        let blob = observed
            .index
            .recover_public(
                &self.probe,
                proof.prior.as_ref().ok_or_else(changed)?,
                &self.publication,
                &observed.sample,
                claim.context.epoch,
                &mut || claim.live(),
            )
            .map_err(|_| changed())?;
        if !claim.live() {
            return Err(changed());
        }
        Ok(Checked {
            observed: Observation::Stage(observed),
            blob,
        })
    }
}

impl Checked {
    pub(super) fn plan(&self, site: &Site, operation: &str) -> Result<Plan> {
        if !valid_token(operation) {
            return Err(changed());
        }
        let (sample, report) = match (&self.observed, site.side) {
            (Observation::Stage(observed), None) => (&observed.sample, &observed.report),
            (Observation::Conflict(observed), Some(_)) => (&observed.sample, &observed.details),
            _ => return Err(changed()),
        };
        let content = digest(&(
            "staged.public.content.v1",
            &site.source,
            &sample.metadata,
            &sample.content,
            sample.files,
            sample.bytes,
            report,
            self.blob.only_staged,
            hex::encode(Sha256::digest(self.blob.text.as_bytes())),
        ))?;
        Ok(Plan {
            operation: operation.to_owned(),
            content,
            bytes: self.blob.text.len(),
            only_staged: self.blob.only_staged,
        })
    }

    pub(super) fn recheck(&self, site: &Site) -> Result<()> {
        let active = site.candidate.anchor().open().map_err(|_| changed())?;
        if active.stamp != site.probe.stamp
            || site
                .candidate
                .witness(&active)
                .map_err(|_| changed())?
                .as_deref()
                != Some(site.publication.as_str())
        {
            return Err(changed());
        }
        match (&self.observed, site.side) {
            (Observation::Stage(observed), None) => {
                observed.index.recheck(&site.probe).map_err(|_| changed())?;
                observed
                    .sample
                    .recheck(&site.probe)
                    .map_err(|_| changed())?;
            }
            (Observation::Conflict(observed), Some(_)) => {
                observed.recheck(&site.probe).map_err(|_| changed())?
            }
            _ => return Err(changed()),
        }
        self.blob.recheck(&site.probe).map_err(|_| changed())
    }
}
