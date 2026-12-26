//! Access decisions bound to request id, original window, subject, capability,
//! identity set, expiry and outcome (DEC-01).
//!
//! Only Core-issued pending decisions can be resolved. Site subjects (origin)
//! and plugin subjects (Core-registered module identity) stay distinct and are
//! never converted into one another.

use super::types::{
    AccessDecision, AccessDecisionValue, BrowserBinding, DecisionChoice, DecisionResolveResult,
    DecisionResolveStatus, DecisionScope, PendingDecision,
};

pub const SESSION_DECISION_TTL_MS: u64 = 12 * 60 * 60 * 1000;

/// Native-only evidence captured when Core issues the prompt. The wire payload
/// alone cannot distinguish a new mount of the same window and identity.
#[derive(Debug, Clone)]
pub struct IssuedDecision {
    pub pending: PendingDecision,
    pub binding: Option<BrowserBinding>,
}

#[derive(Debug, Default)]
pub struct AccessState {
    pub pending: Vec<IssuedDecision>,
    pub resolved: Vec<AccessDecision>,
}

impl AccessState {
    #[allow(dead_code)] // Pending decisions are produced by permission flows in P1.
    pub fn register_pending(&mut self, decision: PendingDecision, binding: Option<BrowserBinding>) {
        // A repeated notification cannot replace the subject, scope or owner
        // behind a prompt the user may already be reading.
        if self
            .pending
            .iter()
            .any(|item| item.pending.request_id == decision.request_id)
            || self.resolved_decision(&decision.request_id).is_some()
        {
            return;
        }
        self.pending.push(IssuedDecision {
            pending: decision,
            binding,
        });
        if self.pending.len() > 256 {
            self.pending.remove(0);
        }
    }

    pub fn resolved_decision(&self, request_id: &str) -> Option<&AccessDecision> {
        self.resolved
            .iter()
            .find(|decision| decision.request_id == request_id)
    }

    pub fn take_pending(&mut self, request_id: &str) -> Option<IssuedDecision> {
        let index = self
            .pending
            .iter()
            .position(|item| item.pending.request_id == request_id)?;
        Some(self.pending.remove(index))
    }

    pub fn remember_resolved(&mut self, decision: AccessDecision) {
        self.resolved.push(decision);
        if self.resolved.len() > 256 {
            self.resolved.remove(0);
        }
    }
}

fn discarded(request_id: &str, reason: &str, retry_entry: &str) -> DecisionResolveResult {
    DecisionResolveResult {
        request_id: request_id.to_string(),
        status: DecisionResolveStatus::Discarded,
        decision: None,
        reason: Some(reason.to_string()),
        retry_entry: Some(retry_entry.to_string()),
    }
}

pub fn already_resolved(request_id: &str) -> DecisionResolveResult {
    discarded(request_id, "decision-already-resolved", "new-request")
}

fn decision_expiry(scope: DecisionScope, now: u64) -> Option<u64> {
    match scope {
        DecisionScope::Once => Some(now),
        DecisionScope::Session => Some(now.saturating_add(SESSION_DECISION_TTL_MS)),
        DecisionScope::Persistent => None,
    }
}

