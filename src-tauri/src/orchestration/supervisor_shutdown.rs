//! Stop owned resident process trees and preserve durable exit receipts.
use super::{
    OrchestrationSupervisor,
    exit::{unavailable, verify_owner},
    now_ms,
};

impl OrchestrationSupervisor {
    pub async fn shutdown_all(&self) {
        let ids: Vec<String> = self.workers.lock().await.keys().cloned().collect();
        for id in ids {
            // Keep the actual actor and handoff pinned while stopping. The
            // supervisor's claim path holds the same lock over the writer.
            let mut workers = self.workers.lock().await;
            let Some(worker) = workers.remove(&id) else {
                continue;
            };
            self.service.leases.revoke_for_dispatch(&id);
            if let Some(ref f) = worker.lease_file {
                let _ = std::fs::remove_file(f);
            }
            if !self.service.is_read_only() {
                let fenced = self.service.commit(|s| {
                    let epoch = verify_owner(s, &worker)?;
                    s.fence_stopped_actor(&id, Some(epoch), &unavailable(), now_ms())
                });
                if let Err(e) = fenced {
                    tracing::warn!(dispatch_id=%id, key=%e.message_key, "Shutdown actor fence requires review");
                }
            }
            // Always stop our physical process even if storage is unavailable.
            let proof = worker.actor.stop().await;
            if !self.service.is_read_only() {
                let recorded = self.service.commit(|s| {
                    let epoch = verify_owner(s, &worker)?;
                    s.fence_stopped_actor(&id, Some(epoch), &proof, now_ms())
                });
                if let Err(e) = recorded {
                    tracing::warn!(dispatch_id=%id, key=%e.message_key, "Shutdown actor proof requires review");
                    continue;
                }
                if proof.confirmed_exited {
                    self.remove_terminal_provider_home(&id);
                }
            }
            drop(workers);
        }
    }
}
