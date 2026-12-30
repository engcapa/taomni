//! The main window may create a coordinator under an approved root.
//! An actual delegate capability can only add one lower-privilege leaf.
use super::*;
use crate::orchestration::{
    contract::{PrincipalRole, SubmissionState},
    ipc::{cli_pairing, handle_ipc_envelope},
    scheduler::ClaimedDispatch,
};
use std::sync::Arc;

struct Fixture {
    owner: Arc<OrchestrationService>,
    root: ClaimedDispatch,
    dir: tempfile::TempDir,
}

fn claim(owner: &OrchestrationService) -> ClaimedDispatch {
    owner
        .commit(|s| {
            let (child, _) = billing_admission::claim(s, true, now_ms())?.expect("eligible task");
            s.mark_dispatch_active(&child.dispatch_id, now_ms())?;
            s.record_submission(&child.dispatch_id, SubmissionState::Accepted, now_ms())?;
            Ok(child)
        })
        .unwrap()
}

fn setup(agent: &str, limit: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(dir.path(), "g").unwrap());
    let mut plan = proposal();
    plan["leadAgent"] = json!(agent);
    plan["requestedScope"] = json!(["worktree:read", "delegate.task", "delegate.status"]);
    plan["delegateBudget"]["childStatus"] = json!(true);
    plan["delegateBudget"]["limitNano"] = json!(limit);
    let proposed = call(&owner, "main", "run.plan", plan);
    assert!(proposed.ok, "{:?}", proposed.error);
    let task = &owner.subscribe("main").unwrap().tasks[0];
    let approved = call(
        &owner,
        "main",
        "run.approve",
        json!({"runId":task["runId"],"decision":"approve",
        "approvedScope":task["requestedScope"],"expectedProjectId":"repo","expectedBaseRef":"main",
        "delegateReview":task["delegatePlan"]["review"]}),
    );
    assert!(approved.ok, "{:?}", approved.error);
    let root = claim(&owner);
    Fixture { dir, owner, root }
}

impl Fixture {
    fn projection(&self, window: &str) -> Value {
        let snapshot = self.owner.subscribe(window).unwrap();
        snapshot
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == self.root.task_id)
            .map(|t| t["subCoordinator"].clone())
            .unwrap_or(Value::Null)
    }

    fn request(&self) -> Value {
        let review = self.projection("main");
        assert_eq!(review["parentTaskId"], self.root.task_id, "{review}");
        assert_eq!(review["dispatchId"], self.root.dispatch_id);
        assert_eq!(review["turnNano"], "80");
        assert_eq!(review["committedNano"], "80");
        json!({"runId":self.root.run_id,"parentTaskId":self.root.task_id,"agentId":review["agentId"],
            "title":"Inspect public labels","requestedScope":["worktree:read","delegate.task"],
            "spec":{"delegateUnder":{"review":review,"confirmed":true,"oneReadOnlyChild":true}}})
    }

    fn accept(&self) -> String {
        let result = call(&self.owner, "main", "task.create", self.request());
        assert!(result.ok, "{:?}", result.error);
        let reply = result.result.unwrap();
        assert_eq!(reply["state"], "ready");
        reply["taskId"].as_str().unwrap().to_owned()
    }

    fn reserve(&self) -> String {
        self.owner
            .store_guard()
            .unwrap()
            .query_budget_status(&format!("run:{}", self.root.run_id))
            .unwrap()
            .reserved_nano
    }

    fn mutate(&self, sql: &str) {
        self.owner
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(sql)
            .unwrap();
    }

    fn tokens(&self, child: &ClaimedDispatch) -> (String, String) {
        let regular = self
            .owner
            .leases
            .issue(
                format!("coordinator:{}", child.task_id),
                PrincipalRole::Coordinator,
                self.owner.generation(),
                self.owner.instance_id(),
                Some(child.run_id.clone()),
                Some(child.dispatch_id.clone()),
                child.epoch as u64,
                "cli",
                now_ms(),
            )
            .unwrap();
        let delegate = self
            .owner
            .leases
            .issue_delegate(&regular, now_ms())
            .unwrap();
        (regular.token, delegate.token)
    }

    fn invoke(&self, token: &str, pair: bool, id: char, action: Value) -> OrchestrationResponse {
        let caps = if pair {
            json!([AUDIENCE, cli_pairing()])
        } else {
            json!([cli_pairing()])
        };
        handle_ipc_envelope(
            &self.owner,
            &self.owner.leases,
            &json!({
                "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":self.owner.instance_id(),
                  "leaseToken":token,"capabilities":caps},
                "request":{"protocol":ORCHESTRATION_PROTOCOL_V1,"requestId":id.to_string().repeat(64),
                    "command":"domain.execute","params":action}
            }),
            "cli",
        )
    }

    fn count(&self) -> u32 {
        self.owner
            .store_guard()
            .unwrap()
            .conn
            .query_row("SELECT count(*) FROM tasks", [], |r| r.get(0))
            .unwrap()
    }
}

fn leaf(task: &ClaimedDispatch) -> Value {
    json!({"action":"delegate.task","runId":task.run_id,"parentTaskId":task.task_id,"agentId":"Codex",
        "title":"Compare public labels","spec":{"objective":"Compare public labels"},
        "requestedScope":["worktree:read"],"strictBudget":true})
}

