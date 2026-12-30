//! Keep a revocable source until the guarded frame is flushed. Later
//! turns keep only the actor witness and the non-reusable disclosure.
use super::{
    Arc, AtomicBool, ClaimedDispatch, Consent, Digest, Instant, Known, OrchestrationService,
    OrchestrationStore, Ordering, Permit, Pin, Plan, Record, Result, Reviews, Serialize, Sha256,
    Weak, Zeroizing, denied, json, lease, stale,
};

#[derive(Clone, Serialize)]
pub(in crate::orchestration) struct Received {
    pub(in crate::orchestration) added: Known,
    binding: [u8; 32],
    plan_id: [u8; 32],
    #[serde(skip)]
    process: Weak<AtomicBool>,
    #[serde(skip)]
    flushed: Arc<AtomicBool>,
}

fn plan_id(plan: &Plan) -> [u8; 32] {
    Sha256::digest(
        json!([
            "taomni.acp.added-public-plan.v1",
            plan.generation,
            plan.run,
            plan.task,
            plan.root,
            plan.base,
            plan.commit,
            plan.peer,
            plan.objective
        ])
        .to_string(),
    )
    .into()
}

impl Received {
    pub(in crate::orchestration) fn authorized(
        &self,
        s: &OrchestrationStore,
        pin: &Pin,
        claim: &ClaimedDispatch,
    ) -> bool {
        Plan::read(s, pin, &claim.run_id, &claim.task_id, false)
            .is_ok_and(|p| plan_id(&p) == self.plan_id)
    }

    pub(in crate::orchestration) fn same_pending(
        &self,
        other: &Self,
        process: &Arc<AtomicBool>,
        epoch: i64,
    ) -> bool {
        self.added.turn == epoch
            && self.added == other.added
            && self.binding == other.binding
            && !self.flushed.load(Ordering::Acquire)
            && Arc::ptr_eq(&self.flushed, &other.flushed)
            && self.process.ptr_eq(&Arc::downgrade(process))
            && !process.load(Ordering::Acquire)
    }
    pub(in crate::orchestration) fn current(&self, process: &Arc<AtomicBool>, epoch: i64) -> bool {
        self.added.turn <= epoch
            && self.flushed.load(Ordering::Acquire)
            && self.process.ptr_eq(&Arc::downgrade(process))
            && !process.load(Ordering::Acquire)
    }

    // Called only after begin_checked receives writer success. A response
    // from the same turn is independently required by Source::verify_turn.
    pub(in crate::orchestration) fn flushed(&self) {
        self.flushed.store(true, Ordering::Release);
    }
}

pub(in crate::orchestration) struct Delivery {
    reviews: Weak<Reviews>,
    pub(in crate::orchestration) receipt: Received,
    pub(in crate::orchestration) expires: i64,
    pub(in crate::orchestration) deadline: Instant,
}

impl Drop for Delivery {
    fn drop(&mut self) {
        if let Some(slots) = self.reviews.upgrade() {
            slots.turns.remove(&self.receipt.added.release);
        }
    }
}

impl Permit {
    pub(in crate::orchestration) fn consume(
        &self,
        owner: &OrchestrationService,
        consent: &Consent,
    ) -> Result<Delivery> {
        let Consent::Add {
            added,
            digest,
            confirmed: true,
        } = consent
        else {
            return Err(denied());
        };
        let reviews = &owner.acp_documents;
        let record = {
            let mut slots = reviews.turns.entries.lock().map_err(|_| denied())?;
            let record = slots.get_mut(&added.release).ok_or_else(stale)?;
            if record.queued
                || &record.known != added
                || record.file.digest != *digest
                || !record.scope.matches(self, owner)
            {
                return Err(stale());
            }
            record.queued = true;
            record.clone()
        };
        // Once consumed, failure and rollback never return a usable grant.
        // No plaintext hash is emitted to the audit log.
        let binding = Sha256::digest(
            json!([
                "taomni.acp.added-public-text.v1",
                added,
                digest,
                record.file.identity,
                record.file.root_id,
                record.scope.lease,
                record.scope.prior
            ])
            .to_string(),
        );
        let delivery = Delivery {
            reviews: Arc::downgrade(reviews),
            receipt: Received {
                added: added.clone(),
                binding: binding.into(),
                plan_id: plan_id(&record.scope.plan),
                process: record.scope.process.clone(),
                flushed: Arc::new(AtomicBool::new(false)),
            },
            deadline: record.scope.deadline,
            expires: record.scope.expires,
        };
        let body = record.file.read_bounded(
            &self.plan.root,
            owner.data_dir().ok_or_else(denied)?,
            self.vault,
            super::LIMIT,
        )?;
        if body.len() != added.bytes || !record.scope.matches(self, owner) {
            return Err(stale());
        }
        Ok(delivery)
    }
}

