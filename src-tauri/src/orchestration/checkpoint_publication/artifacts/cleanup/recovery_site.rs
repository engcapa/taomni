//! Re-establish the original published tree, index, private profile and
//! loose object. File and decompression work stays outside the writer.
use super::*;
use crate::orchestration::git_branch_read::retained::RecoveryBlob;

pub(super) struct Site {
    candidate: Candidate,
    probe: Probe,
    publication: String,
    stamp: String,
    archived: i64,
    pub source: String,
    pub home: files::Home,
    pub format: u8,
    pub position: u16,
}

pub(super) struct Checked {
    observed: Observed,
    pub blob: RecoveryBlob,
}

impl Site {
    pub(super) fn open(claim: &Claim<'_, '_>, key: &str) -> Result<Self> {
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
            let (format, position) = proof.recovery_slot().ok_or_else(changed)?;
            let basis = match format {
                2 => Basis::Index,
                3 => Basis::IndexV3,
                4 => Basis::IndexV4,
                _ => return Err(changed()),
            };
            let c = Candidate::load(&s, ctx.run, key, now, basis)?;
            let evidence = c.index.as_ref().ok_or_else(changed)?;
            // Only an original audited, overlapping independent version
            // qualifies. Never turn "unresolved" or a current observation
            // into an assertion about the original staged contents.
            if evidence.hold.as_deref() != Some("overlap")
                || evidence.prior.as_ref() != Some(&proof)
            {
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
        Ok(Self {
            candidate,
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
        Ok(Checked { observed, blob })
    }
}

impl Checked {
    pub(super) fn plan(&self, site: &Site, operation: &str) -> Result<Plan> {
        if !valid_token(operation) {
            return Err(changed());
        }
        let sample = &self.observed.sample;
        let content = digest(&(
            "staged.public.content.v1",
            &site.source,
            &sample.metadata,
            &sample.content,
            sample.files,
            sample.bytes,
            &self.observed.report,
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
        self.observed
            .index
            .recheck(&site.probe)
            .map_err(|_| changed())?;
        self.observed
            .sample
            .recheck(&site.probe)
            .map_err(|_| changed())?;
        self.blob.recheck(&site.probe).map_err(|_| changed())
    }
}
