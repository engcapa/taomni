//! A read-only history never lends a task.create decision to a caller.
use super::*;

fn snapshot(f: &Fixture, window: &str) -> Value {
    let snapshot = f.owner.subscribe(window).unwrap();
    let row = snapshot
        .tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == f.root.task_id)
        .unwrap();
    if !row["coordinatorHistory"].is_null() {
        assert!(
            snapshot
                .capabilities
                .iter()
                .any(|cap| cap == "delegate.coordinatorHistory")
        );
        for name in [
            "subCoordinator",
            "additionalCoordinator",
            "alternateCoordinator",
        ] {
            assert!(row.get(name).is_none());
        }
    }
    row["coordinatorHistory"].clone()
}

fn later() -> (Fixture, ClaimedDispatch, ClaimedDispatch) {
    let (f, branch, child) = running("640");
    charge(&f, &branch, 14);
    finish(&f, &branch, true);
    assert!(snapshot(&f, "main").is_null());
    charge(&f, &child, 25);
    finish(&f, &child, true);
    (f, branch, child)
}

#[test]
fn r2456_history_is_owner_only_and_cannot_reuse_an_old_appointment_or_delegate_lease() {
    let (f, branch, child) = running("640");
    let (_, old) = f.tokens(&branch);
    let mut previous = extra(&f);
    charge(&f, &branch, 14);
    finish(&f, &branch, true);
    assert!(snapshot(&f, "main").is_null());
    charge(&f, &child, 25);
    finish(&f, &child, true);
    assert!(snapshot(&f, "detached").is_null());
    let history = snapshot(&f, "main");
    assert_eq!(history["reason"], "coordinatorFirst");
    assert_eq!(history["parentTaskId"], f.root.task_id);
    assert_eq!(history["dispatchId"], f.root.dispatch_id);
    assert_eq!(history["committedNano"], "119");
    assert_eq!(history["branchCount"], 1);
    assert_eq!(
        history["branches"],
        json!([{
            "taskId":branch.task_id,"state":"completed","settledNano":"14",
            "settlementOrder":"coordinatorFirst",
            "leaf":{"taskId":child.task_id,"state":"completed","settledNano":"25"}
        }])
    );
    assert!(history.get("review").is_none() && history.get("siblings").is_none());
    let raw = history.to_string();
    for secret in [
        "private-evidence",
        "delegated-private-session",
        "Compare public labels",
        &branch.dispatch_id,
        &child.dispatch_id,
        &old,
    ] {
        assert!(!raw.contains(secret));
    }
    assert!(!f.invoke(&old, true, 'b', leaf(&branch)).ok);
    assert!(!call(&f.owner, "main", "task.create", previous.clone()).ok);
    let op = &mut previous["spec"]["delegateUnder"];
    let copied = op["review"]["review"].clone();
    op["review"] = history;
    op["reviewedSettlements"] = json!(true);
    op["reviewedClosedBranches"] = json!(true);
    assert!(!call(&f.owner, "main", "task.create", previous.clone()).ok);
    let view = &mut previous["spec"]["delegateUnder"]["review"];
    view["review"] = copied;
    view["siblings"] = view["branches"].clone();
    for key in ["reason", "branchCount", "branches"] {
        view.as_object_mut().unwrap().remove(key);
    }
    view["siblings"][0]
        .as_object_mut()
        .unwrap()
        .remove("settlementOrder");
    assert!(!call(&f.owner, "main", "task.create", previous).ok);
    assert_eq!(f.reserve(), "80");
    assert_eq!(f.count(), 3);
}

#[test]
fn r2456_same_millisecond_needs_the_order_of_both_settlement_events() {
    for first in [true, false] {
        let (f, branch, child) = running("640");
        charge(&f, &branch, 14);
        charge(&f, &child, 25);
        reported(&f, &branch, true);
        reported(&f, &child, true);
        let pair = if first {
            [&branch, &child]
        } else {
            [&child, &branch]
        };
        f.owner
            .commit(|s| {
                let now = now_ms();
                for d in pair {
                    s.confirm_stop(&d.dispatch_id, now)?;
                }
                Ok(())
            })
            .unwrap();
        let history = snapshot(&f, "main");
        let legacy = roster(&f, "main");
        if first {
            assert_eq!(
                history["branches"][0]["settlementOrder"],
                "coordinatorFirst"
            );
            assert!(legacy.is_null());
        } else {
            assert!(history.is_null());
            assert!(legacy["review"].is_string());
            assert!(legacy["siblings"][0].get("settlementOrder").is_none());
            assert!(call(&f.owner, "main", "task.create", approve(&f)).ok);
        }
    }
}

