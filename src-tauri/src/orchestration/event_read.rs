//! An event page has public and owner-only projections. A public read does
//! not require an unlocked Vault and never gains authority by waiting.
use super::*;
use std::sync::atomic::Ordering;

impl OrchestrationService {
    pub(super) fn can_read_private_events(
        &self,
        principal: &AuthenticatedPrincipal,
        captured: u64,
    ) -> bool {
        !self.is_read_only()
            && !self.is_frozen()
            && captured & super::super::VAULT_LOCKED_BIT == 0
            && self.request_authority.load(Ordering::Acquire) == captured
            && principal
                == &AuthenticatedPrincipal::desktop_human("main", principal.authenticated_at_ms)
    }

    pub(super) fn publish_private_events(
        &self,
        principal: &AuthenticatedPrincipal,
        captured: u64,
        request_id: String,
        seq: u64,
        result: serde_json::Value,
    ) -> OrchestrationResponse {
        // The writer has already been dropped. Never take the authority
        // gate while paging or serializing a large event projection.
        let gate = self.authority_gate.lock();
        if gate.is_err() || !self.can_read_private_events(principal, captured) {
            // A stale cursor would skip events. Ask the client for a fresh
            // snapshot without releasing either the page or its watermark.
            return OrchestrationResponse::failure(
                request_id,
                OrchestrationError::new(
                    ErrorCode::ResyncRequired,
                    true,
                    "orch.error.resyncRequired",
                ),
                None,
            );
        }
        OrchestrationResponse::success(request_id, seq, result, None)
    }
}

#[cfg(test)]
#[path = "event_read_tests.rs"]
mod tests;