/// Turn one Core-issued pending decision into a bound access decision, or
/// discard it when it expired or its identity set/window no longer applies.
pub fn resolve_pending(
    pending: &PendingDecision,
    choice: DecisionChoice,
    scope: Option<DecisionScope>,
    current_identity: Option<&str>,
    active_identity_ids: &[String],
    now: u64,
) -> DecisionResolveResult {
    if pending.expires_at <= now {
        return discarded(&pending.request_id, "decision-expired", "new-request");
    }
    if pending.identity_ids.is_empty() {
        return discarded(
            &pending.request_id,
            "decision-identity-changed",
            "reopen-identity",
        );
    }
    let identities_valid = pending
        .identity_ids
        .iter()
        .all(|id| active_identity_ids.iter().any(|active| active == id));
    let active_matches =
        current_identity.is_some_and(|current| pending.identity_ids.iter().any(|id| id == current));
    if !identities_valid || !active_matches {
        return discarded(
            &pending.request_id,
            "decision-identity-changed",
            "reopen-identity",
        );
    }
    let scope = scope.unwrap_or(DecisionScope::Once);
    let decision = AccessDecision {
        request_id: pending.request_id.clone(),
        window: pending.window.clone(),
        subject: pending.subject.clone(),
        capability: pending.capability.clone(),
        identity_ids: pending.identity_ids.clone(),
        scope,
        expires_at: decision_expiry(scope, now),
        decision: match choice {
            DecisionChoice::Allow => AccessDecisionValue::Allow,
            DecisionChoice::Deny => AccessDecisionValue::Deny,
        },
    };
    DecisionResolveResult {
        request_id: pending.request_id.clone(),
        status: DecisionResolveStatus::Resolved,
        decision: Some(decision),
        reason: None,
        retry_entry: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::identity::types::AccessSubject;

    fn pending() -> PendingDecision {
        PendingDecision {
            request_id: "dec-1".into(),
            window: "main".into(),
            subject: AccessSubject::site("https://example.test"),
            capability: "download".into(),
            identity_ids: vec!["idn-a".into()],
            expires_at: 1_000,
        }
    }

    #[test]
    fn resolution_binds_request_window_subject_identities_and_expiry() {
        let item = pending();
        let result = resolve_pending(
            &item,
            DecisionChoice::Allow,
            Some(DecisionScope::Session),
            Some("idn-a"),
            &["idn-a".into()],
            500,
        );
        assert_eq!(result.status, DecisionResolveStatus::Resolved);
        let decision = result.decision.unwrap();
        assert_eq!(decision.request_id, "dec-1");
        assert_eq!(decision.window, "main");
        assert_eq!(decision.subject, item.subject);
        assert_eq!(decision.capability, "download");
        assert_eq!(decision.identity_ids, vec!["idn-a".to_string()]);
        assert_eq!(decision.decision, AccessDecisionValue::Allow);
        assert_eq!(decision.expires_at, Some(500 + SESSION_DECISION_TTL_MS));
    }

    #[test]
    fn once_expires_immediately_and_persistent_has_no_expiry() {
        let item = pending();
        let once = resolve_pending(
            &item,
            DecisionChoice::Deny,
            None,
            Some("idn-a"),
            &["idn-a".into()],
            500,
        );
        let once = once.decision.unwrap();
        assert_eq!(once.scope, DecisionScope::Once);
        assert_eq!(once.expires_at, Some(500));
        assert_eq!(once.decision, AccessDecisionValue::Deny);
        let persistent = resolve_pending(
            &item,
            DecisionChoice::Allow,
            Some(DecisionScope::Persistent),
            Some("idn-a"),
            &["idn-a".into()],
            500,
        );
        assert_eq!(persistent.decision.unwrap().expires_at, None);
    }

    #[test]
    fn expired_or_changed_identity_is_discarded_with_retry_entry() {
        let item = pending();
        let expired = resolve_pending(
            &item,
            DecisionChoice::Allow,
            None,
            Some("idn-a"),
            &["idn-a".into()],
            1_000,
        );
        assert_eq!(expired.status, DecisionResolveStatus::Discarded);
        assert_eq!(expired.reason.as_deref(), Some("decision-expired"));
        assert_eq!(expired.retry_entry.as_deref(), Some("new-request"));
        let changed = resolve_pending(
            &item,
            DecisionChoice::Allow,
            None,
            Some("idn-b"),
            &["idn-a".into(), "idn-b".into()],
            500,
        );
        assert_eq!(changed.status, DecisionResolveStatus::Discarded);
        assert_eq!(changed.reason.as_deref(), Some("decision-identity-changed"));
        assert_eq!(changed.retry_entry.as_deref(), Some("reopen-identity"));
        let disabled = resolve_pending(&item, DecisionChoice::Allow, None, Some("idn-a"), &[], 500);
        assert_eq!(
            disabled.reason.as_deref(),
            Some("decision-identity-changed")
        );
    }

    #[test]
    fn plugin_subjects_remain_plugin_subjects() {
        let mut item = pending();
        item.subject = AccessSubject::plugin("taomni.mail");
        let result = resolve_pending(
            &item,
            DecisionChoice::Allow,
            None,
            Some("idn-a"),
            &["idn-a".into()],
            500,
        );
        let decision = result.decision.unwrap();
        assert_eq!(
            decision.subject.kind,
            crate::browser::identity::types::AccessSubjectKind::Plugin
        );
        assert_eq!(decision.subject.id, "taomni.mail");
    }
}
