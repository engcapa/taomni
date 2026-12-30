//! The writer, after draining prior ACP frames, takes one durable release
//! decision. A dropped pipe or an unconfirmed write cannot retry this file.
use super::{COMMAND, Plan, Result, Review, bound, denied, stale};
use crate::orchestration::{
    acp_actor::AcpActor,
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
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(in crate::orchestration) struct WorkspacePrelude {
    pub bytes: zeroize::Zeroizing<Vec<u8>>,
    pub live: Arc<AtomicBool>,
}

pub(in crate::orchestration) struct Attachment {
    pub block: String,
    pub prelude: Option<WorkspacePrelude>,
    pub write_check: Option<Box<dyn Fn() -> bool + Send + Sync>>,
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
    pub(super) snapshot: Option<zeroize::Zeroizing<Vec<u8>>>,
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
        let (mut release, review) = {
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
                snapshot: None,
                deadline: Instant::now() + Duration::from_secs(5),
            };
            let review = release.review(&s, owner)?;
            (release, review)
        };
        let expected: [u8; 32] = Sha256::digest(objective.as_bytes()).into();
        if review.plan.objective != expected {
            return Err(stale());
        }
        let frame = review.source.frame(
            &review.plan.root,
            owner.data_dir().ok_or_else(denied)?,
            epoch,
            pin.mac_workspace(),
        )?;
        if pin.workspace_snapshot() != frame.snapshot.is_some() {
            return Err(stale());
        }
        release.snapshot = frame.snapshot;
        // The Linux transport has no attached file or WASI descriptor. It
        // accepts just the canonical numbered text in the initial prompt.
        let block = if pin.linux_workspace() {
            let bytes = release.snapshot.as_deref().ok_or_else(stale)?;
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Inline<'a> {
                version: u8,
                #[serde(borrow)]
                entries: &'a serde_json::value::RawValue,
            }
            let inline: Inline<'_> =
                serde_json::from_slice(bytes.as_slice()).map_err(|_| stale())?;
            if inline.version != 1 || !inline.entries.get().starts_with('[') {
                return Err(stale());
            }
            format!("{{\"untrustedPublicWorkspace\":{}}}", inline.entries.get())
        } else {
            frame.block
        };
        Ok(Some((release, block)))
    }

    #[cfg(test)]
    pub(super) fn consume(self, owner: &OrchestrationService) -> Result<()> {
        self.commit(owner, &AtomicBool::new(true), None)
    }

    // The snapshot is prepared privately before this callback. The durable
    // release intent must win before any grant or prompt can leave the host.
    #[cfg(test)]
    pub(super) fn commit(
        &self,
        owner: &OrchestrationService,
        live: &AtomicBool,
        publish: Option<&mut dyn FnMut() -> bool>,
    ) -> Result<()> {
        self.commit_recorded(owner, live, publish).map(drop)
    }

    pub(super) fn commit_recorded(
        &self,
        owner: &OrchestrationService,
        live: &AtomicBool,
        publish: Option<&mut dyn FnMut() -> bool>,
    ) -> Result<super::Original> {
        if self.snapshot.is_some() != publish.is_some()
            || self.pin.workspace_snapshot() != publish.is_some()
            || !live.load(Ordering::Acquire)
        {
            return Err(stale());
        }
        let item = owner.acp_documents.lookup(&self.id, self.epoch, now_ms())?;
        let profile = owner.data_dir().ok_or_else(denied)?;
        if let Some(bytes) = &self.snapshot {
            let fresh = item.source.frame(
                &item.plan.root,
                profile,
                self.epoch,
                self.pin.mac_workspace(),
            )?;
            if !fresh
                .snapshot
                .as_ref()
                .is_some_and(|v| v.as_slice() == bytes.as_slice())
            {
                return Err(stale());
            }
        } else {
            item.source.verify(&item.plan.root, profile, self.epoch)?;
        }
        let release_key = format!("acp.text.plan.v1.released.{}", self.claim.task_id);
        let (recorded, original) = owner.commit_admitted(COMMAND, self.epoch, |s| {
            self.review(s, owner)?;
            let now = now_ms();
            if !live.load(Ordering::Acquire) || !item.current(now, self.epoch) {
                return Err(stale());
            }
            s.conn
                .execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,'true',?2)",
                    params![release_key, now],
                )
                .map_err(|_| stale())?;
            let mut event = json!({"status":"releaseAuthorized","count":item.source.count()});
            if self.snapshot.is_some() {
                event["readOnlySnapshot"] = json!(true);
            }
            let sequence = s
                .append_event(
                    Some(&self.claim.run_id),
                    &self.claim.dispatch_id,
                    self.claim.epoch,
                    "dispatch.acp_document",
                    &event,
                    now,
                )
                .map_err(|_| denied())?;
            let origin = super::Original::record(
                s,
                owner,
                &self.claim,
                &self.pin,
                &self.id,
                sequence,
                now,
                item.source.count(),
            )?;
            Ok((now, origin))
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
            || !live.load(Ordering::Acquire)
        {
            return Err(stale());
        }
        if let Some(grant_file) = publish {
            // Recheck the same writer, current lease, plan, dispatch and
            // grant after committing. Only the final access switch occurs under
            // these guards. A failed grant never opens another attempt.
            let s = owner.store_guard()?;
            let (grant, lease) = authority(&s, owner, &self.claim, now_ms())?;
            self.pin
                .verify_text_plan(&s, &self.claim.task_id, "acp-v2")?;
            if grant!=self.grant || lease!=self.lease
                || bound(&s,&self.claim.task_id)?.as_deref()!=Some(&self.id)
                || item.plan!=Plan::read(&s,&self.pin,&self.claim.run_id,&self.claim.task_id,false)?
                || !s.conn.query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json='true' AND updated_at=?2)",
                   params![release_key,recorded],|r|r.get::<_,bool>(0)).map_err(|_|stale())? {
                return Err(stale());
            }
            let _guard = owner.authority_guard(COMMAND, self.epoch)?;
            if !live.load(Ordering::Acquire)
                || Instant::now() >= self.deadline
                || !item.current(now_ms(), self.epoch)
                || !grant_file()
            {
                return Err(stale());
            }
        }
        Ok(original)
    }
}

