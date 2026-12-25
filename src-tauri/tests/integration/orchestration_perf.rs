//! Production-supervisor-driven 1 / 3 / 5 worker performance benchmark (TASK-25 / CR-02).

use super::{ensure_taomni_cli_binary, init_disposable_git_repo, req};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use taomni_lib::orchestration::contract::AuthenticatedPrincipal;
use taomni_lib::orchestration::service::{OrchestrationClient, OrchestrationService};
use taomni_lib::orchestration::store::now_ms;
use taomni_lib::orchestration::supervisor::SupervisorConfig;

fn write_bench_worker_script(dir: &Path) -> PathBuf {
    let p = dir.join("prod_bench_worker.py");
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

task_id = os.environ["TAOMNI_TASK_ID"]
dispatch_id = os.environ["TAOMNI_DISPATCH_ID"]
sid = f"bench-sid-{task_id}"

for raw in sys.stdin:
    if not raw.strip():
        continue
    msg = json.loads(raw)
    if msg.get("type") == "user":
        emit({"type":"system","subtype":"init","session_id":sid,"tools":["Write"]})
        emit({
            "type":"control_request",
            "request_id":"req-1",
            "request":{"subtype":"can_use_tool","tool_name":"Write","tool_use_id":"tu-1","input":{"path":"ok.txt"}}
        })
        resp = json.loads(sys.stdin.readline())
        assert resp["response"]["response"]["behavior"] == "allow"
        with open("ok.txt", "w") as fh:
            fh.write(f"done:{task_id}\n")
        emit({"type":"result","subtype":"success","session_id":sid,"is_error":False,"usage":{"input_tokens":100,"output_tokens":50}})
        time.sleep(0.01)
        run_cli(["worker-done", "--task-id", task_id, "--dispatch-id", dispatch_id, "--revision", "2", "--outcome", "succeeded"])
        break
"#;
    std::fs::write(&p, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn read_rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
        })
        .unwrap_or(0)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Real 1 / 3 / 5 worker performance benchmark driven 100% by the production
/// `RuntimeSupervisorHandle` (zero manual claim/spawn/settle calls!).
#[tokio::test]
async fn orchestration_perf_benchmark_1_3_5_workers() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("bench-repo");
    init_disposable_git_repo(&repo);
    let cli_bin = ensure_taomni_cli_binary();
    let worker_bin = write_bench_worker_script(dir.path());
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());

    let mut summary = Vec::new();
    for workers in [1usize, 3, 5] {
        let data_dir = dir.path().join(format!("data-{workers}"));
        let wt_base = dir.path().join(format!("wts-{workers}"));
        let svc = Arc::new(
            OrchestrationService::open_persistent(&data_dir, format!("gen-prod-{workers}"))
                .unwrap(),
        );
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

        let s_upd = client.execute(
            &human,
            req(
                &format!("bench-slots-{workers}"),
                "settings.update",
                json!({ "maxConcurrentSlots": workers }),
            ),
        );
        assert!(s_upd.ok);

        let t_total = Instant::now();
        let r_resp = client.execute(
            &human,
            req(
                &format!("bench-run-{workers}"),
                "run.create",
                json!({
                    "projectId": repo.to_string_lossy(),
                    "baseRef": "main",
                    "objective": format!("Prod supervisor bench {workers} workers"),
                    "leadAgent": "Claude Code"
                }),
            ),
        );
        assert!(r_resp.ok);
        let run_id = r_resp.result.unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();

        for i in 0..workers {
            let t_resp = client.execute(
                &human,
                req(
                    &format!("bench-task-{workers}-{i}"),
                    "task.create",
                    json!({
                        "runId": run_id,
                        "title": format!("Prod bench worker {i}"),
                        "agentId": "Claude Code",
                        "requestedScope": ["worktree:write"],
                        "branch": format!("bench/w{workers}-{i}")
                    }),
                ),
            );
            assert!(t_resp.ok);
        }

        let mut decided = std::collections::HashMap::<String, Instant>::new();
        let mut completed_seen = std::collections::HashSet::<String>::new();
        let mut appr_to_settle_ms = Vec::new();
        let mut wal_peak_bytes = 0u64;
        let deadline = Instant::now() + Duration::from_secs(30);

        while Instant::now() < deadline {
            let snap = client.subscribe("main").unwrap();
            client.unsubscribe(&snap.subscription_id);
            let approvals = snap.approvals.as_array().cloned().unwrap_or_default();
            let tasks = snap.tasks.as_array().cloned().unwrap_or_default();
            let runs = snap.runs.as_array().cloned().unwrap_or_default();

            for appr in &approvals {
                let tid = appr["taskId"].as_str().unwrap_or_default();
                let aid = appr["id"].as_str().unwrap_or_default();
                if appr["state"] == "open" && !tid.is_empty() && !decided.contains_key(tid) {
                    let dec = client.execute(
                        &human,
                        req(
                            &format!("bench-appr-{workers}-{aid}"),
                            "approval.decide",
                            json!({
                                "approvalId": aid,
                                "expectedRevision": appr["revision"].as_str().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1),
                                "expectedOwnerLabel": appr["ownerLabel"],
                                "previewHash": appr["previewHash"],
                                "decision": "allow"
                            }),
                        ),
                    );
                    assert!(dec.ok, "{dec:?}");
                    decided.insert(tid.to_string(), Instant::now());
                }
            }

            for task in &tasks {
                let tid = task["id"].as_str().unwrap_or_default();
                if task["state"] == "completed" && completed_seen.insert(tid.to_string()) {
                    if let Some(t0) = decided.get(tid) {
                        appr_to_settle_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                    }
                }
            }

            let wal = std::fs::metadata(data_dir.join("orchestration.db-wal"))
                .map(|m| m.len())
                .unwrap_or(0);
            wal_peak_bytes = wal_peak_bytes.max(wal);

            if runs
                .iter()
                .any(|r| r["id"].as_str() == Some(&run_id) && r["state"] == "settled")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        assert_eq!(
            completed_seen.len(),
            workers,
            "not all {workers} workers settled via production supervisor"
        );
        let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        client.shutdown();

        let run_wt_dir = wt_base.join(&run_id);
        let leftover = std::fs::read_dir(&run_wt_dir)
            .map(|rd| rd.flatten().count())
            .unwrap_or(0);
        assert_eq!(leftover, 0, "leftover worktree dirs in {run_wt_dir:?}");

        appr_to_settle_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let rss_kb = read_rss_kb();
        summary.push(json!({
            "workers": workers,
            "driver": "production_supervisor",
            "totalWallMs": (total_ms * 10.0).round() / 10.0,
            "approvalToSettleP50Ms": (percentile(&appr_to_settle_ms, 0.5) * 10.0).round() / 10.0,
            "approvalToSettleP95Ms": (percentile(&appr_to_settle_ms, 0.95) * 10.0).round() / 10.0,
            "rssKb": rss_kb,
            "walPeakBytes": wal_peak_bytes,
            "leftoverWorktrees": leftover
        }));
    }
    println!(
        "ORCH_PERF_METRICS={}",
        serde_json::to_string(&summary).unwrap()
    );
}
