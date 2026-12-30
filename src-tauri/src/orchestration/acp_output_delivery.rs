//! Delivery is confined to the same managed LPAC or sandboxed WASI
//! process. The scheduler and the rotated lease are mandatory even for
//! a follow-up that uses no new files or credentials.
#![cfg(any(windows, target_os = "macos", target_os = "linux"))]
use super::{
    AcpActor,
    output_review::{follow::Sending, live::current},
};
use crate::orchestration::{
    contract::OrchestrationError, provider_private::unavailable, scheduler::ClaimedDispatch,
    store::now_ms, supervisor::OrchestrationSupervisor,
};
use serde_json::json;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

impl AcpActor {
    pub(in crate::orchestration) fn is_offline_text(&self) -> bool {
        self.peer_pin.as_ref().is_some_and(|p| p.text_only())
    }

    pub(in crate::orchestration) async fn submit_offline(
        self: &Arc<Self>,
        runtime: &OrchestrationSupervisor,
        claim: &ClaimedDispatch,
        lease: &Path,
        wake: &str,
    ) -> Result<(), OrchestrationError> {
        if !runtime.managed
            || !self.is_offline_text()
            || self.attempt_epoch != 1
            || self.context_generation != 1
            || !claim.resumed
            || claim.attempt_seq != 1
        {
            return Err(unavailable());
        }
        let owner = runtime.service.clone();
        let binary = runtime.acp_binary.clone().ok_or_else(unavailable)?;
        current(self, &owner, claim, lease, &binary)?;
        let (
            session,
            Sending {
                history,
                file,
                text,
                deadline,
                expires,
            },
        ) = {
            let mut state = self.shared.try_lock().map_err(|_| unavailable())?;
            if !state.pending_permissions.is_empty()
                || !state.pending_rpc.is_empty()
                || state.active_prompt.is_some()
                || wake != format!("RESUME:{}:{}", claim.task_id, claim.dispatch_id)
            {
                return Err(unavailable());
            }
            let session = state.session_id.clone().ok_or_else(unavailable)?;
            let pending = state.v2.take_follow_up().ok_or_else(unavailable)?;
            (session, pending)
        };
        let receipt = file.as_ref().map(|f| f.receipt.clone());
        if !history.delivery_context(&self.stopped, claim.epoch, receipt.as_ref()) {
            return Err(unavailable());
        }
        let mut prompt = vec![json!({"type":"text","text":text.as_str()})];
        drop(text);
        let frame = if let Some(selected) = file {
            let store = owner.store_guard()?;
            let pin = self.peer_pin.as_ref().ok_or_else(unavailable)?;
            history.delivery(&store, &owner, claim, pin, &session)?;
            let (block, frame) = selected.release(&owner, &store, claim, pin, &self.stopped)?;
            prompt.push(json!({"type":"text","text":block.as_str()}));
            Some(frame)
        } else {
            None
        };
        let params = json!({"sessionId":session,"prompt":prompt});
        let transfer = receipt.clone();
        let active = Arc::new(AtomicBool::new(true));
        let _disarm =
            scopeguard::guard(active.clone(), |flag| flag.store(false, Ordering::Release));
        let actor = Arc::downgrade(self);
        let lease = lease.to_owned();
        let claim = claim.clone();
        let check = Box::new(move || {
            if !active.load(Ordering::Acquire) || Instant::now() >= deadline || now_ms() >= expires
            {
                return false;
            }
            let Some(actor) = actor.upgrade() else {
                return false;
            };
            let Some(pin) = actor.peer_pin.as_ref() else {
                return false;
            };
            if current(&actor, &owner, &claim, &lease, &binary).is_err() {
                return false;
            }
            let Ok(state) = actor.shared.try_lock() else {
                return false;
            };
            if state.session_id.as_deref() != Some(&session)
                || state.active_prompt.is_none()
                || !state.pending_permissions.is_empty()
                || state.pending_rpc.len() != 1
            {
                return false;
            }
            let Ok(store) = owner.store_guard() else {
                return false;
            };
            history.same_process_input(actor.initial_material.get())
                && history.delivery_context(&actor.stopped, claim.epoch, transfer.as_ref())
                && frame
                    .as_ref()
                    .is_none_or(|f| f.check(&owner, &store, &claim, pin, &actor.stopped))
                && history
                    .delivery(&store, &owner, &claim, pin, &session)
                    .is_ok()
                && active.load(Ordering::Acquire)
                && Instant::now() < deadline
                && now_ms() < expires
                && current(&actor, &owner, &claim, &lease, &binary).is_ok()
        });
        let (id, rx) = self
            .begin_checked("session/prompt", params, None, None, Some(check))
            .await?;
        if let Some(approved) = receipt {
            approved.flushed();
        }
        self.finish_supervised(id, rx);
        Ok(())
    }
}
