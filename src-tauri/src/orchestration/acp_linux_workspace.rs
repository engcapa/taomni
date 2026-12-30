//! Linux delivers a numbered snapshot inside the authorized first prompt.
//! No descriptor, mount, filename or reusable path is available to the peer.
use super::*;
use crate::orchestration::acp_document::SnapshotRevocation;
use std::sync::Arc;

impl AcpActor {
    fn awaiting_linux_prompt(&self) -> bool {
        let Ok(state) = self.shared.try_lock() else {
            return false;
        };
        !self.stopped.load(Ordering::Acquire)
            && state.session_id.is_some()
            && state.v2.awaiting_snapshot()
            && state.pending_permissions.is_empty()
            && state.pending_rpc.len() == 1
            && state.active_prompt == Some(3)
            && state.pending_rpc.contains_key(&3)
    }

    pub(in crate::orchestration) fn publish_snapshot(
        &self,
        owner: &OrchestrationService,
        pin: &Pin,
        claim: &ClaimedDispatch,
        bytes: &[u8],
        approve: impl FnOnce(&mut dyn FnMut() -> bool) -> bool,
    ) -> bool {
        if !pin.linux_workspace()
            || self.peer_pin.as_ref() != Some(pin)
            || self.attempt_epoch != 1
            || self.context_generation != 1
            || claim.epoch != 1
            || !self.transport_live()
            || !self.awaiting_linux_prompt()
            || bytes.is_empty()
            || bytes.len() > 128 * 1024
        {
            return false;
        }
        let Ok(mut process) = self.child.try_lock() else {
            return false;
        };
        let Process::Text(text) = &mut *process else {
            return false;
        };
        if text.published.is_some()
            || text.binding.pin != *pin
            || !text.binding.matches(claim)
            || !text.original.current(&text.binding)
            || text.binding.verify(owner, 1, None, read_private).is_err()
        {
            return false;
        }
        let Some(id) = text.session.id() else {
            return false;
        };
        let (stop, signal) = SnapshotRevocation::pair(self.stopped.clone());
        let target = Arc::downgrade(&stop);
        // Register the live process while still under the original authority
        // guard. Neither the queue nor a successful preview grants a write.
        let mut registered = false;
        if !approve(&mut || {
            if registered
                || !self.awaiting_linux_prompt()
                || !text.binding.live(owner)
                || !text.original.current(&text.binding)
                || text.session.id() != Some(id)
                || !text.session.try_wait().is_ok_and(|v| v.is_none())
                || !owner.acp_documents.track_snapshot(&target)
            {
                return false;
            }
            registered = true;
            true
        }) || !registered
        {
            return false;
        }
        text.published = Some(stop);
        let child = Arc::downgrade(&self.child);
        tokio::spawn(async move {
            if signal.await.is_err() {
                return;
            }
            let Some(child) = child.upgrade() else { return };
            let mut process = child.lock().await;
            if let Process::Text(text) = &mut *process
                && text
                    .published
                    .as_ref()
                    .is_some_and(|handle| target.ptr_eq(&Arc::downgrade(handle)))
            {
                text.session.terminate_now();
            }
        });
        true
    }

    pub(in crate::orchestration) fn linux_snapshot_writable(
        &self,
        owner: &OrchestrationService,
        pin: &Pin,
        claim: &ClaimedDispatch,
    ) -> bool {
        if !pin.linux_workspace()
            || self.peer_pin.as_ref() != Some(pin)
            || self.attempt_epoch != 1
            || self.context_generation != 1
            || claim.epoch != 1
            || !self.transport_live()
            || !self.awaiting_linux_prompt()
        {
            return false;
        }
        let Ok(mut process) = self.child.try_lock() else {
            return false;
        };
        let Process::Text(text) = &mut *process else {
            return false;
        };
        text.published.is_some()
            && text.binding.pin == *pin
            && text.binding.matches(claim)
            && text.original.current(&text.binding)
            && text.binding.verify(owner, 1, None, read_private).is_ok()
            && text.session.id().is_some()
            && text.session.try_wait().is_ok_and(|v| v.is_none())
            && self.awaiting_linux_prompt()
    }
}
