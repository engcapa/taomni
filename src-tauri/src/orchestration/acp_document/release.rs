//! The writer, after draining prior ACP frames, takes one durable release
//! decision. A dropped pipe or an unconfirmed write cannot retry this file.
use super::{COMMAND, Plan, Result, Review, bound, denied, stale};
use crate::orchestration::{
    acp_peer::Pin,
    grant_lineage, launch_admission,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::params;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(in crate::orchestration) struct Attachment {
    pub block: String,
    pub admitted: Box<dyn FnOnce() -> bool + Send>,
}

pub(super) struct Release {
    id: String,
    epoch: u64,
    pin: Pin,
    claim: ClaimedDispatch,
    grant: String,
    lease: [u8; 32],
    deadline: Instant,
}

fn authority(
    s: &OrchestrationStore,
    owner: &OrchestrationService,
    claim: &ClaimedDispatch,
    now: i64,
) -> Result<(String, [u8; 32])> {
    if !owner.is_primary_writer()
        || claim.resumed
        || claim.attempt_seq != 1
        || !s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id
               WHERE t.id=?1 AND t.run_id=?2 AND d.id=?3 AND d.epoch=?4 AND d.attempt_seq=1
               AND t.active_dispatch_id=d.id AND d.agent_id=t.agent_id
               AND d.state IN ('starting','active') AND d.slot_held=1 AND d.fenced_at IS NULL)",
                params![claim.task_id, claim.run_id, claim.dispatch_id, claim.epoch],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|_| stale())?
    {
        return Err(stale());
    }
    let grant = grant_lineage::dispatch_binding(s, &claim.run_id, &claim.dispatch_id, now)?;
    let (principal, lease, _) = owner.leases.current_worker(
        owner.generation(),
        owner.instance_id(),
        &claim.dispatch_id,
        u64::try_from(claim.epoch).map_err(|_| denied())?,
        now,
    )?;
    if principal.subject != format!("worker:{}", claim.task_id)
        || principal.run_id.as_deref() != Some(claim.run_id.as_str())
    {
        return Err(denied());
    }
    Ok((grant, lease))
}

impl Release {
    fn review(&self, s: &OrchestrationStore, owner: &OrchestrationService) -> Result<Review> {
        let now = now_ms();
        if Instant::now() >= self.deadline || owner.capture_request_epoch(COMMAND)? != self.epoch {
            return Err(stale());
        }
        let (grant, lease) = authority(s, owner, &self.claim, now)?;
        if grant != self.grant || lease != self.lease {
            return Err(stale());
        }
        self.pin
            .verify_text_plan(s, &self.claim.task_id, "acp-v2")?;
        if bound(s, &self.claim.task_id)?.as_deref() != Some(&self.id) {
            return Err(stale());
        }
        let review = owner.acp_documents.lookup(&self.id, self.epoch, now)?;
        if review.plan != Plan::read(s, &self.pin, &self.claim.run_id, &self.claim.task_id, false)?
        {
            return Err(stale());
        }
        Ok(review)
    }

    pub(super) fn build(
        owner: &OrchestrationService,
        epoch: u64,
        pin: &Pin,
        claim: &ClaimedDispatch,
        objective: &str,
    ) -> Result<Option<(Self, String)>> {
        let (release, review) = {
            let s = owner.store_guard()?;
            pin.verify_text_plan(&s, &claim.task_id, "acp-v2")?;
            let Some(id) = bound(&s, &claim.task_id)? else {
                return Ok(None);
            };
            let (grant, lease) = authority(&s, owner, claim, now_ms())?;
            let release = Self {
                id,
                epoch,
                pin: pin.clone(),
                claim: claim.clone(),
                grant,
                lease,
                deadline: Instant::now() + Duration::from_secs(5),
            };
            let review = release.review(&s, owner)?;
            (release, review)
        };
        let expected: [u8; 32] = Sha256::digest(objective.as_bytes()).into();
        if review.plan.objective != expected {
            return Err(stale());
        }
        let text = review.source.read(
            &review.plan.root,
            owner.data_dir().ok_or_else(denied)?,
            epoch,
        )?;
        // One separate text block. A path, file URI or resource reference
        // would give the peer a different contract from the user's review.
        let block = json!({"untrustedPublicText":text.as_str()}).to_string();
        Ok(Some((release, block)))
    }

    pub(super) fn consume(self, owner: &OrchestrationService) -> Result<()> {
        // File I/O happens outside the writer. Re-opening must reproduce
        // exactly the bytes and identity already encoded for this frame.
        let item = owner.acp_documents.lookup(&self.id, self.epoch, now_ms())?;
        item.source.read(
            &item.plan.root,
            owner.data_dir().ok_or_else(denied)?,
            self.epoch,
        )?;
        owner.commit_admitted(COMMAND, self.epoch, |s| {
            self.review(s, owner)?;
            let now = now_ms();
            s.conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,'true',?2)",
                    params![
                        format!("acp.text.plan.v1.released.{}", self.claim.task_id),
                        now
                    ],
                )
                .map_err(|_| stale())?;
            s.append_event(
                Some(&self.claim.run_id),
                &self.claim.dispatch_id,
                self.claim.epoch,
                "dispatch.acp_document",
                &json!({"status":"releaseAuthorized","count":1}),
                now,
            )
            .map_err(|_| denied())?;
            Ok(())
        })?;
        let removed = owner
            .acp_documents
            .pending
            .lock()
            .map_err(|_| denied())?
            .remove(&self.id);
        if !removed.is_some_and(|v| v.current(now_ms(), self.epoch))
            || Instant::now() >= self.deadline
            || owner.capture_request_epoch(COMMAND)? != self.epoch
        {
            return Err(stale());
        }
        Ok(())
    }
}

pub(in crate::orchestration) fn prepare(
    peer: Option<&Pin>,
    claim: &ClaimedDispatch,
    objective: &str,
) -> Result<Option<Attachment>> {
    let Some(pin) = peer.filter(|p| p.text_only()) else {
        return Ok(None);
    };
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        let (weak, epoch) = launch_admission::model_owner()?;
        let owner = weak.upgrade().ok_or_else(denied)?;
        let Some((release, block)) = Release::build(&owner, epoch, pin, claim, objective)? else {
            return Ok(None);
        };
        let weak = Arc::downgrade(&owner);
        let admitted = Box::new(move || {
            weak.upgrade().is_some_and(|owner| {
                Pin::configured().is_ok_and(|p| p == release.pin) && release.consume(&owner).is_ok()
            })
        });
        Ok(Some(Attachment { block, admitted }))
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    Err(denied())
}
