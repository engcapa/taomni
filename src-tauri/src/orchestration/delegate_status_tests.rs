//! Exercise the actual plan, installation of the narrow parent grant,
//! lease admission and completion transaction. No subprocess or network.
use super::*;
use crate::orchestration::{
    contract::{PrincipalRole, WorkerDoneParams, WorkerOutcome},
    ipc::{cli_pairing, handle_ipc_envelope},
    scheduler::ClaimedDispatch,
};

fn request(agent: &str) -> Value {
    let mut data = proposal();
    data["leadAgent"] = json!(agent);
    data["delegateBudget"]["childStatus"] = json!(true);
    data["requestedScope"] = json!(["worktree:read", "delegate.task", "delegate.status"]);
    data
}

fn propose(owner: &OrchestrationService, agent: &str) -> Value {
    let planned = call(owner, "main", "run.plan", request(agent));
    assert!(planned.ok, "{:?}", planned.error);
    let task = &owner.subscribe("main").unwrap().tasks[0];
    assert_eq!(task["delegatePlan"]["budget"]["childStatus"], true);
    assert_eq!(task["requestedScope"], request(agent)["requestedScope"]);
    json!({"runId":task["runId"],"decision":"approve","approvedScope":task["requestedScope"],
        "expectedProjectId":"repo","expectedBaseRef":"main","delegateReview":task["delegatePlan"]["review"]})
}

struct Fixture {
    service: std::sync::Arc<OrchestrationService>,
    _root: tempfile::TempDir,
    parent: ClaimedDispatch,
    cli: String,
    token: String,
    original: Value,
    child: String,
}

impl Fixture {
    fn new(agent: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let service =
            std::sync::Arc::new(OrchestrationService::open_persistent(root.path(), "g").unwrap());
        let approval = propose(&service, agent);
        let result = call(&service, "main", "run.approve", approval);
        assert!(result.ok, "{:?}", result.error);
        let parent = service
            .commit(|s| {
                let (p, _) = billing_admission::claim(s, true, now_ms())?.unwrap();
                s.mark_dispatch_active(&p.dispatch_id, now_ms())?;
                Ok(p)
            })
            .unwrap();
        let source = service
            .leases
            .issue(
                format!("coordinator:{}", parent.task_id),
                PrincipalRole::Coordinator,
                service.generation(),
                service.instance_id(),
                Some(parent.run_id.clone()),
                Some(parent.dispatch_id.clone()),
                parent.epoch as u64,
                "cli",
                now_ms(),
            )
            .unwrap();
        let token = service
            .leases
            .issue_delegate(&source, now_ms())
            .unwrap()
            .token;
        let original = json!({"action":"delegate.task","runId":parent.run_id,"parentTaskId":parent.task_id,
            "agentId":agent,"title":"private-sample","requestedScope":["worktree:read"],
            "spec":{"objective":"private-sample"},"strictBudget":true});
        let mut f = Self {
            service,
            _root: root,
            parent,
            cli: source.token,
            token,
            original,
            child: String::new(),
        };
        let result = f.execute(&f.token, true, "a".repeat(64), f.original.clone());
        assert!(result.ok, "{:?}", result.error);
        let receipt = result.result.unwrap();
        f.child = receipt["taskId"].as_str().unwrap().to_owned();
        assert_eq!(receipt["state"], "ready");
        f
    }

