//! Owner-selected local adapter changes and one read-only extension. Use
//! real commands, lease validation and SQLite transactions without a CLI.
use super::*;

fn root(f: &Fixture, window: &str) -> Value {
    f.owner
        .subscribe(window)
        .unwrap()
        .tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == f.root.task_id)
        .cloned()
        .unwrap_or_default()
}

fn request(f: &Fixture) -> Value {
    let row = root(f, "main");
    let extra = &row["alternateCoordinator"];
    assert_eq!(extra.as_object().unwrap().len(), 3);
    assert_eq!(extra["signedLogin"], false);
    let view = row
        .get("additionalCoordinator")
        .unwrap_or(&row["subCoordinator"]);
    assert_ne!(extra["review"], view["review"]);
    let mut input = json!({"runId":f.root.run_id,"parentTaskId":f.root.task_id,
        "agentId":extra["targetAgentId"],"title":"Review public navigation",
        "requestedScope":["worktree:read","delegate.task"],
        "spec":{"delegateUnder":{"review":view,"alternate":extra,"confirmed":true,
            "oneReadOnlyChild":true,"approvedAgent":true,"approvedLogin":true}}});
    if view.get("siblings").is_some() {
        input["spec"]["delegateUnder"]["reviewedSiblings"] = json!(true);
    }
    input
}

pub(super) fn appoint(f: &Fixture) -> String {
    let next = request(f);
    let accepted = call(&f.owner, "main", "task.create", next.clone());
    assert!(accepted.ok, "{:?}", accepted.error);
    assert!(!call(&f.owner, "main", "task.create", next).ok);
    let reply = accepted.result.unwrap();
    assert_eq!(reply["state"], "ready");
    reply["taskId"].as_str().unwrap().into()
}

fn read(f: &Fixture, middle: &ClaimedDispatch, agent: &str) -> String {
    let (regular, token) = f.tokens(middle);
    let mut input = leaf(middle);
    input["agentId"] = json!(agent);
    let mut swapped = input.clone();
    swapped["agentId"] = json!(if agent == "Codex" {
        "Claude Code"
    } else {
        "Codex"
    });
    assert!(!f.invoke(&regular, false, 'b', input.clone()).ok);
    assert!(!f.invoke(&token, true, 'c', swapped).ok);
    let accepted = f.invoke(&token, true, 'd', input.clone());
    assert!(accepted.ok, "{:?}", accepted.error);
    let answer = accepted.result.unwrap();
    assert_eq!(answer["effectiveActions"], json!(["worktree:read"]));
    assert_eq!(
        f.invoke(&token, true, 'd', input.clone()).result,
        Some(answer.clone())
    );
    assert!(!f.invoke(&token, true, 'e', input).ok);
    answer["taskId"].as_str().unwrap().into()
}

