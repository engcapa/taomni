use super::types::*;
use crate::browser::store::now_ms;
use crate::browser::tests::harness::Harness;

fn prompt(request_id: &str, identity: &str) -> PendingDecision {
    PendingDecision {
        request_id: request_id.into(),
        window: "main".into(),
        subject: AccessSubject::site("https://example.test"),
        capability: "clipboard".into(),
        identity_ids: vec![identity.into()],
        expires_at: now_ms() + 60_000,
    }
}

#[test]
fn replacement_mount_of_same_window_and_identity_cannot_answer_previous_prompt() {
    let h = Harness::new();
    let original = h.open("main", "first-mount");
    let id = original.binding.unwrap().context.identity_id.unwrap();
    h.service.register_pending_decision(prompt("replace", &id));
    h.service
        .browser_release(None, "main", &original.lease_id, original.epoch)
        .unwrap();
    let successor = h.open("main", "new-mount");
    assert_eq!(
        successor.binding.unwrap().context.identity_id.as_deref(),
        Some(id.as_str())
    );
    assert_ne!(successor.lease_id, original.lease_id);
    // A second notification cannot rebind an already presented request to
    // the replacement window.
    h.service.register_pending_decision(prompt("replace", &id));
    let result = h
        .service
        .decision_resolve("main", "replace", DecisionChoice::Allow, None)
        .unwrap();
    assert_eq!(result.status, DecisionResolveStatus::Discarded);
    assert_eq!(result.reason.as_deref(), Some("decision-binding-changed"));
    assert!(result.decision.is_none());
    assert!(
        h.service
            .lock()
            .identity
            .resolved_decision("replace")
            .is_none()
    );
}

#[test]
fn repeated_issue_cannot_change_the_scope_shown_to_the_user() {
    let h = Harness::new();
    let mount = h.open_main();
    let identity = mount.binding.unwrap().context.identity_id.unwrap();
    let original = prompt("duplicate", &identity);
    h.service.register_pending_decision(original.clone());
    let mut later = original.clone();
    later.capability = "download".into();
    later.subject = AccessSubject::plugin("taomni.mail");
    h.service.register_pending_decision(later);
    let decision = h
        .service
        .decision_resolve("main", "duplicate", DecisionChoice::Allow, None)
        .unwrap()
        .decision
        .unwrap();
    assert_eq!(decision.subject, original.subject);
    assert_eq!(decision.capability, original.capability);
    assert_eq!(decision.identity_ids, original.identity_ids);
}
