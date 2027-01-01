use super::*;

#[test]
fn renderer_binding_cannot_claim_managed_ownership() {
    let mut wire = json!({"op":"bind","dataset":"notes","connection":"c",
            "folder":"folder","create":true,"code":"synthetic"});
    assert!(matches!(
        serde_json::from_value::<Command>(wire.clone()),
        Ok(Command::Bind { managed: None, .. })
    ));
    wire["managed"] = json!(Uuid::new_v4());
    assert!(serde_json::from_value::<Command>(wire).is_err());
}

#[test]
fn automatic_approval_never_resolves_conflicts_or_propagates_deletions() {
    let mut review = taomni_sync::Review::default();
    assert!(!safe_to_commit(&review).unwrap());
    review.updates = 1;
    assert!(safe_to_commit(&review).unwrap());
    review.deletions = 1;
    assert_eq!(safe_to_commit(&review).unwrap_err(), "DELETE_REVIEW");
    review.deletions = 0;
    review.removals = 1;
    assert_eq!(safe_to_commit(&review).unwrap_err(), "DELETE_REVIEW");
    review.conflicts.push(taomni_sync::Conflict {
        label: String::new(),
        field: "body".into(),
        base: None,
        options: vec![],
        sources: vec![],
    });
    assert_eq!(safe_to_commit(&review).unwrap_err(), "CONFLICT");
}

#[test]
fn json_review_preserves_nonempty_choices_across_both_tagged_envelopes() {
    let id = Uuid::new_v4();
    let request: crate::storage::Request = serde_json::from_value(json!({
        "kind":"dataset","action":{"op":"review","id":id,
            "approval":{"proof":"preview","choices":{"0":1,"10":0}}}
    }))
    .unwrap();
    let crate::storage::Request::Dataset {
        action: Command::Review { approval, .. },
    } = request
    else {
        panic!()
    };
    let action: Action =
        serde_json::from_value(json!({"action":"plan","listed":[id],"approval":approval})).unwrap();
    let Action::Plan {
        approval: Some(a), ..
    } = action
    else {
        panic!()
    };
    assert_eq!(a.choices["0"], 1);
    assert_eq!(a.choices["10"], 0);
}
