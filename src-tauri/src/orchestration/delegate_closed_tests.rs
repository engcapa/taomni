//! Closed coordinators remain history. Both charges and their evidence
//! must still match when the owner adds a different coordinator.
use super::*;

#[path = "delegate_history_tests.rs"]
mod history;

fn closed(limit: &str, cost: u128) -> (Fixture, ClaimedDispatch, ClaimedDispatch) {
    let (f, branch, leaf) = successful(limit, 25);
    charge(&f, &branch, cost);
    finish(&f, &branch, true);
    (f, branch, leaf)
}

fn approve(f: &Fixture) -> Value {
    let mut op = accept(f);
    op["spec"]["delegateUnder"]["reviewedClosedBranches"] = json!(true);
    op
}

#[test]
fn r1041_both_completed_tasks_consume_their_actual_debits_without_reopening_a_lease() {
    let (f, branch, child) = closed("279", 14);
    assert_eq!(f.reserve(), "80");
    assert!(roster(&f, "side").is_null());
    let view = roster(&f, "main");
    assert_eq!(view["committedNano"], "119");
    assert_eq!(
        view["siblings"],
        json!([{
            "taskId":branch.task_id,"state":"completed","settledNano":"14",
            "leaf":{"taskId":child.task_id,"state":"completed","settledNano":"25"}
        }])
    );
    for secret in [&branch.dispatch_id, &child.dispatch_id] {
        assert!(!view.to_string().contains(secret));
    }
    let (_, stale) = f.tokens(&branch);
    assert!(!f.invoke(&stale, true, 'b', leaf(&branch)).ok);
    let input = approve(&f);
    let result = call(&f.owner, "main", "task.create", input.clone());
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(f.reserve(), "160");
    assert!(!call(&f.owner, "main", "task.create", input).ok);
    let next = claim(&f.owner);
    let (_, lease) = f.tokens(&next);
    assert!(f.invoke(&lease, true, 'c', leaf(&next)).ok);
    assert_eq!(f.reserve(), "240");
    assert!(roster(&f, "main").is_null());
    assert_eq!(f.count(), 5);
}

#[test]
fn r1041_either_missing_nano_keeps_the_offer_hidden_and_zero_usage_is_explicit() {
    for (limit, amount, visible) in [
        ("278", 14, false),
        ("279", 14, true),
        ("265", 0, true),
        ("264", 0, false),
        ("347", 83, false),
        ("348", 83, true),
    ] {
        let (f, _, _) = closed(limit, amount);
        let view = roster(&f, "main");
        assert_eq!(!view.is_null(), visible, "{limit} {amount}");
        if visible {
            assert_eq!(view["siblings"][0]["settledNano"], amount.to_string());
        }
    }
}

#[test]
fn r1041_a_closed_pair_requires_new_owner_consent_separate_from_a_leaf_charge() {
    let (f, _, _) = closed("640", 14);
    assert!(!call(&f.owner, "main", "task.create", accept(&f)).ok);
    let valid = approve(&f);
    assert!(!call(&f.owner, "side", "task.create", valid.clone()).ok);
    for change in 0..8 {
        let mut altered = valid.clone();
        let op = &mut altered["spec"]["delegateUnder"];
        match change {
            0 => op["reviewedClosedBranches"] = json!(false),
            1 => op["reviewedSettlements"] = json!(false),
            2 => op["review"]["siblings"][0]["settledNano"] = json!("0"),
            3 => op["review"]["siblings"][0]["state"] = json!("running"),
            4 => op["review"]["siblings"][0]["leaf"] = Value::Null,
            5 => op["review"]["siblings"][0]["leaf"]["settledNano"] = json!("14"),
            6 => op["review"]["committedNano"] = json!("105"),
            _ => op["reviewedClosedBranches"] = json!("true"),
        }
        assert!(!call(&f.owner, "main", "task.create", altered).ok);
    }
    assert_eq!(f.reserve(), "80");
    assert!(call(&f.owner, "main", "task.create", valid).ok);
    let (f, _, _) = successful("640", 25);
    assert!(!call(&f.owner, "main", "task.create", approve(&f)).ok);
}

#[test]
fn r1041_unpaired_failed_unpriced_or_late_children_do_not_prove_a_closed_branch() {
    let f = setup("Codex", "640");
    f.accept();
    let branch = claim(&f.owner);
    charge(&f, &branch, 14);
    finish(&f, &branch, true);
    assert!(roster(&f, "main").is_null());
    for succeeded in [true, false] {
        let (f, branch, _) = successful("640", 25);
        if !succeeded {
            charge(&f, &branch, 14);
        }
        finish(&f, &branch, succeeded);
        assert!(roster(&f, "main").is_null());
    }
    let (f, branch, child) = running("640");
    charge(&f, &branch, 14);
    finish(&f, &branch, true);
    assert!(roster(&f, "main").is_null());
    charge(&f, &child, 25);
    finish(&f, &child, true);
    assert!(roster(&f, "main").is_null());
}

