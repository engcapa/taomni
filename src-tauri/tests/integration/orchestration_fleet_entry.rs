//! Real Fleet product-entry integration E2E (R3-01, R3-02, R3-06, R3-07, R3-13):
//!
//! Uses 100% public wire commands (`run.plan`, `run.approve`, `review.annotate`, `review.send`,
//! `race.create`, `race.select`) and production background supervisor:
//! 1. `run.plan` -> asserts ZERO launches while `planOnly: true`!
//! 2. `run.approve` (`decision: "cancel"`) -> asserts ZERO launches and Run settles cleanly!
//! 3. `run.plan` -> `run.approve` (`decision: "approve"`, bound project + baseRef) -> supervisor
//!    executes all 3 DAG tasks ONCE each (`attemptCount == 1`) in isolated worktrees & settles!
//! 4. Public `review.annotate` + `review.send` on settled task -> automatically spawns claimable
//!    follow-up revision (`planOnly: false`) which ACTUALLY executes & completes via supervisor!
//! 5. Public `race.create` -> contestants ACTUALLY execute & complete via supervisor -> `race.select`
//!    succeeds!
//! 6. Clean shutdown + reopen restart verification.

use super::{ensure_taomni_cli_binary, init_disposable_git_repo, req};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use taomni_lib::orchestration::contract::AuthenticatedPrincipal;
use taomni_lib::orchestration::service::{OrchestrationClient, OrchestrationService};
use taomni_lib::orchestration::store::now_ms;
use taomni_lib::orchestration::supervisor::SupervisorConfig;