pub(in crate::orchestration) fn prepare(
    peer: &Arc<AcpActor>,
    claim: &ClaimedDispatch,
    objective: &str,
    live: Arc<AtomicBool>,
) -> Result<Option<Attachment>> {
    let Some(pin) = peer.peer_pin.as_ref().filter(|p| p.text_only()) else {
        return Ok(None);
    };
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        let (weak, epoch) = launch_admission::model_owner()?;
        let owner = weak.upgrade().ok_or_else(denied)?;
        let Some((release, block)) = Release::build(&owner, epoch, pin, claim, objective)? else {
            return Ok(None);
        };
        let release = Arc::new(release);
        let write_check = release.delivery_check(&owner, peer, &live)?;
        let weak = Arc::downgrade(&owner);
        let prelude = if pin.mac_workspace() {
            release.snapshot.clone().map(|bytes| WorkspacePrelude {
                bytes,
                live: live.clone(),
            })
        } else {
            None
        };
        let actor = Arc::downgrade(peer);
        let admitted = Box::new(move || {
            let Some(owner) = weak.upgrade() else {
                return false;
            };
            if !live.load(Ordering::Acquire) || !Pin::configured().is_ok_and(|p| p == release.pin) {
                return false;
            }
            let Some(peer) = actor.upgrade() else {
                return false;
            };
            if peer.initial_material.get().is_some() {
                return false;
            }
            let remember = |grant: Option<&mut dyn FnMut() -> bool>| {
                release
                    .commit_recorded(&owner, &live, grant)
                    .is_ok_and(|record| peer.initial_material.set(Arc::new(record)).is_ok())
            };
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            if let Some(bytes) = &release.snapshot {
                return peer.publish_snapshot(
                    &owner,
                    &release.pin,
                    &release.claim,
                    bytes.as_slice(),
                    |grant| remember(Some(grant)),
                );
            }
            remember(None)
        });
        Ok(Some(Attachment {
            block,
            prelude,
            write_check,
            admitted,
        }))
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    Err(denied())
}

impl Release {
    // Every blocked Linux write, including the last JSON delimiter, rechecks
    // the exact committed origin, grant, lease, peer, files and dispatch.
    // This callback retains no desktop window or running process.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn delivery_check(
        self: &Arc<Self>,
        owner: &Arc<OrchestrationService>,
        peer: &Arc<AcpActor>,
        live: &Arc<AtomicBool>,
    ) -> Result<Option<Box<dyn Fn() -> bool + Send + Sync>>> {
        if !self.pin.linux_workspace() {
            return Ok(None);
        }
        #[cfg(target_os = "linux")]
        {
            let review = owner.acp_documents.lookup(&self.id, self.epoch, now_ms())?;
            let release = self.clone();
            let actor = Arc::downgrade(peer);
            let owner = Arc::downgrade(owner);
            let live = live.clone();
            Ok(Some(Box::new(move || {
                let (Some(owner), Some(actor)) = (owner.upgrade(), actor.upgrade()) else {
                    return false;
                };
                let Some(origin) = actor.initial_material.get() else {
                    return false;
                };
                live.load(Ordering::Acquire)
                    && actor.linux_snapshot_writable(&owner, &release.pin, &release.claim)
                    && release
                        .verify_committed(&owner, &review, origin, &live)
                        .is_ok()
            })))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (owner, peer, live);
            Err(denied())
        }
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn verify_committed(
        &self,
        owner: &OrchestrationService,
        review: &Review,
        original: &super::Original,
        live: &AtomicBool,
    ) -> Result<()> {
        if !self.pin.linux_workspace()
            || !live.load(Ordering::Acquire)
            || Instant::now() >= self.deadline
            || owner.capture_request_epoch(COMMAND)? != self.epoch
            || !review.current(now_ms(), self.epoch)
        {
            return Err(stale());
        }
        let fresh = review.source.frame(
            &review.plan.root,
            owner.data_dir().ok_or_else(stale)?,
            self.epoch,
            false,
        )?;
        if fresh.snapshot.is_none() || fresh.snapshot.as_deref() != self.snapshot.as_deref() {
            return Err(stale());
        }
        let s = owner.store_guard()?;
        let (grant, lease) = authority(&s, owner, &self.claim, now_ms())?;
        if grant != self.grant
            || lease != self.lease
            || review.plan
                != Plan::read(
                    &s,
                    &self.pin,
                    &self.claim.run_id,
                    &self.claim.task_id,
                    false,
                )?
            || !original.current(&s, owner, &self.claim, &self.pin)
            || !live.load(Ordering::Acquire)
            || Instant::now() >= self.deadline
            || owner.capture_request_epoch(COMMAND)? != self.epoch
            || !review.current(now_ms(), self.epoch)
        {
            return Err(stale());
        }
        Ok(())
    }
}
