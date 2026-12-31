//! Integration tests & production-supervisor-driven 1/3/5-worker performance benchmark for
//! Taomni Agent Orchestration Platform (TASK-25 / AC-01–15, AC-17–19, CR-02/05/06/17).

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};
use taomni_lib::orchestration::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use taomni_lib::orchestration::service::{OrchestrationClient, OrchestrationService};
use taomni_lib::orchestration::store::now_ms;
use taomni_lib::orchestration::supervisor::SupervisorConfig;

#[cfg(target_os = "linux")]
#[path = "orchestration_fleet_entry.rs"]
mod orchestration_fleet_entry;
#[cfg(target_os = "linux")]
#[path = "orchestration_perf.rs"]
mod orchestration_perf;
#[cfg(target_os = "linux")]
#[path = "orchestration_provider_guard.rs"]
mod orchestration_provider_guard;

pub(crate) fn req(id: &str, command: &str, params: Value) -> OrchestrationRequest {
    OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: id.into(),
        command: command.into(),
        params,
    }
}

pub(crate) fn init_disposable_git_repo(repo: &Path) {
    std::fs::create_dir_all(repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Taomni Integration"],
        vec!["config", "user.email", "qa@taomni.invalid"],
    ] {
        assert!(
            Command::new("git")
                .current_dir(repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    std::fs::write(repo.join("app.txt"), "v0-initial\n").unwrap();
    assert!(
        Command::new("git")
            .current_dir(repo)
            .args(["add", "app.txt"])
            .status()
            .unwrap()
            .success()
    );
    assert!(
        Command::new("git")
            .current_dir(repo)
            .args(["commit", "-qm", "init"])
            .status()
            .unwrap()
            .success()
    );
}

#[cfg(target_os = "linux")]
pub(crate) fn ensure_taomni_cli_binary() -> PathBuf {
    if let Ok(raw) = std::env::var("TAOMNI_QA_CLI") {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return p;
        }
    }
    // Check sibling target directory next to this integration test executable.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(target_profile_dir) = exe.parent().and_then(Path::parent) {
            let candidate = target_profile_dir.join("taomni-cli");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut cmd = Command::new("cargo");
    cmd.args(["build", "--locked", "-p", "taomni-cli"])
        .current_dir(&manifest_dir);
    let status = cmd.status().expect("cargo build taomni-cli");
    assert!(status.success(), "building taomni-cli failed");
    let target_dir = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest_dir.join("target"));
    let built = target_dir.join("debug/taomni-cli");
    assert!(built.is_file(), "built taomni-cli missing at {built:?}");
    built
}

#[test]
fn orchestration_windowless_end_to_end_p0_p1_p2_flows() {
    let dir = tempfile::tempdir().unwrap();
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let run_id: String;
    {
        let orch = OrchestrationService::open_persistent(dir.path(), "int-gen-1").unwrap();

        let r1 = orch.execute(
            &human,
            req(
                "int-run-1",
                "run.create",
                json!({
                    "projectId": "billing-api",
                    "baseRef": "main",
                    "objective": "Integration E2E",
                    "leadAgent": "Claude Code"
                }),
            ),
        );
        assert!(r1.ok, "{r1:?}");
        run_id = r1.result.unwrap()["runId"].as_str().unwrap().to_string();

        let t1 = orch.execute(
            &human,
            req(
                "int-task-1",
                "task.create",
                json!({
                    "runId": run_id,
                    "title": "Root task",
                    "agentId": "Claude Code",
                    "dependsOn": [],
                    "spec": { "planOnly": true },
                    "requestedScope": ["worktree:read"]
                }),
            ),
        );
        assert!(t1.ok, "{t1:?}");
        let task_id = t1.result.unwrap()["taskId"].as_str().unwrap().to_string();

        // P1: Handoff prepare + confirm + domain.probe.
        let unsafe_input = orch.execute(
            &human,
            req(
                "int-ho-invalid",
                "handoff.prepare",
                json!({
                  "sourceTaskId": task_id, "sourceRevision": 1, "targetThread":"codex-target",
                  "items":[{"itemId":"i1","kind":"summary","label":"public",
                    "content":"Sanitized diagnostic summary","priority":10}],
                }),
            ),
        );
        assert!(!unsafe_input.ok);
        let target=orch.execute(&human, req("int-ho-task","task.create",json!({
            "runId":run_id,"title":"Review task","agentId":"Codex","requestedScope":["worktree:read"]
        })));
        assert!(target.ok, "{target:?}");
        let target = target.result.unwrap()["taskId"]
            .as_str()
            .unwrap()
            .to_owned();
        let ho = orch.execute(
            &human,
            req(
                "int-ho-1",
                "handoff.prepare",
                json!({
                    "sourceTaskId":task_id,"sourceRevision":"1","targetThread":target,
                    "targetRevision":"1","targetDispatch":"new","runId":run_id,"purpose":"diagnose",
                    "fields":["operation","durationBucket","errorCategory"]
                }),
            ),
        );
        assert!(ho.ok, "{ho:?}");
        let ho_res = ho.result.unwrap();
        assert_eq!(ho_res["selectedItems"][0]["content"], "workspaceRead");
        let ho_confirm = orch.execute(
            &human,
            req(
                "int-ho-2",
                "handoff.confirm",
                json!({
                    "handoffId": ho_res["handoffId"],
                    "targetThread": target,
                    "previewHash": ho_res["previewHash"],
                    "runId": run_id,
                    "deliveryMode": "native"
                }),
            ),
        );
        assert!(ho_confirm.ok, "{ho_confirm:?}");
        assert_eq!(ho_confirm.result.unwrap()["deliveryState"], "pending");

        let probe = orch.execute(&human, req("int-probe", "domain.probe", json!({})));
        assert!(probe.ok);
        assert_eq!(
            probe.result.unwrap()["databaseEngines"]
                .as_array()
                .unwrap()
                .len(),
            11
        );

        // P2: Persistent budget + trigger + PR watch + hard-forbidden clipboard.read denial.
        let b_set = orch.execute(
            &human,
            req(
                "int-b-1",
                "budget.set",
                json!({"scopeKey": "run:e2e", "limitNano": "1000000"}),
            ),
        );
        assert!(b_set.ok);
        let b_st = orch.execute(
            &human,
            req("int-b-2", "budget.status", json!({"scopeKey": "run:e2e"})),
        );
        assert!(b_st.ok);
        assert_eq!(b_st.result.unwrap()["limitNano"], "1000000");

        let trigger_budget = orch.execute(
            &human,
            req(
                "int-tr-budget",
                "budget.set",
                json!({"scopeKey": "trigger:cron-e2e", "limitNano": "1000000"}),
            ),
        );
        assert!(trigger_budget.ok, "{trigger_budget:?}");
        let tr_reg = orch.execute(
            &human,
            req(
                "int-tr-1",
                "trigger.register",
                json!({
                    "id": "cron-e2e",
                    "kind": "cron",
                    "owner": "human",
                    "projectId": "billing-api",
                    "timezone": "UTC",
                    // A minute is due at any instant this disposable fixture runs.
                    "schedule": "* * * * *",
                    "templateObjective": "Hourly check",
                    "leadAgent": "Claude Code",
                    "baseRef": "main",
                    "estimatedTurnNano": "1000",
                    "turnMode": "strict"
                }),
            ),
        );
        assert!(tr_reg.ok, "{tr_reg:?}");
        // A matching cron expression is not sufficient authorization to replay
        // an expired slot. Keep this negative case independent of wall-clock date.
        let expired_slot = (now_ms().div_euclid(60_000) - 2) * 60;
        let stale = orch.execute(
            &human,
            req(
                "int-tr-expired",
                "trigger.fire",
                json!({"triggerId": "cron-e2e", "slotSec": expired_slot}),
            ),
        );
        assert!(!stale.ok, "expired cron slot accepted: {stale:?}");
        let error = stale.error.unwrap();
        assert_eq!(error.code, ErrorCode::Conflict);
        assert_eq!(error.message_key, "orch.error.cronNotDue");

        // Let Core calculate the current slot after acquiring its writer. This
        // avoids a race at the minute boundary and exercises overlap protection
        // against the active billing-api Run created above.
        let tr_fire = orch.execute(
            &human,
            req("int-tr-2", "trigger.fire", json!({"triggerId": "cron-e2e"})),
        );
        assert!(tr_fire.ok, "{tr_fire:?}");
        assert_eq!(tr_fire.result.unwrap(), json!("skippedOverlap"));

        let repo = dir.path().join("watch");
        init_disposable_git_repo(&repo);
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["remote", "add", "origin", "https://github.com/org/repo.git"])
                .status()
                .unwrap()
                .success()
        );
        let oid = Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        assert!(oid.status.success());
        let head = String::from_utf8(oid.stdout).unwrap();
        let plan = orch.execute(&human,req("int-watch-plan","run.plan",json!({
            "projectId":repo,"baseRef":"main","objective":"Review local commit","leadAgent":"Codex"
        })));
        assert!(plan.ok, "{plan:?}");
        let pinned = plan.result.unwrap();
        let watch = |key: &str, oid: &str| {
            orch.execute(
                &human,
                req(
                    key,
                    "pr.watch",
                    json!({
                        "prKey": "org/repo#99",
                        "runId": pinned["runId"],
                        "taskId": pinned["taskId"],
                        "repoId": "org/repo",
                        "prNumber": 99,
                        "headOid": oid
                    }),
                ),
            )
        };
        assert!(!watch("int-pr-invalid", "abc123").ok);
        let pr_open = watch("int-pr-1", head.trim());
        assert!(pr_open.ok, "{pr_open:?}");

        let forbid = orch.execute(
            &human,
            req(
                "int-forbid",
                "domain.execute",
                json!({"action": "clipboard.read"}),
            ),
        );
        assert!(!forbid.ok);
        assert_eq!(forbid.error.unwrap().code, ErrorCode::ScopeDenied);
    }

    let orch2 = OrchestrationService::open_persistent(dir.path(), "int-gen-2").unwrap();
    let runs = orch2.execute(&human, req("int-list", "run.list", json!({})));
    assert!(runs.ok);
    let arr = runs.result.unwrap()["runs"].as_array().unwrap().clone();
    assert!(arr.iter().any(|r| r["id"] == run_id));
}