#[test]
fn r2457_missing_grant_start_charge_assignment_or_unique_settlement_hides_the_whole_history() {
    for update in [
        "DELETE FROM events WHERE event_type='dispatch.active' AND entity_id IN (SELECT id FROM dispatches WHERE task_id IN (SELECT id FROM tasks WHERE depth=2))",
        "DELETE FROM events WHERE event_type='dispatch.settled'",
        "DELETE FROM audit_log WHERE policy='delegate.assignment.v1'",
        "DELETE FROM settings WHERE key GLOB 'delegate.assignment.v1.*'",
        "UPDATE grants SET revoked_at=1 WHERE dispatch_id IN (SELECT id FROM dispatches WHERE task_id IN (SELECT id FROM tasks WHERE depth=1))",
        "UPDATE dispatches SET epoch=2 WHERE task_id IN (SELECT id FROM tasks WHERE depth=2)",
        "UPDATE budget_reservations SET settled_nano='0' WHERE settled_nano='14'",
        "UPDATE grants SET actions_json='[\"worktree:read\",\"delegate.task\"]' WHERE parent_grant_id IS NULL",
        "UPDATE events SET seq=seq+5000 WHERE event_type='dispatch.active'",
    ] {
        let (f, _, _) = later();
        assert!(snapshot(&f, "main").is_object());
        f.mutate(update);
        assert!(snapshot(&f, "main").is_null(), "{update}");
        assert!(roster(&f, "main").is_null(), "{update}");
    }
}

#[test]
fn r2457_a_one_nano_shortfall_discloses_the_complete_pair_without_an_offer() {
    let (f, _, _) = closed("278", 14);
    let history = snapshot(&f, "main");
    assert_eq!(history["reason"], "budget");
    assert_eq!(history["committedNano"], "119");
    assert_eq!(history["branches"][0]["settlementOrder"], "childFirst");
    let (f, _, _) = closed("279", 14);
    assert!(snapshot(&f, "main").is_null());
    assert!(roster(&f, "main").is_object());
    let (f, _, _) = running("240");
    let history = snapshot(&f, "main");
    assert_eq!(history["reason"], "budget");
    assert_eq!(history["branches"][0]["leaf"]["state"], "running");
    assert_eq!(f.reserve(), "240");
}

#[test]
fn r2457_eighth_branch_is_visible_in_assignment_order_but_an_incomplete_roster_is_not() {
    let f = setup("Codex", "2000");
    let mut ids = vec![f.accept()];
    for _ in 1..8 {
        ids.push(appoint(&f));
    }
    let history = snapshot(&f, "main");
    assert_eq!(history["reason"], "branchLimit");
    assert_eq!(history["branchCount"], 8);
    assert_eq!(history["committedNano"], "720");
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(history["branches"][i]["taskId"], id.as_str());
    }
    assert!(roster(&f, "main").is_null());
    assert_eq!(f.count(), 9);
    f.mutate("DELETE FROM settings WHERE key GLOB 'delegate.plan.v1.sibling.*'");
    assert!(snapshot(&f, "main").is_null());
}

#[test]
fn r2931_coordinator_first_history_needs_the_original_coordinator_claim_and_report() {
    for damage in [
        "DELETE FROM events WHERE entity_id='@coordinator' AND event_type='dispatch.claimed'",
        "DELETE FROM events WHERE entity_id='@coordinator' AND event_type='dispatch.stopping'",
        "UPDATE events SET run_id='foreign' WHERE entity_id='@coordinator' AND event_type='dispatch.stopping'",
    ] {
        let (f, branch, _) = later();
        assert!(snapshot(&f, "main").is_object());
        let held = f.reserve();
        let tasks = f.count();
        f.mutate(&damage.replace("@coordinator", &branch.dispatch_id));
        assert!(snapshot(&f, "main").is_null(), "{damage}");
        assert!(roster(&f, "main").is_null(), "{damage}");
        assert_eq!(f.reserve(), held);
        assert_eq!(f.count(), tasks);
    }
}
