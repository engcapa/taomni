//! Independent owner decisions, original budget authority and paired
//! internal delegation. No process or external model runs in these tests.
use super::*;

#[path = "delegate_settled_tests.rs"]
mod settled;

fn roster(f: &Fixture, window: &str) -> Value {
    f.owner
        .subscribe(window)
        .unwrap()
        .tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == f.root.task_id)
        .map(|task| task["additionalCoordinator"].clone())
        .unwrap_or(Value::Null)
}

fn extra(f: &Fixture) -> Value {
    let review = roster(f, "main");
    let siblings = review["siblings"].as_array().expect("live roster");
    let title = format!("Inspect public section {}", siblings.len() + 1);
    json!({"runId":f.root.run_id,"parentTaskId":f.root.task_id,"agentId":review["agentId"],
        "title":title,"requestedScope":["worktree:read","delegate.task"],
        "spec":{"delegateUnder":{"review":review,"confirmed":true,"oneReadOnlyChild":true,"reviewedSiblings":true}}})
}

pub(super) fn appoint(f: &Fixture) -> String {
    let input = extra(f);
    let response = call(&f.owner, "main", "task.create", input.clone());
    assert!(response.ok, "{:?}", response.error);
    let result = response.result.unwrap();
    assert_eq!(result["state"], "ready");
    assert!(!call(&f.owner, "main", "task.create", input).ok);
    result["taskId"].as_str().unwrap().to_owned()
}

#[test]
fn r791_the_original_and_additional_branch_can_each_create_one_separate_read_only_leaf() {
    let f = setup("Codex", "640");
    assert!(roster(&f, "main").is_null());
    let first = f.accept();
    assert!(f.projection("main").is_null());
    assert!(roster(&f, "side").is_null());
    let accepted = roster(&f, "main");
    assert_eq!(
        accepted["siblings"],
        json!([{"taskId":first,"state":"ready","leaf":null}])
    );
    let second = appoint(&f);
    assert_ne!(first, second);
    assert_eq!(f.reserve(), "240");
    let a = claim(&f.owner);
    let b = claim(&f.owner);
    assert_ne!(a.task_id, b.task_id);
    assert!([&first, &second].contains(&&a.task_id));
    assert!([&first, &second].contains(&&b.task_id));
    let running = roster(&f, "main");
    assert_eq!(running["siblings"][0]["state"], "running");
    assert_eq!(running["siblings"][1]["state"], "running");
    assert_ne!(running["review"], accepted["review"]);
    let (_, one) = f.tokens(&a);
    let (_, two) = f.tokens(&b);
    assert!(!f.invoke(&one, true, 'a', leaf(&b)).ok);
    let x = f.invoke(&one, true, 'b', leaf(&a));
    let y = f.invoke(&two, true, 'c', leaf(&b));
    assert!(x.ok && y.ok, "{:?}, {:?}", x.error, y.error);
    let x = x.result.unwrap();
    let y = y.result.unwrap();
    assert_ne!(x["taskId"], y["taskId"]);
    assert_eq!(x["effectiveActions"], json!(["worktree:read"]));
    assert_eq!(y["effectiveActions"], json!(["worktree:read"]));
    assert_eq!(f.invoke(&one, true, 'b', leaf(&a)).result, Some(x.clone()));
    assert!(!f.invoke(&one, true, 'd', leaf(&a)).ok);
    assert!(!f.invoke(&two, true, 'e', leaf(&b)).ok);
    assert_eq!(f.count(), 5);
    assert_eq!(f.reserve(), "400");
    let latest = roster(&f, "main");
    for row in latest["siblings"].as_array().unwrap() {
        assert_eq!(row["leaf"]["state"], "ready");
        let child = if row["taskId"] == a.task_id { &x } else { &y };
        assert_eq!(row["leaf"]["taskId"], child["taskId"]);
    }
    assert_ne!(latest["review"], running["review"]);
}

