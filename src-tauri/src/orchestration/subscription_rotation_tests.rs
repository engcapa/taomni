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

fn shared_request(d: &Data) -> Value {
    let mut action = requested(d);
    action["type"] = json!("beginAccountSharedCycles");
    action["includeSharedCycles"] = json!(true);
    action
}

#[test]
fn r586_shared_period_review_is_an_independent_scope_without_client_supplied_evidence() {
    let (d, _) = fx::data(1, OTHER, "Codex");
    let start = shared_request(&d);
    let decode = |operation: Value| {
        serde_json::from_value::<Request>(
            json!({"generation":"generation-a","action":{"type":"periodScan","operation":operation}}),
        )
    };
    assert!(decode(start.clone()).is_ok());
    for key in ["allProjects", "allRotations", "includeSharedCycles"] {
        let mut changed = start.clone();
        changed.as_object_mut().unwrap().remove(key);
        assert!(decode(changed.clone()).is_err());
        changed[key] = json!(false);
        assert!(op(&d, changed).is_err());
    }
    for key in [
        "cycleConsents",
        "cycleReviews",
        "reports",
        "logins",
        "issuer",
        "account",
        "credentialGeneration",
        "contributions",
        "slot",
    ] {
        let mut injected = start.clone();
        injected[key] = json!("forged");
        assert!(decode(injected).is_err(), "{key}");
    }
    for old in [
        "beginAccountProjectRotations",
        "beginAccountProjects",
        "beginAccountRuns",
        "beginAccount",
        "beginLocal",
    ] {
        let mut mixed = start.clone();
        mixed["type"] = json!(old);
        assert!(decode(mixed).is_err(), "{old}");
    }
    let prior = fx::preview(&d);
    assert!(prior.get("includeSharedCycles").is_none());
    let mut invalid = fx::approved(&d, &prior);
    invalid["subscriptionBoundary"]["includeSharedCycles"] = json!(true);
    invalid["subscriptionBoundary"]["cycleConsents"] = json!([]);
    assert!(!d.send("main", "budget.set", invalid).ok);
    fx::denied(&d, start);
    assert!(d.send("main", "budget.set", fx::decision(&d)).ok);
}

#[test]
fn r586_one_alias_and_two_signed_charges_cannot_replace_each_original_login_checkpoint() {
    let (d, _) = fx::seed_anchor(1);
    let mut identity = d.f.identity();
    identity["generation"] = json!(4);
    identity["proofId"] = json!("replacement-proof");
    fx::contribute(&d, OTHER, "Codex", &identity);
    update(&d, 14);
    fx::denied(&d, shared_request(&d));
    fx::denied(&d, requested(&d));
    fx::preserved(&d);
}

#[test]
fn r586_shared_cycle_pages_are_private_cancellable_and_rejected_after_an_issuer_change() {
    let (d, _) = fx::data(18, OTHER, "Codex");
    #[cfg(not(target_os = "linux"))]
    assert!(op(&d, shared_request(&d)).is_err());
    #[cfg(target_os = "linux")]
    {
        let open = || {
            let progress = op(&d, shared_request(&d)).unwrap();
            let page = step(&d, &progress).unwrap();
            assert_eq!(page["checked"], 16);
            for key in [
                "allProjects",
                "allRotations",
                "allRuns",
                "includeSharedCycles",
            ] {
                assert_eq!(page[key], true);
            }
            for key in ["boundary", "review", "cycleReviews", "logins", "projects"] {
                assert!(page.get(key).is_none());
            }
            page
        };
        let page = open();
        assert_eq!(
            op(&d, json!({"type":"cancel","ticket":page["ticket"]})).unwrap()["status"],
            "cancelled"
        );
        assert!(step(&d, &page).is_err());
        let page = open();
        d.f.pin(true);
        assert!(step(&d, &page).is_err());
        d.f.pin(false);
        assert!(step(&d, &page).is_err());
    }
    fx::preserved(&d);
}

#[test]
fn r1261_idle_period_scope_requires_only_explicit_flags_and_never_accepts_a_path_or_amount() {
    let (d, _) = fx::data(1, OTHER, "Codex");
    let mut request = requested(&d);
    request["type"] = json!("beginAccountIdleWindows");
    request["includeSharedCycles"] = json!(false);
    request["includeIdleWindows"] = json!(true);
    let decode = |operation: Value| {
        serde_json::from_value::<Request>(json!({
            "generation":"generation-a","action":{"type":"periodScan","operation":operation}
        }))
    };
    assert!(decode(request.clone()).is_ok());
    for field in [
        "allProjects",
        "allRotations",
        "includeSharedCycles",
        "includeIdleWindows",
    ] {
        let mut missing = request.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(decode(missing).is_err());
        if field != "includeSharedCycles" {
            let mut disabled = request.clone();
            disabled[field] = json!(false);
            assert!(op(&d, disabled).is_err());
        }
    }
    for field in [
        "localIdle",
        "idleWindows",
        "proofLocation",
        "slot",
        "path",
        "credentialGeneration",
        "netNano",
    ] {
        let mut mixed = request.clone();
        mixed[field] = json!("unknown");
        assert!(decode(mixed).is_err());
    }
    for field in [
        "beginAccountProjectRotations",
        "beginAccountSharedCycles",
        "beginAccountProjects",
    ] {
        let mut mixed = request.clone();
        mixed["type"] = json!(field);
        assert!(decode(mixed).is_err());
    }
    let mut old = fx::approved(&d, &fx::preview(&d));
    old["subscriptionBoundary"]["includeIdleWindows"] = json!(true);
    assert!(!d.send("main", "budget.set", old).ok);
    fx::preserved(&d);
}

#[test]
fn r1261_idle_period_scan_retains_the_owner_and_can_be_cancelled_in_either_layout() {
    let (d, _) = fx::data(130, OTHER, "Codex");
    for shared in [true, false] {
        let mut request = requested(&d);
        request["type"] = json!("beginAccountIdleWindows");
        request["includeIdleWindows"] = json!(true);
        request["includeSharedCycles"] = json!(shared);
        #[cfg(not(target_os = "linux"))]
        assert!(op(&d, request).is_err());
        #[cfg(target_os = "linux")]
        {
            let first = op(&d, request).unwrap();
            let next = step(&d, &first).unwrap();
            for reply in [&first, &next] {
                assert_eq!(reply["includeIdleWindows"], true);
                assert_eq!(reply["allRotations"], true);
                assert_eq!(reply["allProjects"], true);
                assert_eq!(reply.get("includeSharedCycles").is_some(), shared);
                assert!(reply.get("boundary").is_none());
            }
            assert_eq!(
                op(&d, json!({"type":"cancel","ticket":next["ticket"]})).unwrap()["status"],
                "cancelled"
            );
            assert!(step(&d, &next).is_err());
        }
        fx::preserved(&d);
    }
}
