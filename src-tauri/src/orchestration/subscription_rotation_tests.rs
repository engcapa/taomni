//! Independent scopes are never inferred from the account label.
use super::*;

#[cfg(target_os = "linux")]
#[path = "subscription_rotation_hosted.rs"]
mod hosted;

fn requested(d: &Data) -> Value {
    let mut action = fx::opening(d);
    action["type"] = json!("beginAccountProjectRotations");
    action["allRotations"] = json!(true);
    action
}

#[test]
fn r556_history_scope_needs_both_explicit_flags_and_accepts_no_login_or_slot() {
    let (d, _) = fx::data(1, OTHER, "Codex");
    let action = requested(&d);
    let decode = |operation: Value| {
        serde_json::from_value::<Request>(json!({
            "generation":"generation-a","action":{"type":"periodScan","operation":operation}
        }))
    };
    assert!(decode(action.clone()).is_ok());
    for field in ["allProjects", "allRotations"] {
        let mut missing = action.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(decode(missing).is_err());
        let mut disabled = action.clone();
        disabled[field] = json!(false);
        assert!(op(&d, disabled).is_err());
    }
    for field in [
        "logins",
        "slots",
        "credentials",
        "proof",
        "provider",
        "account",
        "approval",
        "current",
        "generations",
        "rotationConsents",
    ] {
        let mut other = action.clone();
        other[field] = json!("injected");
        assert!(decode(other).is_err(), "{field}");
    }
    for old in [
        "beginAccountProjects",
        "beginAccountRuns",
        "beginAccount",
        "beginLocal",
        "begin",
    ] {
        let mut mixed = action.clone();
        mixed["type"] = json!(old);
        assert!(decode(mixed).is_err(), "{old}");
    }
    fx::preserved(&d);
}

#[test]
fn r556_two_projects_without_a_second_funded_login_cannot_request_a_rotation_approval() {
    let (d, _) = fx::data(1, OTHER, "Codex");
    fx::denied(&d, requested(&d));
    let earlier = fx::preview(&d);
    assert!(earlier.get("allRotations").is_none());
    assert!(earlier["boundary"].get("logins").is_none());
    assert!(earlier["boundary"]["receipt"].get("logins").is_none());
    let mut invalid = fx::approved(&d, &earlier);
    invalid["subscriptionBoundary"]["allRotations"] = json!(true);
    invalid["subscriptionBoundary"]["rotationConsents"] = json!([]);
    assert!(!d.send("main", "budget.set", invalid).ok);
    fx::preserved(&d);
    assert!(d.send("main", "budget.set", fx::decision(&d)).ok);
}

#[test]
fn r556_same_account_with_another_proof_cannot_share_one_signed_period() {
    let (d, _) = fx::seed_anchor(1);
    let mut identity = d.f.identity();
    identity["generation"] = json!(4);
    identity["proofId"] = json!("another-proof");
    fx::contribute(&d, OTHER, "Codex", &identity);
    update(&d, 14);
    fx::denied(&d, requested(&d));
    fx::denied(&d, fx::opening(&d));
    fx::preserved(&d);
}

#[test]
fn r556_rotation_history_preserves_the_original_anchor_and_cancellation_scope() {
    let (d, _) = fx::data(130, OTHER, "Codex");
    let base = requested(&d);
    #[cfg(not(target_os = "linux"))]
    assert!(op(&d, base.clone()).is_err());
    #[cfg(target_os = "linux")]
    {
        let first = op(&d, base.clone()).unwrap();
        assert_eq!(first["allRotations"], true);
        assert_eq!(first["allProjects"], true);
        assert!(first.get("boundary").is_none());
        let next = step(&d, &first).unwrap();
        assert_eq!(next["checked"], 16);
        assert!(next.get("logins").is_none());
        assert_eq!(
            op(&d, json!({"type":"cancel","ticket":next["ticket"]})).unwrap()["status"],
            "cancelled"
        );
        assert!(step(&d, &next).is_err());
    }
    let mut other = base.clone();
    other["scopeKey"] = json!(format!("run:{}", d.run));
    assert!(op(&d, other).is_err());
    let mut other = base;
    other["target"] = json!({"runId":"absent"});
    assert!(op(&d, other).is_err());
    fx::preserved(&d);
}
