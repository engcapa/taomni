//! Stop owned resident process trees and preserve durable exit receipts.
use super::{OrchestrationSupervisor, now_ms};

impl OrchestrationSupervisor {
    pub async fn shutdown_all(&self) {
        let ids: Vec<String> = self.workers.lock().await.keys().cloned().collect();
        for id in ids {
            if let Some(worker) = self.workers.lock().await.remove(&id) {
                self.service.leases.revoke_for_dispatch(&id);
                if let Some(ref f) = worker.lease_file {
                    let _ = std::fs::remove_file(f);
                }
                let proof = worker.actor.stop().await;
                // Only the writer owning the actor may durably fence and record
                // exit. Shutdown freezes admissions, not owned-actor cleanup.
                if !self.service.is_read_only()
                    && let Err(e) = self.service.commit(|s| {
                        s.fence_stopped_actor(&id, Some(worker.claim.epoch), &proof, now_ms())
                    })
                {
                    tracing::warn!(dispatch_id=%id, key=%e.message_key, "Shutdown actor proof requires review");
                    continue;
                }
                if proof.confirmed_exited && !self.service.is_read_only() {
                    self.remove_terminal_provider_home(&id);
                }
            }
        }
    }
}