#[test]
fn r791_the_available_ceiling_includes_room_for_each_unissued_leaf_but_does_not_reserve_it() {
    for (limit, allowed) in [("399", false), ("400", true)] {
        let f = setup("Codex", limit);
        f.accept();
        assert_eq!(f.reserve(), "160");
        assert_eq!(!roster(&f, "main").is_null(), allowed);
        if allowed {
            appoint(&f);
            assert_eq!(f.reserve(), "240");
            assert!(roster(&f, "main").is_null());
        }
    }
}

#[test]
fn r791_dropped_branch_changed_grant_or_new_dispatch_invalidates_the_complete_approval() {
    let f = setup("Codex", "640");
    f.accept();
    let input = extra(&f);
    assert!(!call(&f.owner, "side", "task.create", input.clone()).ok);
    for key in ["reviewedSiblings", "confirmed", "oneReadOnlyChild"] {
        let mut missing = input.clone();
        missing["spec"]["delegateUnder"]
            .as_object_mut()
            .unwrap()
            .remove(key);
        assert!(!call(&f.owner, "main", "task.create", missing).ok);
        let mut denied = input.clone();
        denied["spec"]["delegateUnder"][key] = json!(false);
        assert!(!call(&f.owner, "main", "task.create", denied).ok);
    }
    let mut missing = input.clone();
    missing["spec"]["delegateUnder"]["review"]["siblings"] = json!([]);
    assert!(!call(&f.owner, "main", "task.create", missing).ok);
    let mut changed = input.clone();
    changed["spec"]["delegateUnder"]["review"]["siblings"][0]["taskId"] = json!("other");
    assert!(!call(&f.owner, "main", "task.create", changed).ok);
    let branch = claim(&f.owner);
    assert!(!call(&f.owner, "main", "task.create", input).ok);
    let current = extra(&f);
    assert_eq!(
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                rusqlite::params![now_ms(), branch.dispatch_id],
            )
            .unwrap(),
        1
    );
    assert!(roster(&f, "main").is_null());
    assert!(!call(&f.owner, "main", "task.create", current).ok);
    assert_eq!(f.count(), 2);
}

#[test]
fn r791_failed_assignment_rolls_back_without_removing_or_lending_the_previous_approval() {
    let f = setup("Codex", "640");
    let first = f.accept();
    let pending = extra(&f);
    f.mutate(
        "CREATE TRIGGER no_more BEFORE INSERT ON audit_log
        WHEN NEW.policy='delegate.subCoordinator.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;",
    );
    assert!(!call(&f.owner, "main", "task.create", pending).ok);
    assert_eq!(f.reserve(), "160");
    assert_eq!(f.count(), 2);
    f.mutate("DROP TRIGGER no_more;");
    let second = appoint(&f);
    assert_eq!(f.reserve(), "240");
    f.mutate("DELETE FROM settings WHERE key GLOB 'delegate.plan.v1.sibling.*'");
    assert!(roster(&f, "main").is_null());
    let s = f.owner.store_guard().unwrap();
    assert!(crate::orchestration::delegate_plan::subplan::verify(&s, &first, now_ms()).is_ok());
    assert!(crate::orchestration::delegate_plan::subplan::verify(&s, &second, now_ms()).is_err());
}

#[test]
fn r791_the_ordered_roster_is_bounded_and_an_unknown_or_incomplete_record_prevents_extension() {
    let f = setup("Codex", "2000");
    let mut members = vec![f.accept()];
    for _ in 1..8 {
        let view = roster(&f, "main");
        assert_eq!(view["siblings"].as_array().unwrap().len(), members.len());
        for (i, key) in members.iter().enumerate() {
            assert_eq!(view["siblings"][i]["taskId"], *key);
        }
        members.push(appoint(&f));
    }
    assert_eq!(f.count(), 9);
    assert_eq!(f.reserve(), "720");
    assert!(roster(&f, "main").is_null());
    let s = f.owner.store_guard().unwrap();
    for key in &members {
        crate::orchestration::delegate_plan::subplan::verify(&s, key, now_ms()).unwrap();
    }
}