#[test]
fn r1041_earlier_approval_or_a_single_remaining_receipt_cannot_authorize_the_closed_pair() {
    let (f, branch, _) = successful("640", 25);
    let earlier = accept(&f);
    charge(&f, &branch, 14);
    finish(&f, &branch, true);
    assert!(!call(&f.owner, "main", "task.create", earlier).ok);
    for change in [
        "DELETE FROM events WHERE event_type='dispatch.settled' AND entity_id IN (SELECT id FROM dispatches WHERE task_id IN (SELECT id FROM tasks WHERE depth=1))",
        "DELETE FROM events WHERE event_type='dispatch.settled' AND entity_id IN (SELECT id FROM dispatches WHERE task_id IN (SELECT id FROM tasks WHERE depth=2))",
        "UPDATE grants SET revoked_at=1 WHERE dispatch_id IN (SELECT id FROM dispatches WHERE task_id IN (SELECT id FROM tasks WHERE depth=1))",
        "UPDATE budget_reservations SET settled_nano='1' WHERE settled_nano='14'",
        "UPDATE usage_records SET usage_quality='ambiguous' WHERE reported_cost_nano='14'",
    ] {
        let (f, _, _) = closed("640", 14);
        let input = approve(&f);
        f.mutate(change);
        assert!(roster(&f, "main").is_null(), "{change}");
        assert!(!call(&f.owner, "main", "task.create", input).ok);
    }
}

#[test]
fn r1041_same_value_reclassification_on_the_coordinator_invalidates_review_and_rolls_back() {
    let (f, _, _) = closed("640", 14);
    let valid = approve(&f);
    f.mutate(
        "CREATE TEMP TRIGGER reclassify_parent AFTER INSERT ON audit_log
         WHEN NEW.policy='delegate.subCoordinator.v1'
         BEGIN UPDATE usage_records SET correction_reason='new category' WHERE reported_cost_nano='14'; END;",
    );
    assert!(!call(&f.owner, "main", "task.create", valid.clone()).ok);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "80");
    assert_eq!(approve(&f), valid);
    f.mutate("DROP TRIGGER reclassify_parent; UPDATE usage_records SET correction_reason='new category' WHERE reported_cost_nano='14'");
    let current = approve(&f);
    assert_ne!(current, valid);
    assert!(!call(&f.owner, "main", "task.create", valid).ok);
    assert!(call(&f.owner, "main", "task.create", current).ok);
}

#[test]
fn r2929_original_closed_coordinator_claim_and_report_are_required_for_owner_review() {
    for damage in [
        "DELETE FROM events WHERE entity_id='@coordinator' AND event_type='dispatch.claimed'",
        "INSERT INTO fenced_dispatch_exits(dispatch_id,confirmed_at_ms,pid) SELECT id,created_at+1,NULL FROM dispatches WHERE id='@coordinator'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,NULL,entity_id,1,'dispatch.fenced_exit_confirmed',json_object('dispatchId',entity_id,'confirmedAtMs',created_at),created_at FROM events WHERE entity_id='@coordinator' AND event_type='dispatch.claimed'",
        "DELETE FROM events WHERE entity_id='@coordinator' AND event_type='dispatch.stopping'",
        "UPDATE events SET run_id='foreign' WHERE entity_id='@coordinator' AND event_type='dispatch.claimed'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','foreign') WHERE entity_id='@coordinator' AND event_type='dispatch.stopping'",
        "UPDATE events SET seq=(SELECT max(seq)+5 FROM events) WHERE entity_id='@coordinator' AND event_type='dispatch.stopping'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='@coordinator' AND event_type='dispatch.claimed'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='@coordinator' AND event_type='dispatch.stopping'",
    ] {
        let (f, branch, _) = closed("640", 14);
        assert!(roster(&f, "main").is_object());
        let original = approve(&f);
        let held = f.reserve();
        let tasks = f.count();
        f.mutate(&damage.replace("@coordinator", &branch.dispatch_id));
        assert!(roster(&f, "main").is_null(), "{damage}");
        assert!(
            !call(&f.owner, "main", "task.create", original).ok,
            "{damage}"
        );
        assert_eq!(f.reserve(), held);
        assert_eq!(f.count(), tasks);
    }
}

#[test]
fn r2930_a_changed_original_lifecycle_requires_fresh_owner_review_without_reopening_a_lease() {
    let (f, branch, _) = successful("640", 25);
    // Ensure the genuine active-to-report interval admits a distinguishable
    // observation timestamp. No external worker or real account is involved.
    std::thread::sleep(std::time::Duration::from_millis(5));
    charge(&f, &branch, 14);
    finish(&f, &branch, true);
    let original = approve(&f);
    assert!(roster(&f, "main").is_object());
    let changed = format!(
        "UPDATE events SET created_at=created_at+1 WHERE entity_id='{}' AND event_type='dispatch.active'",
        branch.dispatch_id
    );
    f.mutate(&changed);
    // The event is still structurally ordered, but the original receipt
    // fingerprint is no longer the one the owner reviewed.
    assert!(roster(&f, "main").is_object());
    let fresh = approve(&f);
    assert_ne!(fresh, original);
    assert!(!call(&f.owner, "main", "task.create", original.clone()).ok);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "80");
    // This read-only fixture changed a trusted ledger row adversarially.
    // The changed fingerprint is not used to authorize work. Restore the
    // original evidence and verify the previously valid offer remains.
    f.mutate(&changed.replace("created_at+1", "created_at-1"));
    assert_eq!(approve(&f), original);
    // A coherent receipt change during the transaction is also rejected by
    // the final siblings::confirm revalidation, rolling back the new hold,
    // task, approval and the fixture's injected event change atomically.
    f.mutate(&format!(
        "CREATE TEMP TRIGGER drift_lifecycle AFTER INSERT ON audit_log
        WHEN NEW.policy='delegate.subCoordinator.v1' BEGIN {changed}; END;"
    ));
    assert!(!call(&f.owner, "main", "task.create", original.clone()).ok);
    assert_eq!(approve(&f), original);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "80");
    f.mutate("DROP TRIGGER drift_lifecycle");
}
