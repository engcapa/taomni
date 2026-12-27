//! P0a end-to-end integration tests (TASK-04, 05, 06, 07b, 08, 09a, 14a).
//! Covers read-only secondary observers, cross-Run round-robin fairness across restarts,
//! Vault lock revocation, proxy pricing failure without direct fallback, and the continuous
//! `OrchestrationSupervisor` driving a real Git repo + isolated worktree + real `taomni-cli`
//! lead delegation + native permission approval + Run settlement.

use super::approval::{ApprovalDecisionInput, OperationPlan};
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, PrincipalRole,
};
use super::service::{OrchestrationClient, OrchestrationService};
use super::store::now_ms;
use super::supervisor::{OrchestrationSupervisor, SupervisorConfig};
use super::usage_ledger::refresh_pricing_via_route;
use serde_json::json;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

#[test]
fn task04_read_only_observer_and_events_resync_and_vault_lock_revocation() {
    let profile = tempfile::tempdir().unwrap();
    let writer =
        Arc::new(OrchestrationService::open_persistent(profile.path(), "gen-p0a").unwrap());
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());

    let create = writer.execute(
        &human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "req-ro-run".into(),
            command: "run.create".into(),
            params: json!({
                "projectId": "repo-ro",
                "baseRef": "main",
                "objective": "Read-only observer test",
                "leadAgent": "Claude Code"
            }),
        },
    );
    assert!(create.ok);
    let run_id = create.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();

    // Open secondary read-only observer on same profile (no writer lease).
    let reader = OrchestrationService::open_read_only(profile.path(), "gen-p0a").unwrap();
    assert!(reader.is_read_only());
    assert!(!reader.has_writer_lease());

    // Read-only commands succeed on secondary observer.
    let list = reader.execute(
        &human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "req-ro-list".into(),
            command: "run.list".into(),
            params: json!({}),
        },
    );
    assert!(list.ok, "{list:?}");
    assert_eq!(list.result.unwrap()["runs"].as_array().unwrap().len(), 1);

    // Mutating commands are strictly rejected on read-only observer.
    let denied = reader.execute(
        &human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "req-ro-mutate".into(),
            command: "run.archive".into(),
            params: json!({ "runId": run_id }),
        },
    );
    assert!(!denied.ok);
    assert_eq!(denied.error.unwrap().code, ErrorCode::Unauthorized);

    // Events gap (compacted past retention boundary) returns RESYNC_REQUIRED.
    writer
        .with_store(|store| {
            store
                .conn
                .execute(
                    "INSERT INTO events(seq, generation, run_id, entity_id, revision, event_type, projection_json, created_at)
                     VALUES (100, 'gen-p0a', NULL, 'e', 1, 'test.bump', '{}', 1000)",
                    [],
                )
                .map_err(|e| e.to_string())?;
            store
                .conn
                .execute("DELETE FROM events WHERE seq < 100", [])
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .unwrap();
    let gap = writer.execute(
        &human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "req-gap".into(),
            command: "events.since".into(),
            params: json!({ "generation": "gen-p0a", "afterSeq": "5" }),
        },
    );
    assert!(!gap.ok);
    assert_eq!(gap.error.unwrap().code, ErrorCode::ResyncRequired);

    // TASK-07b: Vault lock bumps epoch, revokes active leases, and expires open/allowed approvals.
    let (task_id, disp_id, appr_id) = writer
        .commit(|store| {
            let (tid, _, _) = store.create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Vault-guarded task".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:write".into()],
                    branch: Some("task/v".into()),
                },
                now_ms(),
            )?;
            let c = store.claim_next(now_ms())?.unwrap();
            store.mark_dispatch_active(&c.dispatch_id, now_ms())?;
            let (aid, hash, _) = store.create_approval(
                &OperationPlan {
                    run_id: run_id.clone(),
                    task_id: tid.clone(),
                    dispatch_id: c.dispatch_id.clone(),
                    target_id: "secret.cfg".into(),
                    command: "fs.write".into(),
                    canonical_args: json!({}),
                    person_only: false,
                    owner_label: "main".into(),
                    preview: json!({"summary": "edit", "target": "secret.cfg", "branch": "task/v"}),
                    expires_at_ms: Some(now_ms() + 60_000),
                },
                now_ms(),
            )?;
            store.decide_approval(
                &human,
                &ApprovalDecisionInput {
                    approval_id: aid.clone(),
                    expected_revision: 1,
                    expected_owner_label: "main".into(),
                    preview_hash: hash,
                    decision: "allow".into(),
                    reason: None,
                },
                now_ms(),
            )?;
            Ok((tid, c.dispatch_id, aid))
        })
        .unwrap();
    let lease = writer
        .leases
        .issue(
            "w",
            PrincipalRole::Worker,
            writer.generation(),
            writer.instance_id(),
            Some(run_id),
            Some(disp_id),
            1,
            "cli",
            now_ms(),
        )
        .unwrap();
    assert_eq!(writer.vault_epoch(), 1);
    assert!(writer.on_vault_locked(now_ms()).unwrap() >= 2);
    assert_eq!(writer.vault_epoch(), 2);
    assert!(
        writer
            .leases
            .verify(
                &lease.token,
                writer.generation(),
                writer.instance_id(),
                "cli",
                None,
                now_ms()
            )
            .is_err()
    );
    assert!(
        writer
            .commit(|s| s.consume_approval(&appr_id, now_ms()))
            .is_err()
    );
    let _ = task_id;
}