#[test]
fn r636_personal_review_creates_one_subordinate_and_one_read_only_leaf_with_independent_holds() {
    let f = setup("Codex", "640");
    assert!(f.projection("side").is_null());
    let child = f.accept();
    assert!(f.projection("main").is_null());
    assert_eq!(f.reserve(), "160");
    let middle = claim(&f.owner);
    assert_eq!(middle.task_id, child);
    assert_eq!(f.reserve(), "160");
    let (regular, token) = f.tokens(&middle);
    let op = leaf(&middle);
    assert!(!f.invoke(&regular, false, 'a', op.clone()).ok);
    let result = f.invoke(&token, true, 'a', op.clone());
    assert!(result.ok, "{:?}", result.error);
    let answer = result.result.unwrap();
    assert_eq!(answer["effectiveActions"], json!(["worktree:read"]));
    assert_eq!(
        f.invoke(&token, true, 'a', op.clone()).result,
        Some(answer.clone())
    );
    assert!(!f.invoke(&token, true, 'b', op).ok);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "240");
    let worker = claim(&f.owner);
    assert_eq!(worker.task_id, answer["taskId"]);
    assert_eq!(f.reserve(), "240");
    let store = f.owner.store_guard().unwrap();
    let rows:Vec<(i64,String,String,bool)>=store.conn.prepare(
        "SELECT t.depth,t.role,g.actions_json,g.parent_grant_id IS NOT NULL FROM tasks t
          JOIN dispatches d ON d.task_id=t.id JOIN grants g ON g.id=d.grant_set_id ORDER BY t.depth")
        .unwrap().query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap()
        .collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, 0);
    assert!(!rows[0].3);
    assert_eq!(
        rows[1],
        (
            1,
            "coordinator".into(),
            json!(["worktree:read", "delegate.task"]).to_string(),
            true
        )
    );
    assert_eq!(
        rows[2],
        (
            2,
            "worker".into(),
            json!(["worktree:read"]).to_string(),
            true
        )
    );
    let audit: String = store
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='delegate.subCoordinator.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!audit.contains("public labels"));
    assert!(!audit.contains(&token));
}

#[test]
fn r636_no_private_offer_without_two_more_turns_an_accepted_root_and_a_live_grant() {
    assert!(setup("Codex", "239").projection("main").is_null());
    let exact = setup("Claude Code", "240");
    assert_eq!(exact.projection("main")["limitNano"], "240");
    for sql in [
        "UPDATE dispatches SET submission='sent_unobserved'",
        "UPDATE dispatches SET slot_held=0",
        "UPDATE grants SET revoked_at=1",
        "UPDATE tasks SET requested_scope_json='[\"worktree:read\",\"delegate.task\"]'",
        "UPDATE runs SET coordinator_principal='someone-else'",
        "DELETE FROM settings WHERE key GLOB 'delegate.plan.v1.*'",
        "UPDATE budget_reservations SET reserved_nano='79' WHERE turn_id='turn-1'",
    ] {
        let f = setup("Codex", "320");
        let decision = f.request();
        f.mutate(sql);
        assert!(f.projection("main").is_null(), "{sql}");
        assert!(!call(&f.owner, "main", "task.create", decision).ok);
        assert_eq!(f.count(), 1);
    }
}

#[test]
fn r636_child_assignment_refuses_retargeting_fields_foreign_owner_and_replayed_permissions() {
    let f = setup("Codex", "640");
    let input = f.request();
    assert!(!call(&f.owner, "side", "task.create", input.clone()).ok);
    for field in ["review", "confirmed", "oneReadOnlyChild", "role"] {
        let mut changed = input.clone();
        changed["spec"]["delegateUnder"][field] = json!(false);
        assert!(!call(&f.owner, "main", "task.create", changed).ok);
    }
    for (key, value) in [
        ("runId", json!("other")),
        ("agentId", json!("Claude Code")),
        ("branch", json!("other")),
        ("parentTaskId", json!("sibling")),
        ("requestedScope", json!(["worktree:read", "worktree:write"])),
        ("title", json!("archive\u{202e}")),
        ("dependsOn", json!(["foreign"])),
    ] {
        let mut changed = input.clone();
        changed[key] = value;
        assert!(!call(&f.owner, "main", "task.create", changed).ok);
    }
    for key in [
        "role",
        "accountScope",
        "estimatedTurnNano",
        "modelId",
        "worktreeRoot",
    ] {
        let mut changed = input.clone();
        changed["spec"][key] = json!("injected");
        assert!(!call(&f.owner, "main", "task.create", changed).ok);
    }
    assert_eq!(f.count(), 1);
    let success = call(&f.owner, "main", "task.create", input.clone());
    assert!(success.ok, "{:?}", success.error);
    assert!(!call(&f.owner, "main", "task.create", input).ok);
    assert_eq!(f.count(), 2);
}

#[test]
fn r636_approval_failure_rolls_back_role_grant_budget_and_personal_audit() {
    let f = setup("Codex", "640");
    f.mutate(
        "CREATE TRIGGER reject_sub BEFORE INSERT ON audit_log
        WHEN NEW.policy='delegate.subCoordinator.v1' BEGIN SELECT RAISE(ABORT,'blocked'); END;",
    );
    assert!(!call(&f.owner, "main", "task.create", f.request()).ok);
    assert_eq!(f.count(), 1);
    assert_eq!(f.reserve(), "80");
    let s = f.owner.store_guard().unwrap();
    let empty:u32=s.conn.query_row(
        "SELECT (SELECT count(*) FROM delegated_tasks)+(SELECT count(*) FROM settings WHERE key GLOB 'delegate.plan.v1.branch.*')",
        [],|r|r.get(0)).unwrap();
    assert_eq!(empty, 0);
    drop(s);
    f.mutate("DROP TRIGGER reject_sub");
    f.accept();
    assert_eq!(f.reserve(), "160");
}

#[path = "delegate_subplan_hosted.rs"]
mod hosted;
#[path = "delegate_subplan_security_tests.rs"]
mod security;

#[path = "delegate_alternate_tests.rs"]
mod alternate;
#[path = "delegate_sibling_tests.rs"]
mod siblings;