    fn execute(&self, token: &str, delegate: bool, id: String, p: Value) -> OrchestrationResponse {
        let capabilities = if delegate {
            json!([AUDIENCE, cli_pairing()])
        } else {
            json!([cli_pairing()])
        };
        let envelope = json!({
            "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":self.service.instance_id(),
                "leaseToken":token,"capabilities":capabilities},
            "request":{"requestId":id,"command":"domain.execute","protocol":ORCHESTRATION_PROTOCOL_V1,"params":p}
        });
        handle_ipc_envelope(&self.service, &self.service.leases, &envelope, "cli")
    }

    fn query(&self) -> Value {
        json!({"action":"delegate.status","runId":self.parent.run_id,"parentTaskId":self.parent.task_id,
               "taskId":self.child,"creationId":"a".repeat(64)})
    }

    fn id() -> String {
        format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        )
    }

    fn status(&self) -> OrchestrationResponse {
        self.execute(&self.token, true, Self::id(), self.query())
    }

    fn assert(&self, state: &str, attempt: u64, outcome: &str) {
        let result = self.status();
        assert!(result.ok, "{state} {:?}", result.error);
        let data = result.result.unwrap();
        assert_eq!(
            data,
            json!({"taskId":self.child,"state":state,"attempt":attempt,"outcome":outcome})
        );
        for word in [
            "lease-",
            "private-sample",
            "agentId",
            "output",
            "scope",
            "grant",
            "reason",
            "title",
            "cost",
        ] {
            assert!(!data.to_string().contains(word));
        }
    }

    fn claim(&self) -> ClaimedDispatch {
        let (c, _) = self
            .service
            .commit(|s| Ok(billing_admission::claim(s, true, now_ms())?.unwrap()))
            .unwrap();
        assert_eq!(c.task_id, self.child);
        c
    }
    fn start(&self, c: &ClaimedDispatch) {
        self.service
            .commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
    }
    fn report(&self, c: &ClaimedDispatch, outcome: WorkerOutcome) {
        self.service
            .commit(|s| {
                let revision: i64 = s
                    .conn
                    .query_row(
                        "SELECT revision FROM tasks WHERE id=?1",
                        [&self.child],
                        |r| r.get(0),
                    )
                    .unwrap();
                s.worker_done(
                    &WorkerDoneParams {
                        task_id: c.task_id.clone(),
                        dispatch_id: c.dispatch_id.clone(),
                        revision: revision.to_string(),
                        outcome,
                        evidence_refs: vec!["not-disclosed".into()],
                    },
                    now_ms(),
                )
                .map(drop)
            })
            .unwrap();
    }
    fn mutate(&self, sql: &str) {
        self.service
            .commit(|s| {
                assert!(s.conn.execute(sql, []).unwrap() > 0, "{sql}");
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn r581_status_is_off_for_legacy_scopes_and_requires_its_own_personal_plan() {
    let root = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(root.path(), "g").unwrap();
    assert!(!call(&svc, "detached", "run.plan", request("Codex")).ok);
    for change in [
        json!({"requestedScope":["worktree:read","delegate.status"]}),
        json!({"requestedScope":["worktree:read","delegate.task"]}),
        json!({"requestedScope":["worktree:read","delegate.task","delegate.status","worktree:write"]}),
        json!({"requestedScope":["delegate.status","delegate.task","delegate.status"]}),
        json!({"delegateBudget":{"limitNano":"200","turnNano":"80"}}),
        json!({"delegateBudget":{"limitNano":"200","turnNano":"80","childStatus":false}}),
        json!({"delegateBudget":{"limitNano":"200","turnNano":"80","childStatus":null}}),
        json!({"delegateBudget":{"limitNano":"200","turnNano":"80","childStatus":"true"}}),
    ] {
        let mut proposal = request("Codex");
        proposal
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        assert!(!call(&svc, "main", "run.plan", proposal).ok, "{change}");
    }
    let mut bypass = proposal();
    bypass["requestedScope"] = request("Codex")["requestedScope"].clone();
    assert!(!call(&svc, "main", "run.plan", bypass).ok);
    let approval = propose(&svc, "Codex");
    for change in [
        json!({"approvedScope":["worktree:read","delegate.task"]}),
        json!({"approvedScope":["worktree:read","delegate.status"]}),
        json!({"delegateReview":"e".repeat(64)}),
    ] {
        let mut data = approval.clone();
        data.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        assert!(!call(&svc, "main", "run.approve", data).ok);
    }
    assert!(!call(&svc, "detached", "run.approve", approval.clone()).ok);
    assert!(call(&svc, "main", "run.approve", approval).ok);
    let other = tempfile::tempdir().unwrap();
    let legacy = OrchestrationService::open_persistent(other.path(), "g").unwrap();
    let (id, decision) = stage(&legacy);
    assert!(call(&legacy, "main", "run.approve", decision).ok);
    assert!(check_status(&legacy.store_guard().unwrap(), &id).is_err());
}

#[test]
fn r581_read_only_progress_rechecks_the_parent_and_never_increases_reservations() {
    for agent in ["Claude Code", "Codex", "ACP · Gemini"] {
        let f = Fixture::new(agent);
        let held = || {
            f.service
                .store_guard()
                .unwrap()
                .query_budget_status(&format!("run:{}", f.parent.run_id))
                .unwrap()
                .reserved_nano
        };
        assert_eq!(held(), "160");
        f.assert("queued", 0, "pending");
        f.assert("queued", 0, "pending");
        assert_eq!(held(), "160");
        let c = f.claim();
        f.assert("starting", 1, "pending");
        f.start(&c);
        f.assert("running", 1, "pending");
        assert_eq!(held(), "160");
        f.report(&c, WorkerOutcome::Succeeded);
        f.assert("stopping", 1, "pending");
        f.service
            .commit(|s| s.confirm_stop(&c.dispatch_id, now_ms()))
            .unwrap();
        f.assert("finished", 1, "succeeded");
        let s = f.service.store_guard().unwrap();
        assert_eq!(
            s.conn
                .query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT COUNT(*) FROM idempotency_keys WHERE entity_ref='delegate.status'
           AND json_type(receipt_json,'$.result')='null'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            6
        );
    }
}

#[test]
fn r581_no_status_can_be_cached_guessed_rebound_or_read_as_a_general_cli_call() {
    let f = Fixture::new("Codex");
    let once = Fixture::id();
    assert!(f.execute(&f.token, true, once.clone(), f.query()).ok);
    assert!(!f.execute(&f.token, true, once, f.query()).ok);
    assert!(!f.execute(&f.token, true, "a".repeat(64), f.query()).ok);
    assert!(!f.execute(&f.cli, false, Fixture::id(), f.query()).ok);
    assert!(!f.execute(&f.cli, true, Fixture::id(), f.query()).ok);
    assert!(!call(&f.service, "main", "domain.execute", f.query()).ok);
    for (key, value) in [
        ("runId", json!("other")),
        ("parentTaskId", json!("other")),
        ("taskId", json!(f.parent.task_id)),
        ("taskId", json!(format!("task-{}", "0".repeat(32)))),
        ("taskId", json!("*")),
        ("creationId", json!("b".repeat(64))),
        ("creationId", json!("A".repeat(64))),
        ("includeOutput", json!(true)),
        ("list", json!(true)),
        ("scope", json!(["worktree:write"])),
        ("title", json!("foo")),
    ] {
        let mut q = f.query();
        q[key] = value;
        let result = f.execute(&f.token, true, Fixture::id(), q);
        assert!(!result.ok && result.result.is_none(), "{key}");
    }
    f.assert("queued", 0, "pending");
}

#[test]
fn r581_ambiguous_exit_and_stop_requests_do_not_imply_child_success() {
    let f = Fixture::new("Codex");
    let c = f.claim();
    f.start(&c);
    f.service
        .commit(|s| s.abandon_dispatch(&c.dispatch_id, now_ms()))
        .unwrap();
    f.assert("fenced", 1, "unknown");
    let f = Fixture::new("Codex");
    f.service
        .commit(|s| s.cancel_task(&f.child, now_ms()))
        .unwrap();
    f.assert("finished", 0, "cancelled");
    let f = Fixture::new("Codex");
    let c = f.claim();
    f.start(&c);
    f.report(&c, WorkerOutcome::Failed);
    f.assert("stopping", 1, "pending");
    f.service
        .commit(|s| s.confirm_stop(&c.dispatch_id, now_ms()))
        .unwrap();
    f.assert("finished", 1, "failed");
    f.mutate("DELETE FROM events WHERE event_type='dispatch.settled'");
    assert!(!f.status().ok);
}

#[test]
fn r2820_cancelled_child_can_be_rechecked_after_a_personal_retry_until_revocation() {
    for agent in ["Claude Code", "Codex", "ACP · Gemini"] {
        let f = Fixture::new(agent);
        let child = f.claim();
        f.start(&child);
        let request = |command: &str| {
            let result = call(&f.service, "main", command, json!({"taskId":f.child}));
            assert!(result.ok, "{command} {:?}", result.error);
        };
        request("worker.stop");
        f.assert("stopping", 1, "pending");
        f.service
            .commit(|s| s.confirm_stop(&child.dispatch_id, now_ms()))
            .unwrap();
        f.assert("finished", 1, "cancelled");
        request("worker.retry");
        let reserved = || {
            f.service
                .store_guard()
                .unwrap()
                .query_budget_status(&format!("run:{}", f.parent.run_id))
                .unwrap()
                .reserved_nano
        };
        let before = reserved();
        f.assert("queued", 1, "pending");
        f.assert("queued", 1, "pending");
        assert_eq!(reserved(), before);
        request("worker.stop");
        f.assert("finished", 1, "cancelled");
        request("worker.retry");
        f.assert("queued", 1, "pending");
        f.mutate("UPDATE grants SET revoked_at=1 WHERE parent_grant_id IS NULL");
        let result = f.status();
        assert!(!result.ok && result.result.is_none());
    }
}

#[test]
fn r2820_automatic_and_explicit_failure_retries_need_their_original_evidence() {
    let f = Fixture::new("Codex");
    let child = f.claim();
    let state = f
        .service
        .commit(|s| s.record_start_failure(&child.dispatch_id, "temporary", now_ms()))
        .unwrap();
    assert_eq!(state, "ready");
    f.assert("queued", 1, "pending");
    f.mutate("DELETE FROM events WHERE event_type='task.start_failed'");
    assert!(!f.status().ok);

    let f = Fixture::new("Codex");
    let child = f.claim();
    f.start(&child);
    f.report(&child, WorkerOutcome::Failed);
    f.service
        .commit(|s| s.confirm_stop(&child.dispatch_id, now_ms()))
        .unwrap();
    f.assert("finished", 1, "failed");
    assert!(
        call(
            &f.service,
            "main",
            "worker.retry",
            json!({"taskId":f.child})
        )
        .ok
    );
    f.assert("queued", 1, "pending");
    f.mutate("DELETE FROM events WHERE event_type='task.retried'");
    assert!(!f.status().ok);
}

#[test]
fn r2845_original_coordinator_sees_the_second_claim_failure_until_retry_or_revocation() {
    for agent in ["Claude Code", "Codex", "ACP · Gemini"] {
        let f = Fixture::new(agent);
        let first = f.claim();
        let failed_start = |c: &ClaimedDispatch, reason: &str| {
            f.service
                .commit(|s| s.record_start_failure(&c.dispatch_id, reason, now_ms()))
                .unwrap()
        };
        assert_eq!(failed_start(&first, "temporary"), "ready");
        f.assert("queued", 1, "pending");
        let second = f.claim();
        assert_ne!(first.dispatch_id, second.dispatch_id);
        f.assert("starting", 2, "pending");
        assert_eq!(
            failed_start(&second, "orch.error.pinnedRepoUnavailable"),
            "failed"
        );
        let reserved = || {
            f.service
                .store_guard()
                .unwrap()
                .query_budget_status(&format!("run:{}", f.parent.run_id))
                .unwrap()
                .reserved_nano
        };
        let before = reserved();
        f.assert("finished", 2, "failed");
        f.assert("finished", 2, "failed");
        assert_eq!(reserved(), before);
        assert!(
            call(
                &f.service,
                "main",
                "worker.retry",
                json!({"taskId":f.child})
            )
            .ok
        );
        f.assert("queued", 2, "pending");
        f.mutate("UPDATE grants SET revoked_at=1 WHERE parent_grant_id IS NULL");
        let result = f.status();
        assert!(!result.ok && result.result.is_none());
    }
}

#[test]
fn r581_a_different_child_grant_stale_creation_or_changed_scope_cannot_supply_status() {
    for change in [
        "UPDATE idempotency_keys SET expires_at=0 WHERE entity_ref='delegate.task'",
        "UPDATE idempotency_keys SET args_hash='unknown' WHERE entity_ref='delegate.task'",
        "UPDATE idempotency_keys SET receipt_json=json_set(receipt_json,'$.result.seq',-1) WHERE entity_ref='delegate.task'",
        "UPDATE idempotency_keys SET receipt_json=json_set(receipt_json,'$.result.taskId','other') WHERE entity_ref='delegate.task'",
        "UPDATE idempotency_keys SET receipt_json=json_set(receipt_json,'$.domainReplayBinding','different') WHERE entity_ref='delegate.task'",
        "UPDATE events SET projection_json='{}' WHERE entity_id IN (SELECT id FROM tasks WHERE parent_task_id IS NOT NULL) AND event_type='task.ready'",
        "DELETE FROM delegated_tasks",
        "UPDATE tasks SET title='other' WHERE parent_task_id IS NOT NULL",
        "UPDATE tasks SET requested_scope_json='[\"worktree:read\",\"delegate.task\"]' WHERE parent_task_id IS NOT NULL",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.delegateBudget.childStatus',json('false')) WHERE role='coordinator'",
        "UPDATE tasks SET requested_scope_json='[\"worktree:read\",\"delegate.task\"]' WHERE role='coordinator'",
        "UPDATE dispatches SET slot_held=0",
        "UPDATE grants SET actions_json='[\"worktree:read\",\"delegate.task\"]'",
        "UPDATE grants SET revoked_at=1",
    ] {
        let f = Fixture::new("Codex");
        f.mutate(change);
        let outcome = f.status();
        assert!(!outcome.ok && outcome.result.is_none(), "{change}");
    }
}

#[test]
fn r581_slot_replacement_vault_lock_and_private_lease_revocation_block_delivery() {
    let f = Fixture::new("Codex");
    f.assert("queued", 0, "pending");
    f.service.leases.revoke_for_dispatch(&f.parent.dispatch_id);
    assert!(!f.status().ok);
    let f = Fixture::new("Codex");
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(!f.status().ok);
    f.service.on_vault_unlocked();
    assert!(!f.status().ok);
    let f = Fixture::new("Codex");
    f.mutate("UPDATE dispatches SET epoch=epoch+1");
    assert!(!f.status().ok);
    let f = Fixture::new("Codex");
    f.service
        .commit(|s| s.cancel_task(&f.parent.task_id, now_ms()))
        .unwrap();
    assert!(!f.status().ok);
    let s = f.service.store_guard().unwrap();
    assert_eq!(
        s.conn
            .query_row("SELECT state FROM tasks WHERE id=?1", [&f.child], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
        "cancelled"
    );
}

#[test]
fn r581_fresh_release_rechecks_the_exact_result_after_waiting_for_the_writer() {
    use crate::orchestration::domain_replay;
    let f = Fixture::new("Codex");
    let epoch = f.service.vault_epoch();
    let actor = f
        .service
        .leases
        .verify(
            &f.token,
            "g",
            f.service.instance_id(),
            AUDIENCE,
            Some(1),
            now_ms(),
        )
        .unwrap();
    let req = OrchestrationRequest {
        command: "domain.execute".into(),
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: Fixture::id(),
        params: f.query(),
    };
    let old = f.status().result.unwrap();
    let release = |value: &Value| {
        domain_replay::verify_live_release(&f.service, &actor, &req, value, epoch, || Ok(()))
    };
    release(&old).unwrap();
    let claim = f.claim();
    f.start(&claim);
    assert!(release(&old).is_err());
    let current = f.status().result.unwrap();
    release(&current).unwrap();
    f.mutate("UPDATE tasks SET attempt_count=42 WHERE parent_task_id IS NOT NULL");
    assert!(release(&current).is_err());
}

#[test]
fn r581_only_explicit_status_plans_offer_the_second_tool_to_approved_peers() {
    use crate::orchestration::delegate_server::Server;
    let env = [
        "TAOMNI_RUN_ID",
        "TAOMNI_TASK_ID",
        "TAOMNI_DISPATCH_ID",
        "TAOMNI_AGENT_ID",
        "TAOMNI_PROFILE_DIR",
        "TAOMNI_CLI_BIN",
        "TAOMNI_LEASE_FILE",
        "TAOMNI_DELEGATE_STATUS",
    ]
    .into_iter()
    .zip([
        "run",
        "p",
        "d",
        "Codex",
        "/profile",
        "/bin/taomni-cli",
        "/base/.leases/d/d.lease",
        "1",
    ])
    .map(|(k, v)| (k.into(), v.into()))
    .collect::<Vec<_>>();
    let old = Server::for_launch(
        true,
        "coordinator",
        &proposal()["requestedScope"].to_string(),
        &env,
    )
    .unwrap();
    assert!(!old.claude_config().contains("TAOMNI_DELEGATE_STATUS"));
    assert_eq!(
        old.codex_config()["mcp_servers"]["taomni"]["enabled_tools"],
        json!(["delegate_task"])
    );
    let scope = request("Codex")["requestedScope"].to_string();
    let server = Server::for_launch(true, "coordinator", &scope, &env).unwrap();
    let cc: Value = serde_json::from_str(&server.claude_config()).unwrap();
    assert_eq!(
        cc["mcpServers"]["taomni"]["env"]["TAOMNI_DELEGATE_STATUS"],
        "1"
    );
    assert_eq!(
        server.codex_config()["mcp_servers"]["taomni"]["enabled_tools"],
        json!(["delegate_task", "delegate_status"])
    );
    assert!(
        server.acp_config()["env"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| *v == json!({"name":"TAOMNI_DELEGATE_STATUS","value":"1"}))
    );
    assert!(Server::for_launch(true, "worker", &scope, &env).is_none());
    assert!(
        Server::for_launch(
            true,
            "coordinator",
            r#"["worktree:read","delegate.status"]"#,
            &env
        )
        .is_none()
    );
}

#[test]
fn r2925_early_report_and_late_stop_preserve_the_original_successful_child() {
    for agent in ["Claude Code", "Codex", "ACP · Gemini"] {
        for start in [false, true] {
            let f = Fixture::new(agent);
            let child = f.claim();
            if start {
                f.start(&child);
            }
            f.report(&child, WorkerOutcome::Succeeded);
            f.assert("stopping", 1, "pending");
            // The report has already been accepted. A later stop request cannot
            // overwrite the outcome of this already-stopping dispatch.
            f.service
                .commit(|s| s.cancel_task(&f.child, now_ms()))
                .unwrap();
            f.service
                .commit(|s| s.confirm_stop(&child.dispatch_id, now_ms()))
                .unwrap();
            f.assert("finished", 1, "succeeded");
            let counts = f.service.store_guard().unwrap().conn.query_row(
                "SELECT count(*) FROM events WHERE entity_id=?1 AND event_type='dispatch.active'",
                [&child.dispatch_id], |r|r.get::<_,i64>(0)).unwrap();
            assert_eq!(counts, i64::from(start));
        }
    }
}

#[test]
fn r2926_original_direct_child_success_must_keep_the_current_claim_and_report() {
    for mutation in [
        "DELETE FROM events WHERE event_type='dispatch.claimed' AND entity_id='@child'",
        "DELETE FROM events WHERE event_type='dispatch.stopping' AND entity_id='@child'",
        "UPDATE events SET run_id='foreign' WHERE event_type='dispatch.stopping' AND entity_id='@child'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.outcome','failed') WHERE event_type='dispatch.stopping' AND entity_id='@child'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','foreign') WHERE event_type='dispatch.claimed' AND entity_id='@child'",
        "UPDATE events SET seq=(SELECT max(seq)+5 FROM events) WHERE event_type='dispatch.stopping' AND entity_id='@child'",
        "INSERT INTO fenced_dispatch_exits(dispatch_id,confirmed_at_ms,pid) SELECT id,created_at+1,NULL FROM dispatches WHERE id='@child'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,NULL,entity_id,1,'dispatch.fenced_exit_confirmed',json_object('dispatchId',entity_id,'confirmedAtMs',created_at),created_at FROM events WHERE entity_id='@child' AND event_type='dispatch.claimed'",
    ] {
        let f = Fixture::new("Codex");
        let child = f.claim();
        f.start(&child);
        f.report(&child, WorkerOutcome::Succeeded);
        f.service
            .commit(|s| s.confirm_stop(&child.dispatch_id, now_ms()))
            .unwrap();
        f.assert("finished", 1, "succeeded");
        f.mutate(&mutation.replace("@child", &child.dispatch_id));
        let before = f
            .service
            .store_guard()
            .unwrap()
            .query_budget_status(&format!("run:{}", f.parent.run_id))
            .unwrap()
            .reserved_nano;
        let result = f.status();
        assert!(!result.ok && result.result.is_none(), "{mutation}");
        let store = f.service.store_guard().unwrap();
        assert_eq!(
            store
                .query_budget_status(&format!("run:{}", f.parent.run_id))
                .unwrap()
                .reserved_nano,
            before
        );
        assert_eq!(
            store
                .conn
                .query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            store
                .conn
                .query_row("SELECT count(*) FROM dispatches", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
    }
}
