//! In-memory runtime state for identities, window bindings and decisions.
//!
//! Lives inside `BrowserService::Inner` so every directory mutation, binding
//! check and revision bump happens under the existing service lock.

use super::access::AccessState;
use super::directory::StoredDirectory;
use super::types::{
    AccessDecision, BrowserBinding, IdentityActivateResult, IdentityApplyResult, PendingDecision,
};
use std::collections::HashMap;

#[derive(Default)]
pub struct IdentityRuntimeState {
    pub directory: Option<StoredDirectory>,
    pub bindings: HashMap<String, BrowserBinding>,
    pub access: AccessState,
    pub applied_requests: Vec<(String, String, IdentityApplyResult)>,
    pub activated_requests: Vec<(String, String, IdentityActivateResult)>,
}

impl IdentityRuntimeState {
    pub fn cached_apply(&self, window: &str, request_id: &str) -> Option<IdentityApplyResult> {
        self.applied_requests
            .iter()
            .find(|(owner, id, _)| owner == window && id == request_id)
            .map(|(_, _, result)| result.clone())
    }

    pub fn remember_apply(&mut self, window: &str, request_id: &str, result: IdentityApplyResult) {
        if self
            .applied_requests
            .iter()
            .any(|(owner, id, _)| owner == window && id == request_id)
        {
            return;
        }
        self.applied_requests
            .push((window.to_string(), request_id.to_string(), result));
        if self.applied_requests.len() > 64 {
            self.applied_requests.remove(0);
        }
    }

    pub fn cached_activation(
        &self,
        window: &str,
        request_id: &str,
    ) -> Option<IdentityActivateResult> {
        self.activated_requests
            .iter()
            .find(|(owner, id, _)| owner == window && id == request_id)
            .map(|(_, _, result)| result.clone())
    }

    pub fn remember_activation(
        &mut self,
        window: &str,
        request_id: &str,
        result: IdentityActivateResult,
    ) {
        if self
            .activated_requests
            .iter()
            .any(|(owner, id, _)| owner == window && id == request_id)
        {
            return;
        }
        self.activated_requests
            .push((window.to_string(), request_id.to_string(), result));
        if self.activated_requests.len() > 64 {
            self.activated_requests.remove(0);
        }
    }

    pub fn binding_for(&self, window: &str) -> Option<&BrowserBinding> {
        self.bindings.get(window)
    }

    pub fn set_binding(&mut self, binding: BrowserBinding) {
        self.bindings.insert(binding.window_label.clone(), binding);
    }

    pub fn remove_binding_for_lease(&mut self, window: &str, lease_id: &str) {
        if self
            .bindings
            .get(window)
            .is_some_and(|binding| binding.lease_id == lease_id)
        {
            self.bindings.remove(window);
        }
    }

    pub fn clear_bindings(&mut self) {
        self.bindings.clear();
    }

    pub fn active_identity_ids(&self) -> Vec<String> {
        self.directory
            .as_ref()
            .map(|directory| {
                directory
                    .identities
                    .iter()
                    .filter(|identity| identity.state == super::types::IdentityState::Active)
                    .map(|identity| identity.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[allow(dead_code)] // Pending decisions are produced by permission flows in P1.
    pub fn register_pending_decision(&mut self, decision: PendingDecision) {
        let binding = self.binding_for(&decision.window).cloned();
        self.access.register_pending(decision, binding);
    }

    pub fn resolved_decision(&self, request_id: &str) -> Option<AccessDecision> {
        self.access.resolved_decision(request_id).cloned()
    }
}