#[test]
fn r881_each_owner_selected_adapter_gets_one_leaf_on_its_own_login_and_grant() {
    for (lead, agent) in [("Claude Code", "Codex"), ("Codex", "Claude Code")] {
        let f = setup(lead, "640");
        assert!(root(&f, "side")["alternateCoordinator"].is_null());
        assert_eq!(request(&f)["agentId"], agent);
        let branch = appoint(&f);
        let middle = claim(&f.owner);
        assert_eq!(middle.task_id, branch);
        let child = read(&f, &middle, agent);
        let worker = claim(&f.owner);
        assert_eq!(worker.task_id, child);
        assert_eq!(f.reserve(), "240");
        let store = f.owner.store_guard().unwrap();
        let count:u32=store.conn.query_row(
            "SELECT COUNT(*) FROM tasks t JOIN dispatches d ON d.task_id=t.id
              JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id
              JOIN delegated_tasks dt ON dt.task_id=t.id AND dt.grant_id=g.parent_grant_id
              WHERE t.agent_id=?1 AND d.agent_id=t.agent_id AND t.depth IN (1,2)
              AND ((t.depth=1 AND t.role='coordinator' AND g.actions_json='[\"worktree:read\",\"delegate.task\"]')
                OR (t.depth=2 AND t.role='worker' AND g.actions_json='[\"worktree:read\"]'))",
            [agent],|row|row.get(0)).unwrap();
        assert_eq!(count, 2);
        assert_eq!(
            store
                .conn
                .query_row(
                    "SELECT lead_agent FROM runs WHERE id=?1",
                    [&middle.run_id],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            lead
        );
    }
}

#[test]
fn r881_only_the_original_main_owner_can_confirm_the_precise_target_and_login() {
    let f = setup("Codex", "640");
    let input = request(&f);
    assert!(!call(&f.owner, "side", "task.create", input.clone()).ok);
    assert!(
        !root(&f, "main")["alternateCoordinator"]
            .to_string()
            .contains("witness")
    );
    for field in [
        "approvedAgent",
        "approvedLogin",
        "oneReadOnlyChild",
        "confirmed",
        "alternate",
    ] {
        let mut changed = input.clone();
        changed["spec"]["delegateUnder"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(!call(&f.owner, "main", "task.create", changed).ok);
    }
    for (k, v) in [
        ("targetAgentId", json!("Codex")),
        ("targetAgentId", json!("Claude")),
        ("signedLogin", json!(true)),
        ("slot", json!("owner")),
        (
            "review",
            input["spec"]["delegateUnder"]["review"]["review"].clone(),
        ),
    ] {
        let mut changed = input.clone();
        changed["spec"]["delegateUnder"]["alternate"][k] = v;
        assert!(!call(&f.owner, "main", "task.create", changed).ok);
    }
    for agent in [
        "Codex",
        "Claude",
        "claude-code",
        "claude:example",
        "ACP · Gemini",
        "acp-v2",
        "Codex ",
    ] {
        let mut changed = input.clone();
        changed["agentId"] = json!(agent);
        assert!(!call(&f.owner, "main", "task.create", changed).ok);
    }
    assert_eq!(f.count(), 1);
    assert_eq!(f.reserve(), "80");
    let confirmed = call(&f.owner, "main", "task.create", input);
    assert!(confirmed.ok, "{:?}", confirmed.error);
}

#[test]
fn r881_additional_decisions_bind_each_adapter_and_the_complete_ordered_roster() {
    let f = setup("Codex", "640");
    let first = f.accept();
    let input = request(&f);
    assert_eq!(
        input["spec"]["delegateUnder"]["review"]["siblings"][0]["taskId"],
        first
    );
    let mut stale = input.clone();
    stale["spec"]["delegateUnder"]
        .as_object_mut()
        .unwrap()
        .remove("reviewedSiblings");
    assert!(!call(&f.owner, "main", "task.create", stale).ok);
    assert_eq!(claim(&f.owner).task_id, first);
    assert!(!call(&f.owner, "main", "task.create", input).ok);
    let second = appoint(&f);
    let row = root(&f, "main");
    assert_eq!(
        row["additionalCoordinator"]["siblings"],
        json!([
            {"taskId": first,"state":"running","leaf":null},
            {"taskId": second,"agentId":"Claude Code","state":"ready","leaf":null}
        ])
    );
    let mut changed = request(&f);
    changed["spec"]["delegateUnder"]["review"]["siblings"][1]
        .as_object_mut()
        .unwrap()
        .remove("agentId");
    assert!(!call(&f.owner, "main", "task.create", changed).ok);
    let third = super::siblings::appoint(&f);
    assert_ne!(second, third);
    assert_eq!(f.reserve(), "320");
    assert!(root(&f, "main")["alternateCoordinator"].is_null());
}

#[test]
fn r881_branch_retargeting_revocation_and_approval_loss_refuse_claim_without_a_new_hold() {
    for change in [
        "UPDATE tasks SET agent_id='Codex' WHERE depth=1",
        "UPDATE tasks SET agent_id='ACP · Gemini' WHERE depth=1",
        "UPDATE dispatches SET agent_id='Claude Code'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.alternate') WHERE key GLOB 'delegate.plan.v1.branch.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.alternate.login','changed') WHERE key GLOB 'delegate.plan.v1.branch.*'",
        "DELETE FROM audit_log WHERE policy='delegate.subCoordinator.v1'",
        "UPDATE grants SET revoked_at=1",
    ] {
        let f = setup("Codex", "640");
        let child = appoint(&f);
        f.mutate(change);
        assert!(
            super::super::subplan::verify(&f.owner.store_guard().unwrap(), &child, now_ms())
                .is_err(),
            "{change}"
        );
        assert_eq!(f.reserve(), "160");
        denied_claim(&f, &child, true, "80");
    }
}

#[test]
fn r881_a_queued_read_only_leaf_needs_the_original_adapter_approval_on_admission() {
    for change in [
        "UPDATE tasks SET agent_id='Codex' WHERE depth=2",
        "UPDATE tasks SET branch='different' WHERE depth=2",
        "UPDATE tasks SET parent_task_id=(SELECT id FROM tasks WHERE depth=0) WHERE depth=2",
        "UPDATE tasks SET title='Changed',branch='task/changed',spec_json=json_set(spec_json,'$.objective','Changed') WHERE depth=2",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.estimatedTurnNano','1') WHERE depth=2",
        "DELETE FROM settings WHERE key GLOB 'delegate.plan.v1.leaf.*'",
        "UPDATE settings SET updated_at=0 WHERE key GLOB 'delegate.plan.v1.leaf.*'",
        "UPDATE settings SET value_json='{}' WHERE key GLOB 'delegate.plan.v1.leaf.*'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.strictBudget',0) WHERE depth=2",
        "DELETE FROM audit_log WHERE policy='delegate.subCoordinator.v1'",
        "DELETE FROM settings WHERE key GLOB 'delegate.plan.v1.branch.*'",
    ] {
        let f = setup("Codex", "640");
        appoint(&f);
        let middle = claim(&f.owner);
        let id = read(&f, &middle, "Claude Code");
        assert_eq!(f.reserve(), "240");
        f.mutate(change);
        denied_claim(&f, &id, true, "160");
    }
    // A refused unmanaged claim releases the unused hold and can block
    // this task. Exercise it separately so no mutation is hidden by that block.
    let f = setup("Codex", "640");
    appoint(&f);
    let id = read(&f, &claim(&f.owner), "Claude Code");
    assert_eq!(f.reserve(), "240");
    denied_claim(&f, &id, false, "160");
}

fn denied_claim(f: &Fixture, id: &str, managed: bool, left: &str) {
    let result = f
        .owner
        .commit(|s| billing_admission::claim(s, managed, now_ms()));
    assert!(result.unwrap().is_none());
    let untouched:bool=f.owner.store_guard().unwrap().conn.query_row(
        "SELECT state='ready' AND active_dispatch_id IS NULL
           AND NOT EXISTS(SELECT 1 FROM dispatches WHERE task_id=?1)
           AND NOT EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=?1 AND state='reserved')
           FROM tasks WHERE id=?1",[id],|r|r.get(0)).unwrap();
    assert!(untouched);
    assert_eq!(f.reserve(), left);
}

#[test]
fn r881_atomic_failure_keeps_the_root_choice_and_its_budget_available() {
    let f = setup("Claude Code", "240");
    let input = request(&f);
    f.mutate("CREATE TRIGGER deny_alternate BEFORE INSERT ON audit_log WHEN NEW.policy='delegate.subCoordinator.v1'
        BEGIN SELECT RAISE(ABORT,'STOP'); END;");
    assert!(!call(&f.owner, "main", "task.create", input.clone()).ok);
    assert_eq!(f.count(), 1);
    assert_eq!(f.reserve(), "80");
    f.mutate("DROP TRIGGER deny_alternate");
    assert!(call(&f.owner, "main", "task.create", input).ok);
    assert!(root(&f, "main")["alternateCoordinator"].is_null());
    assert!(root(&setup("ACP · Gemini", "640"), "main")["alternateCoordinator"].is_null());
}