#[test]
fn task05_cross_run_round_robin_fairness_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("fair.db");
    let (r1, r2) = {
        let mut s = super::store::OrchestrationStore::open(&db, "g1").unwrap();
        let (r1, _) = s
            .create_run(
                "h",
                &CreateRunParams {
                    project_id: "p1".into(),
                    base_ref: "main".into(),
                    objective: "Run 1".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
            .unwrap();
        let (r2, _) = s
            .create_run(
                "h",
                &CreateRunParams {
                    project_id: "p2".into(),
                    base_ref: "main".into(),
                    objective: "Run 2".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_001,
            )
            .unwrap();
        // Queue 3 tasks in Run 1 first, then 2 tasks in Run 2.
        for i in 1..=3 {
            s.create_task(
                &CreateTaskParams {
                    run_id: r1.clone(),
                    title: format!("R1-T{i}"),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec![],
                    branch: None,
                },
                1_010 + i,
            )
            .unwrap();
        }
        for i in 1..=2 {
            s.create_task(
                &CreateTaskParams {
                    run_id: r2.clone(),
                    title: format!("R2-T{i}"),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec![],
                    branch: None,
                },
                1_020 + i,
            )
            .unwrap();
        }
        s.set_max_concurrent_slots(5);
        let c1 = s.claim_next(2_000).unwrap().unwrap();
        assert_eq!(c1.run_id, r1);
        let c2 = s.claim_next(2_000).unwrap().unwrap();
        assert_eq!(c2.run_id, r2, "Run 2 must not be starved by Run 1's queue");
        // Settle both cleanly before reopen so restart preserves fairness table without fencing.
        for c in [&c1, &c2] {
            s.mark_dispatch_active(&c.dispatch_id, 2_001).unwrap();
            s.worker_done(
                &super::contract::WorkerDoneParams {
                    task_id: c.task_id.clone(),
                    dispatch_id: c.dispatch_id.clone(),
                    revision: "2".into(),
                    outcome: super::contract::WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                2_002,
            )
            .unwrap();
            s.confirm_stop(&c.dispatch_id, 2_003).unwrap();
        }
        (r1, r2)
    };

    // Reopen store: Run 1 was claimed earlier than Run 2, so Run 1 goes next, then Run 2!
    // An ordinary restart preserves profile generation; changing it models a restore.
    let mut reopened = super::store::OrchestrationStore::open(&db, "g1").unwrap();
    let c3 = reopened.claim_next(3_000).unwrap().unwrap();
    assert_eq!(c3.run_id, r1);
    let c4 = reopened.claim_next(3_000).unwrap().unwrap();
    assert_eq!(c4.run_id, r2);
}

#[test]
fn task14a_pricing_refresh_rejects_broken_proxy_without_direct_fallback() {
    let err = refresh_pricing_via_route(
        Some("http://127.0.0.1:1"),
        false,
        "http://127.0.0.1:1/pricing.json",
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::RuntimeUnavailable);
    assert_eq!(err.message_key, "orch.error.pricingProxyFailed");
    assert_eq!(err.details.unwrap()["directFallbackUsed"], json!(false));
}

#[tokio::test]
#[ignore = "requires TAOMNI_QA_CLI binary and Linux UDS"]
async fn task05_08_09a_supervisor_lead_delegation_worktree_approval_and_settlement() {
    let cli = std::env::var("TAOMNI_QA_CLI").expect("set TAOMNI_QA_CLI");
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    let profile = root.path().join("profile");
    let wt_base = root.path().join("worktrees");
    std::fs::create_dir_all(&repo).unwrap();

    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "QA"],
        vec!["config", "user.email", "qa@example.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(repo.join("README.md"), "baseline\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "README.md"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["commit", "-qm", "init"])
            .status()
            .unwrap()
            .success()
    );

    let script = write_supervisor_harness_script(root.path());
    let service = Arc::new(OrchestrationService::open_persistent(&profile, "gen-sup").unwrap());
    let client = OrchestrationClient::new(service.clone());
    assert!(client.start_listener().unwrap());

    // Create Run with a single Lead Coordinator task that will dynamically delegate a child task via real taomni-cli!
    let (run_id, _lead_task) = service
        .commit(|s| {
            let (rid, _) = s.create_run(
                "human",
                &CreateRunParams {
                    project_id: repo.to_string_lossy().into_owned(),
                    base_ref: "main".into(),
                    objective: "Lead delegates child and settles".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            let (tid, _, _) = s.create_task(
                &CreateTaskParams {
                    run_id: rid.clone(),
                    title: "LEAD_DELEGATE".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({ "role": "coordinator" }),
                    requested_scope: vec!["worktree:read".into(), "worktree:write".into()],
                    branch: Some("task/lead".into()),
                },
                now_ms(),
            )?;
            Ok((rid, tid))
        })
        .unwrap();

    let sup = OrchestrationSupervisor::new(
        service.clone(),
        SupervisorConfig {
            claude_binary: script.to_string_lossy().into_owned(),
            cli_binary: Some(cli.into()),
            worktree_base_dir: wt_base,
            default_repo_root: None,
            proxy_url: None,
        },
    );

    // 1) Supervisor launches Lead task in isolated worktree -> Lead spawns child via `taomni-cli task-create` + settles.
    let lead_claim = sup
        .tick_claim_and_launch()
        .await
        .unwrap()
        .expect("lead claimed");
    let proof1 = sup
        .finish_or_idle_dispatch(&lead_claim.dispatch_id)
        .await
        .unwrap();
    assert!(proof1.expect("lead stopped").confirmed_exited);

    // 2) Supervisor launches delegated Child task -> Child requests native permission -> Supervisor opens Approval -> Human allows -> Child completes & Run settles!
    let child_claim = sup
        .tick_claim_and_launch()
        .await
        .unwrap()
        .expect("child claimed");
    // Poll briefly until child emits native permission request.
    let mut opened = vec![];
    for _ in 0..40 {
        opened = sup
            .sync_pending_permissions(&child_claim.dispatch_id, "main")
            .await
            .unwrap();
        if !opened.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(opened.len(), 1);
    let (appr_id, hash) = &opened[0];
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let dec = service.execute(
        &human,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "req-approve-child".into(),
            command: "approval.decide".into(),
            params: json!({
                "approvalId": appr_id,
                "expectedRevision": 1,
                "expectedOwnerLabel": "main",
                "previewHash": hash,
                "decision": "allow"
            }),
        },
    );
    assert!(dec.ok, "{dec:?}");
    sup.relay_approval_decision(&child_claim.dispatch_id, appr_id, true)
        .await
        .unwrap();
    let proof2 = sup
        .finish_or_idle_dispatch(&child_claim.dispatch_id)
        .await
        .unwrap();
    assert!(proof2.expect("child stopped").confirmed_exited);

    let snap = client.subscribe("main").unwrap();
    assert_eq!(snap.runs[0]["id"], run_id);
    assert_eq!(snap.runs[0]["state"], "settled");
    assert_eq!(snap.tasks.as_array().unwrap().len(), 2);
    assert!(
        snap.tasks
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["state"] == "completed")
    );

    sup.shutdown_all().await;
    client.shutdown();
}

fn write_supervisor_harness_script(dir: &Path) -> std::path::PathBuf {
    let script = dir.join("sup_cc.py");
    let code = r#"#!/usr/bin/env python3
import json, os, subprocess, sys

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def cli(args):
    with open(os.environ["TAOMNI_LEASE_FILE"], "r", encoding="utf-8") as fh:
        lease = fh.read().strip()
    p = subprocess.run(
        [os.environ["TAOMNI_CLI_BIN"], "orchestration", *args, "--profile-dir", os.environ["TAOMNI_PROFILE_DIR"], "--lease-stdin", "--json"],
        input=lease + "\n", text=True, capture_output=True, check=True,
    )
    out = json.loads(p.stdout.strip())
    assert out["ok"] is True, out
    return out

line = sys.stdin.readline()
frame = json.loads(line)
content = frame.get("message", {}).get("content", "")
emit({"type": "system", "subtype": "init", "session_id": "sup-sess-1", "claude_code_version": "2.1.358-sup"})
emit({"type": "user", "message": {"role": "user", "content": content}})

run_id = os.environ["TAOMNI_RUN_ID"]
task_id = os.environ["TAOMNI_TASK_ID"]
disp_id = os.environ["TAOMNI_DISPATCH_ID"]

if "LEAD_DELEGATE" in content:
    cli(["progress", "--task-id", task_id, "--note", "Delegating child task"])
    cli(["task-create", "--run-id", run_id, "--title", "CHILD_WRITE", "--agent", "Claude Code", "--parent-task-id", task_id, "--scope", "worktree:read"])
    cli(["worker-done", "--task-id", task_id, "--dispatch-id", disp_id, "--revision", "3", "--outcome", "succeeded"])
    emit({"type": "result", "subtype": "success", "is_error": False})
else:
    emit({
        "type": "control_request", "request_id": "child-perm-1",
        "request": {"subtype": "can_use_tool", "tool_name": "Write", "tool_use_id": "t_child", "input": {"file_path": "child.txt"}},
    })
    resp = json.loads(sys.stdin.readline())
    assert resp["response"]["response"]["behavior"] == "allow"
    with open(os.path.join(os.getcwd(), "child.txt"), "w", encoding="utf-8") as fh:
        fh.write("child-approved-write")
    cli(["worker-done", "--task-id", task_id, "--dispatch-id", disp_id, "--revision", "2", "--outcome", "succeeded"])
    emit({"type": "result", "subtype": "success", "is_error": False})
"#;
    std::fs::write(&script, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}