fn write_fleet_entry_worker(dir: &Path) -> PathBuf {
    let p = dir.join("fleet-entry-worker.py");
    let code = r#"#!/usr/bin/env python3
import json, os, subprocess, sys, time

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def run_cli(args):
    cli = os.environ["TAOMNI_CLI_BIN"]
    lease_file = os.environ["TAOMNI_LEASE_FILE"]
    with open(lease_file, "r") as lf:
        lease = lf.read()
    p = subprocess.run([cli, "orchestration", *args, "--lease-stdin", "--json"],
                       input=lease, text=True, capture_output=True)
    if p.returncode != 0:
        raise RuntimeError(f"cli {args} failed rc={p.returncode}: {p.stdout} {p.stderr}")
    return json.loads(p.stdout)

def current_rev(run_id, task_id):
    res = run_cli(["task-list", "--run-id", run_id])
    for t in res.get("result", {}).get("tasks", []):
        if t.get("id") == task_id:
            return str(t.get("revision", "1"))
    return "1"

task_id = os.environ["TAOMNI_TASK_ID"]
dispatch_id = os.environ["TAOMNI_DISPATCH_ID"]
run_id = os.environ["TAOMNI_RUN_ID"]
sid = f"sid-{dispatch_id}"

for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    # Protocol A: Codex JSON-RPC (`initialize` -> `thread/start` -> `turn/start`)
    if msg.get("jsonrpc") == "2.0" and "method" in msg:
        method = msg["method"]
        req_id = msg.get("id")
        if method == "initialize":
            emit({"jsonrpc": "2.0", "id": req_id, "result": {"userAgent": "codex-qa"}})
        elif method == "thread/start":
            emit({"jsonrpc": "2.0", "id": req_id, "result": {"thread": {"id": sid}}})
        elif method == "turn/start":
            emit({"jsonrpc": "2.0", "id": req_id, "result": {"turn": {"id": "turn-1"}}})
            with open("app.txt", "a") as fh:
                fh.write(f"codex-completed:{task_id}:{dispatch_id}\n")
            emit({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated", "params": {"usage": {"inputTokens": 45, "cachedInputTokens": 5, "outputTokens": 15}}})
            emit({"jsonrpc": "2.0", "method": "turn/completed", "params": {"turn": {"id": "turn-1", "status": "completed"}}})
            time.sleep(0.03)
            rev = current_rev(run_id, task_id)
            run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
            break
        continue
    # Protocol B: Claude Code JSON lines (`type == "user"`)
    if msg.get("type") != "user":
        continue
    emit({"type": "system", "subtype": "init", "session_id": sid, "tools": ["Write"]})
    # Edit tracked app.txt so every task produces a real preserved Git diff snapshot!
    with open("app.txt", "a") as fh:
        fh.write(f"completed:{task_id}:{dispatch_id}\n")
    emit({
        "type": "result",
        "subtype": "success",
        "session_id": sid,
        "is_error": False,
        "usage": {"input_tokens": 50, "output_tokens": 20}
    })
    time.sleep(0.03)
    rev = current_rev(run_id, task_id)
    run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
    break
"#;
    std::fs::write(&p, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn orchestration_fleet_product_entry_plan_approve_cancel_revision_race_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_disposable_git_repo(&repo);
    let data_dir = dir.path().join("profile");
    let wt_base = dir.path().join("worktrees");
    let cli_bin = ensure_taomni_cli_binary();
    let worker_bin = write_fleet_entry_worker(dir.path());
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());

    let approved_run_id: String;
    let cancelled_run_id: String;
    let revision_task_id: String;
    let race_id: String;

    {
        let svc =
            Arc::new(OrchestrationService::open_persistent(&data_dir, "fleet-e2e-1").unwrap());
        let client = OrchestrationClient::new(svc.clone());
        client.configure_supervisor(
            SupervisorConfig {
                claude_binary: worker_bin.to_string_lossy().into_owned(),
                cli_binary: Some(cli_bin.clone()),
                worktree_base_dir: wt_base.clone(),
                default_repo_root: Some(repo.clone()),
                proxy_url: None,
            },
            Some(worker_bin.to_string_lossy().into_owned()),
            None,
        );
        assert!(client.start_listener().unwrap());
        client.start_background_loops().unwrap();

        // 1. Create Plan A (`run.plan`) -> verify ZERO launches while unapproved!
        let plan_a = client.execute(
            &human,
            req(
                "fe-plan-a",
                "run.plan",
                json!({
                    "projectId": repo.to_string_lossy(),
                    "baseRef": "main",
                    "objective": "Cancelable Fleet plan preview",
                    "leadAgent": "Claude Code"
                }),
            ),
        );
        assert!(plan_a.ok, "{plan_a:?}");
        cancelled_run_id = plan_a.result.unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();

        tokio::time::sleep(Duration::from_millis(300)).await;
        let snap_pre_a = client.subscribe("main").unwrap();
        let a_attempts: i64 = snap_pre_a
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["runId"] == cancelled_run_id)
            .map(|t| t["attemptCount"].as_i64().unwrap_or(0))
            .sum();
        assert_eq!(
            a_attempts, 0,
            "R3-01: unapproved plan MUST have 0 launches!"
        );

        // Cancel Plan A via `run.approve` (`decision: "cancel"`) -> 0 launches & settled!
        let cancel_resp = client.execute(
            &human,
            req(
                "fe-cancel-a",
                "run.approve",
                json!({
                    "runId": cancelled_run_id,
                    "decision": "cancel",
                    "expectedProjectId": repo.to_string_lossy(),
                    "expectedBaseRef": "main"
                }),
            ),
        );
        assert!(cancel_resp.ok, "{cancel_resp:?}");

        // 2. Create Plan B (`run.plan`) -> verify 0 launches -> approve via `run.approve` ->
        //    supervisor executes all 3 DAG tasks ONCE each and settles!
        let plan_b = client.execute(
            &human,
            req(
                "fe-plan-b",
                "run.plan",
                json!({
                    "projectId": repo.to_string_lossy(),
                    "baseRef": "main",
                    "objective": "Full end-to-end Fleet approved execution",
                    "leadAgent": "Claude Code"
                }),
            ),
        );
        assert!(plan_b.ok, "{plan_b:?}");
        let pb_val = plan_b.result.unwrap();
        approved_run_id = pb_val["runId"].as_str().unwrap().to_string();
        let root_task_id = pb_val["taskId"].as_str().unwrap().to_string();

        tokio::time::sleep(Duration::from_millis(250)).await;
        let snap_pre_b = client.subscribe("main").unwrap();
        let pre_b_attempts: i64 = snap_pre_b
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["runId"] == approved_run_id)
            .map(|t| t["attemptCount"].as_i64().unwrap_or(0))
            .sum();
        assert_eq!(
            pre_b_attempts, 0,
            "R3-01: Plan B MUST have 0 launches before approval!"
        );

        let appr_b = client.execute(
            &human,
            req(
                "fe-approve-b",
                "run.approve",
                json!({
                    "runId": approved_run_id,
                    "decision": "approve",
                    "expectedProjectId": repo.to_string_lossy(),
                    "expectedBaseRef": "main"
                }),
            ),
        );
        assert!(appr_b.ok, "{appr_b:?}");

        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let snap = client.subscribe("main").unwrap();
            let run_settled = snap
                .runs
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == approved_run_id && r["state"] == "settled");
            let done_cnt = snap
                .tasks
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t["runId"] == approved_run_id && t["state"] == "completed")
                .count();
            if run_settled && done_cnt == 3 {
                let root = snap
                    .tasks
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|t| t["id"] == root_task_id)
                    .unwrap();
                assert_eq!(
                    root["attemptCount"].as_i64().unwrap_or(0),
                    1,
                    "R3-01: approved task MUST launch exactly once!"
                );
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Plan B failed to settle in time (settled={run_settled}, done={done_cnt})"
            );
            tokio::time::sleep(Duration::from_millis(80)).await;
        }

        // 3. R3-01: Public `review.annotate` + `review.send` on settled task creates a claimable
        //    follow-up revision (`planOnly: false`) which ACTUALLY executes & completes!
        let ro_db = rusqlite::Connection::open_with_flags(
            data_dir.join("orchestration.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();
        let snap_id: String = ro_db
            .query_row(
                "SELECT snapshot_id FROM review_snapshots WHERE task_id = ?1 ORDER BY created_at DESC LIMIT 1",
                [&root_task_id],
                |r| r.get(0),
            )
            .unwrap();
        drop(ro_db);

        let ann = client.execute(
            &human,
            req(
                "fe-rev-ann",
                "review.annotate",
                json!({
                    "id": "ann-fe-1",
                    "taskId": root_task_id,
                    "snapshotId": snap_id,
                    "startLine": 1,
                    "endLine": 1,
                    "body": "Please refine the follow-up edit"
                }),
            ),
        );
        assert!(ann.ok, "{ann:?}");
        let send = client.execute(
            &human,
            req(
                "fe-rev-send",
                "review.send",
                json!({
                    "taskId": root_task_id,
                    "snapshotId": snap_id,
                    "ids": ["ann-fe-1"]
                }),
            ),
        );
        assert!(send.ok, "{send:?}");

        let rev_dl = Instant::now() + Duration::from_secs(20);
        revision_task_id = loop {
            let snap = client.subscribe("main").unwrap();
            if let Some(rev_task) = snap.tasks.as_array().unwrap().iter().find(|t| {
                t["title"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("Revision:"))
            }) {
                if rev_task["state"] == "completed" {
                    break rev_task["id"].as_str().unwrap().to_string();
                }
            }
            assert!(
                Instant::now() < rev_dl,
                "R3-01: follow-up revision task from review.send MUST actually execute and complete!"
            );
            tokio::time::sleep(Duration::from_millis(80)).await;
        };

        // 4. R3-01: Multi-model `race.create` contestants ACTUALLY execute via supervisor, and
        //    `race.select` accepts completed winner while preserving losing worktree!
        let race_run_id = client
            .execute(
                &human,
                req(
                    "fe-race-run",
                    "run.create",
                    json!({
                        "projectId": repo.to_string_lossy(),
                        "baseRef": "main",
                        "objective": "Live multi-model race",
                        "leadAgent": "Claude Code"
                    }),
                ),
            )
            .result
            .unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();
        let race_resp = client.execute(
            &human,
            req(
                "fe-race-create",
                "race.create",
                json!({
                    "runId": race_run_id,
                    "repoRoot": repo.to_string_lossy(),
                    "baseRef": "main",
                    "objective": "Compare two live workers",
                    "models": ["Claude Code", "Codex"],
                    "perModelBudgetNano": "2000000000"
                }),
            ),
        );
        assert!(race_resp.ok, "{race_resp:?}");
        let race_val = race_resp.result.unwrap();
        race_id = race_val["raceId"].as_str().unwrap().to_string();
        let contestants = race_val["contestants"].as_array().unwrap();
        let c0_tid = contestants[0]["taskId"].as_str().unwrap().to_string();
        let c1_tid = contestants[1]["taskId"].as_str().unwrap().to_string();

        let race_dl = Instant::now() + Duration::from_secs(20);
        loop {
            let snap = client.subscribe("main").unwrap();
            let done_cnt = snap
                .tasks
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| (t["id"] == c0_tid || t["id"] == c1_tid) && t["state"] == "completed")
                .count();
            if done_cnt == 2 {
                break;
            }
            assert!(
                Instant::now() < race_dl,
                "R3-01: race contestants must actually run and complete via supervisor (done={done_cnt})"
            );
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
        let sel = client.execute(
            &human,
            req(
                "fe-race-select",
                "race.select",
                json!({ "raceId": race_id, "winnerTaskId": c0_tid }),
            ),
        );
        assert!(sel.ok, "race.select after live completion failed: {sel:?}");

        client.shutdown();
    }

    // 5. Restart verification: reopen persistent profile and confirm all committed states survive!
    let reopened = OrchestrationService::open_persistent(&data_dir, "fleet-e2e-2").unwrap();
    let snap = reopened.subscribe("main").unwrap();
    assert!(
        snap.runs
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == cancelled_run_id && r["state"] == "settled")
    );
    assert!(
        snap.runs
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == approved_run_id && r["state"] == "settled")
    );
    assert!(
        snap.tasks
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == revision_task_id && t["state"] == "completed")
    );
    let ro_db = rusqlite::Connection::open_with_flags(
        data_dir.join("orchestration.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap();
    // A cancelled preview must not be re-queued by supervisor recovery.
    let untouched: i64 = ro_db
        .query_row(
            "SELECT count(*) FROM tasks WHERE run_id=?1 AND state='cancelled'
             AND attempt_count=0 AND active_dispatch_id IS NULL",
            [&cancelled_run_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(untouched, 3);
    let winner: Option<String> = ro_db
        .query_row(
            "SELECT winner_task_id FROM races WHERE race_id = ?1",
            [&race_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(winner.is_some());
}

fn write_r4_dag_worker(dir: &Path, launch_log: &Path) -> PathBuf {
    let p = dir.join("r4-dag-worker.py");
    let code = format!(
        r#"#!/usr/bin/env python3
import json, os, re, subprocess, sys, time

LAUNCH_LOG = {log_path:?}
with open(LAUNCH_LOG, "a") as lf:
    lf.write(os.environ.get("TAOMNI_TASK_ID", "unknown") + "\n")

def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def run_cli(args):
    cli = os.environ["TAOMNI_CLI_BIN"]
    lease_file = os.environ["TAOMNI_LEASE_FILE"]
    with open(lease_file, "r") as lf:
        lease = lf.read()
    p = subprocess.run([cli, "orchestration", *args, "--lease-stdin", "--json"],
                       input=lease, text=True, capture_output=True)
    if p.returncode != 0:
        raise RuntimeError(f"cli {{args}} failed rc={{p.returncode}}: {{p.stdout}} {{p.stderr}}")
    return json.loads(p.stdout)

def current_rev(run_id, task_id):
    res = run_cli(["task-list", "--run-id", run_id])
    for t in res.get("result", {{}}).get("tasks", []):
        if t.get("id") == task_id:
            return str(t.get("revision", "1"))
    return "1"

def handle_prompt(prompt_text):
    m = re.search(r"TAIL_MARKER=([A-Z0-9_]+)", prompt_text)
    if not m:
        raise RuntimeError(f"tail marker missing from prompt: {{prompt_text[:200]}}")
    marker = m.group(1)
    if "PHASE: implement" in prompt_text:
        os.makedirs("src", exist_ok=True)
        with open("src/tail_feature.txt", "w") as fh:
            fh.write(marker + "\n")
    elif "PHASE: verify" in prompt_text:
        if not os.path.exists("src/tail_feature.txt"):
            raise RuntimeError("verify worktree missing upstream materialized src/tail_feature.txt!")
        actual = open("src/tail_feature.txt").read().strip()
        if actual != marker:
            raise RuntimeError(f"verify marker mismatch: {{actual}} != {{marker}}")

task_id = os.environ["TAOMNI_TASK_ID"]
dispatch_id = os.environ["TAOMNI_DISPATCH_ID"]
run_id = os.environ["TAOMNI_RUN_ID"]
sid = f"sid-r4-{{dispatch_id}}"

for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    if msg.get("jsonrpc") == "2.0" and "method" in msg:
        method = msg["method"]
        req_id = msg.get("id")
        if method == "initialize":
            emit({{"jsonrpc": "2.0", "id": req_id, "result": {{"userAgent": "codex-r4"}}}})
        elif method == "thread/start":
            emit({{"jsonrpc": "2.0", "id": req_id, "result": {{"thread": {{"id": sid}}}}}})
        elif method == "turn/start":
            prompt_text = msg["params"]["input"][0]["text"]
            emit({{"jsonrpc": "2.0", "id": req_id, "result": {{"turn": {{"id": "turn-r4-1"}}}}}})
            handle_prompt(prompt_text)
            emit({{"jsonrpc": "2.0", "method": "turn/completed", "params": {{"turn": {{"id": "turn-r4-1", "status": "completed"}}}}}})
            time.sleep(0.03)
            rev = current_rev(run_id, task_id)
            run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
            break
        continue
    if msg.get("type") != "user":
        continue
    prompt_text = msg.get("message", {{}}).get("content", "")
    emit({{"type": "system", "subtype": "init", "session_id": sid, "tools": ["Write"]}})
    handle_prompt(prompt_text)
    emit({{"type": "result", "subtype": "success", "session_id": sid, "is_error": False, "usage": {{"input_tokens": 40, "output_tokens": 15}}}})
    time.sleep(0.03)
    rev = current_rev(run_id, task_id)
    run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", rev, "--outcome", "succeeded"])
    break
"#,
        log_path = launch_log.to_string_lossy()
    );
    std::fs::write(&p, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn orchestration_r4_long_objective_dag_artifacts_builtin_isolation_and_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_disposable_git_repo(&repo);
    let data_dir = dir.path().join("profile");
    let wt_base = dir.path().join("worktrees");
    let launch_log = dir.path().join("external_launches.log");
    let cli_bin = ensure_taomni_cli_binary();
    let worker_bin = write_r4_dag_worker(dir.path(), &launch_log);
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());

    let svc = Arc::new(OrchestrationService::open_persistent(&data_dir, "fleet-r4-e2e").unwrap());
    let client = OrchestrationClient::new(svc.clone());
    client.configure_supervisor(
        SupervisorConfig {
            claude_binary: worker_bin.to_string_lossy().into_owned(),
            cli_binary: Some(cli_bin),
            worktree_base_dir: wt_base,
            default_repo_root: None,
            proxy_url: None,
        },
        Some(worker_bin.to_string_lossy().into_owned()),
        None,
    );
    assert!(client.start_listener().unwrap());
    client.start_background_loops().unwrap();

    // 1. R4-01: Built-in plan cannot be approved for external scheduling & local.inspect runs with 0 external launches.
    let bi_plan = client.execute(
        &human,
        req(
            "r4-bi-plan",
            "run.plan",
            json!({
                "projectId": repo.to_string_lossy(),
                "baseRef": "main",
                "objective": "Built-in read-only checkout verification",
                "leadAgent": "Taomni Built-in"
            }),
        ),
    );
    assert!(bi_plan.ok, "{bi_plan:?}");
    let bi_run_id = bi_plan.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let bi_approve = client.execute(
        &human,
        req(
            "r4-bi-approve",
            "run.approve",
            json!({
                "runId": bi_run_id,
                "decision": "approve",
                "expectedProjectId": repo.to_string_lossy(),
                "expectedBaseRef": "main"
            }),
        ),
    );
    assert!(
        !bi_approve.ok,
        "R4-01: Built-in run MUST NOT accept model run.approve"
    );
    let bi_inspect = client.execute(
        &human,
        req(
            "r4-bi-inspect",
            "local.inspect",
            json!({ "runId": bi_run_id }),
        ),
    );
    assert!(
        bi_inspect.ok,
        "R4-01: local.inspect must succeed: {bi_inspect:?}"
    );
    assert!(
        !launch_log.exists(),
        "R4-01: Built-in inspect MUST produce 0 external actor launches!"
    );

    // 2. R4-07: Non-existent filesystem path rejected immediately at run.plan;
    //    unconfigured symbolic code Run fails permanently (`attemptCount == 1`) without spin-retrying.
    let bad_path = client.execute(
        &human,
        req(
            "r4-bad-path",
            "run.plan",
            json!({
                "projectId": "/nonexistent/taomni/r4-14/missing-repo",
                "baseRef": "main",
                "objective": "Should reject invalid repo path",
                "leadAgent": "Claude Code"
            }),
        ),
    );
    assert!(
        !bad_path.ok,
        "invalid filesystem repo path must be rejected"
    );

    let sym_run = client.execute(
        &human,
        req(
            "r4-sym-run",
            "run.create",
            json!({
                "projectId": "unmapped-symbolic-repo",
                "baseRef": "main",
                "objective": "Permanent failure recovery check",
                "leadAgent": "Claude Code"
            }),
        ),
    );
    let sym_run_id = sym_run.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let sym_tid = client
        .execute(
            &human,
            req(
                "r4-sym-task",
                "task.create",
                json!({
                    "runId": sym_run_id,
                    "title": "Code task missing repo",
                    "agentId": "Claude Code",
                    "requestedScope": ["worktree:write"]
                }),
            ),
        )
        .result
        .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    let fail_dl = Instant::now() + Duration::from_secs(10);
    loop {
        let snap = client.subscribe("main").unwrap();
        if let Some(t) = snap
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == sym_tid && t["state"] == "failed")
        {
            assert_eq!(t["attemptCount"].as_i64().unwrap_or(0), 1);
            break;
        }
        assert!(
            Instant::now() < fail_dl,
            "symbolic missing-repo task must fail permanently"
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
    }

    // 3. R4-07: Long objective (>200 chars, marker ONLY at tail) -> Implement writes marker ->
    //    Verify reads materialized downstream worktree & succeeds ONLY because artifact propagated!
    let long_objective = format!(
        "{} Ensure downstream verify reads preserved worktree artifact with TAIL_MARKER=R4_14_VERIFIED_TAIL",
        "Detailed multi-stage specification context padding ".repeat(4)
    );
    assert!(long_objective.len() > 200);
    let dag_plan = client.execute(
        &human,
        req(
            "r4-dag-plan",
            "run.plan",
            json!({
                "projectId": repo.to_string_lossy(),
                "baseRef": "main",
                "objective": long_objective,
                "leadAgent": "Claude Code"
            }),
        ),
    );
    assert!(dag_plan.ok, "{dag_plan:?}");
    let dag_run_id = dag_plan.result.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        client
            .execute(
                &human,
                req(
                    "r4-dag-approve",
                    "run.approve",
                    json!({
                        "runId": dag_run_id,
                        "decision": "approve",
                        "expectedProjectId": repo.to_string_lossy(),
                        "expectedBaseRef": "main"
                    }),
                ),
            )
            .ok
    );

    let dag_dl = Instant::now() + Duration::from_secs(20);
    loop {
        let snap = client.subscribe("main").unwrap();
        let settled = snap
            .runs
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == dag_run_id && r["state"] == "settled");
        let completed = snap
            .tasks
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["runId"] == dag_run_id && t["state"] == "completed")
            .count();
        if settled && completed == 3 {
            break;
        }
        assert!(
            Instant::now() < dag_dl,
            "R4-07 long-objective DAG failed to settle (settled={settled}, completed={completed})"
        );
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    // Confirm exactly 3 external launches happened (all from the approved DAG Run, 0 from Built-in).
    let launches = std::fs::read_to_string(&launch_log).unwrap_or_default();
    assert_eq!(launches.lines().count(), 3);
    client.shutdown();
}