impl Delivery {
    fn load(
        &self,
        owner: &OrchestrationService,
        claim: &ClaimedDispatch,
        process: &Arc<AtomicBool>,
    ) -> Result<Record> {
        if !self.reviews.ptr_eq(&Arc::downgrade(&owner.acp_documents))
            || self.receipt.flushed.load(Ordering::Acquire)
            || claim.attempt_seq != 1
            || !claim.resumed
            || claim.epoch != self.receipt.added.turn
            || !self.receipt.process.ptr_eq(&Arc::downgrade(process))
        {
            return Err(stale());
        }
        let slots = owner
            .acp_documents
            .turns
            .entries
            .lock()
            .map_err(|_| denied())?;
        let r = slots.get(&self.receipt.added.release).ok_or_else(stale)?;
        if !r.queued
            || r.known != self.receipt.added
            || !r.scope.valid(owner)
            || r.scope.plan.run != claim.run_id
            || r.scope.plan.task != claim.task_id
            || r.scope.dispatch != claim.dispatch_id
            || r.scope.next != claim.epoch
        {
            return Err(stale());
        }
        Ok(r.clone())
    }

    fn current(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        c: &ClaimedDispatch,
        pin: &Pin,
        process: &Arc<AtomicBool>,
        expected: &[u8; 32],
    ) -> Result<Zeroizing<String>> {
        let r = self.load(owner, c, process)?;
        let scope = &r.scope;
        if scope.lease == *expected
            || lease(owner, c)? != *expected
            || scope.plan != Plan::read(s, pin, &c.run_id, &c.task_id, false)?
        {
            return Err(stale());
        }
        let body = r.file.read_bounded(
            scope.root(),
            owner.data_dir().ok_or_else(denied)?,
            scope.vault,
            super::LIMIT,
        )?;
        if body.len() != r.known.bytes
            || lease(owner, c)? != *expected
            || !scope.valid(owner)
            || self.load(owner, c, process).is_err()
        {
            return Err(stale());
        }
        Ok(body)
    }

    // Consume the staged body once. Each subsequent writer poll must
    // independently re-open and verify that exact original approved file.
    pub(in crate::orchestration) fn release(
        self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        c: &ClaimedDispatch,
        pin: &Pin,
        process: &Arc<AtomicBool>,
    ) -> Result<(Zeroizing<String>, Frame)> {
        let renewed = lease(owner, c)?;
        let body = self.current(owner, s, c, pin, process, &renewed)?;
        let block = Zeroizing::new(json!({"untrustedPublicText":body.as_str()}).to_string());
        Ok((
            block,
            Frame {
                delivery: self,
                renewed,
            },
        ))
    }
}

pub(in crate::orchestration) struct Frame {
    delivery: Delivery,
    renewed: [u8; 32],
}

impl Frame {
    pub(in crate::orchestration) fn check(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        c: &ClaimedDispatch,
        pin: &Pin,
        process: &Arc<AtomicBool>,
    ) -> bool {
        self.delivery
            .current(owner, s, c, pin, process, &self.renewed)
            .is_ok()
    }
}