#[cfg(target_os = "linux")]
fn write_e2e_worker_script(dir: &Path) -> PathBuf {
    let p = dir.join("e2e_worker.py");
    let code = r#"#!/usr/bin/env python3
import json, os, subprocess, sys, time

def emit(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()

def run_cli(args):
    cli = os.environ["TAOMNI_CLI_BIN"]
    prof = os.environ["TAOMNI_PROFILE_DIR"]
    lease_path = os.environ["TAOMNI_LEASE_FILE"]
    with open(lease_path, "r") as fh:
        token = fh.read()
    proc = subprocess.run(
        [cli, "orchestration"] + args + ["--profile-dir", prof, "--lease-stdin", "--json"],
        input=token,
        text=True,
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"cli {args} failed rc={proc.returncode}: {proc.stderr} {proc.stdout}")
    return json.loads(proc.stdout)

def current_task_revision(run_id, task_id):
    resp = run_cli(["task-list", "--run-id", run_id])
    for t in resp["result"]["tasks"]:
        if t["id"] == task_id:
            return str(t["revision"])
    raise RuntimeError(f"task {task_id} missing")

task_id = os.environ["TAOMNI_TASK_ID"]
dispatch_id = os.environ["TAOMNI_DISPATCH_ID"]
run_id = os.environ["TAOMNI_RUN_ID"]
sid = f"e2e-sid-{task_id}"
answers_seen = 0
if "--resume" in sys.argv:
    assert sys.argv[sys.argv.index("--resume") + 1] == sid
    emit({"type":"system","subtype":"init","session_id":sid,"tools":["Write"]})

for raw in sys.stdin:
    if not raw.strip():
        continue
    msg = json.loads(raw)
    if msg.get("type") != "user":
        continue
    text = msg["message"]["content"]
    if "Task A" in text:
        emit({"type":"system","subtype":"init","session_id":sid,"tools":["Write"]})
        emit({**msg, "session_id":sid, "isReplay":True})
        emit({
            "type":"control_request",
            "request_id":"req-write-a",
            "request":{"subtype":"can_use_tool","tool_name":"Write","tool_use_id":"tu-a","input":{"path":"app.txt"}}
        })
        resp = json.loads(sys.stdin.readline())
        assert resp["response"]["response"]["behavior"] == "allow"
        with open("app.txt", "w") as fh:
            fh.write("v1-draft-by-task-a\n")
        run_cli(["ask", "--dispatch-id", dispatch_id, "--body", "Confirm target release tag?"])
        emit({
            "type":"result",
            "subtype":"success",
            "session_id":sid,
            "is_error":False,
            "usage":{"input_tokens":120,"cache_read_input_tokens":20,"output_tokens":30}
        })
    elif text.startswith("ANSWER:"):
        answers_seen += 1
        assert answers_seen == 1, f"answer delivered twice: {answers_seen}"
        assert "release-v2" in text, f"unexpected answer: {text}"
        with open("app.txt", "w") as fh:
            fh.write("v2-release-v2\n")
        emit({
            "type":"result",
            "subtype":"success",
            "session_id":sid,
            "is_error":False,
            "usage":{"input_tokens":80,"output_tokens":20}
        })
        time.sleep(0.03)
        rev = current_task_revision(run_id, task_id)
        run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
        break
    else:
        emit({"type":"system","subtype":"init","session_id":sid,"tools":["Write"]})
        with open("task_b.txt", "w") as fh:
            fh.write("task-b-finished\n")
        emit({
            "type":"result",
            "subtype":"success",
            "session_id":sid,
            "is_error":False,
            "usage":{"input_tokens":60,"output_tokens":15}
        })
        time.sleep(0.03)
        rev = current_task_revision(run_id, task_id)
        run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
        break
"#;
    std::fs::write(&p, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// Full production-entry E2E regression (CR-02, CR-05, CR-06, CR-11, CR-17):
/// Run creation -> automatic production supervisor claim -> isolated named-branch worktree ->
/// native permission bridged to SQLite approval -> human approval.decide -> real file edit ->
/// real `taomni-cli ask` + single-slot A/B rotation with early answer -> once-only resume ->
/// real `taomni-cli worker-done` -> preserved Git artifact & real `review_snapshots` diff ->
/// settled review follow-up -> clean shutdown -> restart & reconciled usage ledger verification!
#[cfg(target_os = "linux")]
#[tokio::test]
async fn orchestration_production_entry_full_lifecycle_e2e() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_disposable_git_repo(&repo);
    let data_dir = dir.path().join("profile");
    let wt_base = dir.path().join("worktrees");
    let cli_bin = ensure_taomni_cli_binary();
    let worker_bin = write_e2e_worker_script(dir.path());
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());

    let run_id: String;
    let task_a_id: String;
    let task_b_id: String;
    let mut peak_active_slots = 0usize;

    {
        let svc = Arc::new(OrchestrationService::open_persistent(&data_dir, "e2e-gen-1").unwrap());
        let client = OrchestrationClient::new(svc.clone());
        client.configure_supervisor(
            SupervisorConfig {
                claude_binary: worker_bin.to_string_lossy().into_owned(),
                cli_binary: Some(cli_bin.clone()),
                worktree_base_dir: wt_base.clone(),
                default_repo_root: Some(repo.clone()),
                proxy_url: None,
            },
            None,
            None,
        );
        assert!(client.start_listener().unwrap());
        client.start_background_loops().unwrap();
        assert!(client.is_supervisor_running());

        // Single-slot concurrency limit via real settings.update command.
        let s_upd = client.execute(
            &human,
            req(
                "e2e-slots",
                "settings.update",
                json!({ "maxConcurrentSlots": 1 }),
            ),
        );
        assert!(s_upd.ok, "{s_upd:?}");

        let r_resp = client.execute(
            &human,
            req(
                "e2e-run",
                "run.create",
                json!({
                    "projectId": repo.to_string_lossy(),
                    "baseRef": "main",
                    "objective": "Full production supervisor E2E",
                    "leadAgent": "Claude Code"
                }),
            ),
        );
        assert!(r_resp.ok, "{r_resp:?}");
        run_id = r_resp.result.unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();

        let ta = client.execute(
            &human,
            req(
                "e2e-task-a",
                "task.create",
                json!({
                    "runId": run_id,
                    "title": "Task A edit and ask",
                    "agentId": "Claude Code",
                    "requestedScope": ["worktree:read", "worktree:write"],
                    "branch": "feat/task-a"
                }),
            ),
        );
        assert!(ta.ok, "{ta:?}");
        task_a_id = ta.result.unwrap()["taskId"].as_str().unwrap().to_string();

        let tb = client.execute(
            &human,
            req(
                "e2e-task-b",
                "task.create",
                json!({
                    "runId": run_id,
                    "title": "Task B single-slot neighbor",
                    "agentId": "Claude Code",
                    "requestedScope": ["worktree:read", "worktree:write"],
                    "branch": "feat/task-b"
                }),
            ),
        );
        assert!(tb.ok, "{tb:?}");
        task_b_id = tb.result.unwrap()["taskId"].as_str().unwrap().to_string();

        // Wait for production supervisor to automatically claim Task A and open native Write approval.
        let mut approved_a = false;
        let mut answered_a = false;
        let mut saw_b_running_while_a_waited = false;
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            let snap = client.subscribe("main").unwrap();
            client.unsubscribe(&snap.subscription_id);
            let active_slots = snap.settings["activeSlots"].as_u64().unwrap_or(0) as usize;
            peak_active_slots = peak_active_slots.max(active_slots);
            assert!(
                active_slots <= 1,
                "single-slot violation: active_slots={active_slots}"
            );
            let approvals = snap.approvals.as_array().cloned().unwrap_or_default();
            let questions = snap.questions.as_array().cloned().unwrap_or_default();
            let tasks = snap.tasks.as_array().cloned().unwrap_or_default();
            let runs = snap.runs.as_array().cloned().unwrap_or_default();

            if !approved_a {
                if let Some(appr) = approvals
                    .iter()
                    .find(|a| a["taskId"].as_str() == Some(&task_a_id) && a["state"] == "open")
                {
                    let dec = client.execute(
                        &human,
                        req(
                            "e2e-appr-a",
                            "approval.decide",
                            json!({
                                "approvalId": appr["id"],
                                "expectedRevision": appr["revision"].as_str().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1),
                                "expectedOwnerLabel": appr["ownerLabel"],
                                "previewHash": appr["previewHash"],
                                "decision": "allow"
                            }),
                        ),
                    );
                    assert!(dec.ok, "approval.decide failed: {dec:?}");
                    approved_a = true;
                }
            }

            if !answered_a {
                let ta_disp = tasks
                    .iter()
                    .find(|t| t["id"].as_str() == Some(&task_a_id))
                    .and_then(|t| t["activeDispatchId"].as_str());
                if let Some(q) = questions.iter().find(|q| {
                    q["status"] == "open"
                        && ta_disp.is_some_and(|d| q["dispatchId"].as_str() == Some(d))
                }) {
                    let ta_state = tasks
                        .iter()
                        .find(|t| t["id"].as_str() == Some(&task_a_id))
                        .and_then(|t| t["state"].as_str())
                        .unwrap_or("");
                    let tb_state = tasks
                        .iter()
                        .find(|t| t["id"].as_str() == Some(&task_b_id))
                        .and_then(|t| t["state"].as_str())
                        .unwrap_or("");
                    if tb_state == "running" {
                        saw_b_running_while_a_waited = true;
                    }
                    if ta_state == "waiting_input"
                        || tb_state == "running"
                        || tb_state == "completed"
                    {
                        let ans = client.execute(
                            &human,
                            req(
                                "e2e-ans-a",
                                "question.answer",
                                json!({
                                    "questionId": q["id"],
                                    "dispatchId": q["dispatchId"],
                                    "revision": q["revision"],
                                    "body": "release-v2"
                                }),
                            ),
                        );
                        assert!(ans.ok, "question.answer failed: {ans:?}");
                        answered_a = true;
                    }
                }
            }

            let tb_done = tasks
                .iter()
                .any(|t| t["id"].as_str() == Some(&task_b_id) && t["state"] == "completed");
            let ta_done = tasks
                .iter()
                .any(|t| t["id"].as_str() == Some(&task_a_id) && t["state"] == "completed");
            if tb_done && !ta_done {
                saw_b_running_while_a_waited = true;
            }
            if runs
                .iter()
                .any(|r| r["id"].as_str() == Some(&run_id) && r["state"] == "settled")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        assert!(
            approved_a,
            "production supervisor never bridged Task A approval"
        );
        assert!(
            answered_a,
            "Task A never opened question or accepted answer"
        );
        assert!(
            saw_b_running_while_a_waited,
            "single-slot rotation never ran Task B while Task A waited"
        );
        assert_eq!(peak_active_slots, 1);

        // Verify durable artifacts & real diff snapshot were preserved BEFORE worktree cleanup (CR-06)!
        let ro_db = rusqlite::Connection::open_with_flags(
            data_dir.join("orchestration.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();
        let art_count: i64 = ro_db
            .query_row("SELECT COUNT(*) FROM worktree_artifacts", [], |r| r.get(0))
            .unwrap();
        let diff_json: String = ro_db
            .query_row(
                "SELECT diff_lines_json FROM review_snapshots WHERE task_id = ?1 AND file_path = 'app.txt' ORDER BY created_at DESC LIMIT 1",
                [&task_a_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            art_count >= 2,
            "expected durable artifacts for Task A & B, got {art_count}"
        );
        assert!(
            diff_json.contains("v2-release-v2"),
            "real preserved diff missing Task A final edit: {diff_json}"
        );

        // Verify git artifact refs exist!
        let refs_out = Command::new("git")
            .current_dir(&repo)
            .args(["for-each-ref", "refs/taomni/artifacts/"])
            .output()
            .unwrap();
        let refs_str = String::from_utf8_lossy(&refs_out.stdout);
        assert!(
            refs_str.contains(&task_a_id) && refs_str.contains(&task_b_id),
            "missing durable git artifact refs: {refs_str}"
        );

        // Verify settled review follow-up creates a linked revision task cleanly.
        let snap_id: String = ro_db
            .query_row(
                "SELECT snapshot_id FROM review_snapshots WHERE task_id = ?1 ORDER BY created_at DESC LIMIT 1",
                [&task_a_id],
                |r| r.get(0),
            )
            .unwrap();
        drop(ro_db);
        let ann = client.execute(
            &human,
            req(
                "e2e-rev-ann",
                "review.annotate",
                json!({
                    "id": "ann-e2e-1",
                    "taskId": task_a_id,
                    "snapshotId": snap_id,
                    "startLine": 1,
                    "endLine": 1,
                    "body": "Add changelog note"
                }),
            ),
        );
        assert!(ann.ok, "{ann:?}");
        let sent = client.execute(
            &human,
            req(
                "e2e-rev-send",
                "review.send",
                json!({
                    "taskId": task_a_id,
                    "snapshotId": snap_id,
                    "ids": ["ann-e2e-1"]
                }),
            ),
        );
        assert!(sent.ok, "{sent:?}");

        client.shutdown();
    }

    // Restart & Reopen fresh persistent instance -> verify persisted runs, preserved diffs,
    // and real usage ledger totals!
    let reopened = OrchestrationService::open_persistent(&data_dir, "e2e-gen-2").unwrap();
    let runs = reopened.execute(&human, req("e2e-reopen-runs", "run.list", json!({})));
    assert!(runs.ok);
    assert!(
        runs.result.unwrap()["runs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == run_id && r["state"] == "settled")
    );
    let usage = reopened.execute(&human, req("e2e-reopen-usage", "usage.summary", json!({})));
    assert!(usage.ok, "{usage:?}");
    let u = usage.result.unwrap();
    // Task A turn1 (120+20+30=170) + Task A turn2 (80+20=100) + Task B (60+15=75) = 345 tokens!
    assert_eq!(u["totalTokens"].as_u64().unwrap_or(0), 345, "usage: {u}");
}
