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

#[path = "orchestration_disk.rs"]
mod disk;
#[path = "orchestration_latency.rs"]
mod latency;
#[path = "orchestration_pair.rs"]
mod pairing;
#[path = "orchestration_process_tree.rs"]
mod process_tree;

fn write_bench_worker_script(dir: &Path) -> PathBuf {
    let p = dir.join("prod_bench_worker.py");
    let code = include_str!("../fixtures/orchestration-perf-worker.py");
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
        .expect("Linux benchmark requires a real RSS reading")
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    assert!(!sorted.is_empty(), "missing latency samples");
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn remaining_worktrees(root: &Path, run: &str) -> usize {
    match std::fs::read_dir(root.join(run)) {
        Ok(entries) => entries
            .map(|entry| entry.expect("read worktree directory entry"))
            .count(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => panic!("cannot verify worktree cleanup: {e}"),
    }
}

// Use a separate Run to stop a real, permission-blocked worker. A wire
// acknowledgement alone is not an exit or a released execution slot.
async fn cancellation_sample(
    client: &OrchestrationClient,
    human: &AuthenticatedPrincipal,
    repo: &Path,
    root: &Path,
) -> f64 {
    let run=client.execute(human,req("perf-cancel-run","run.create",json!({
        "projectId":repo.to_string_lossy(),"baseRef":"main","leadAgent":"Claude Code","objective":"cancel probe"
    })));
    let id = run.result.unwrap()["runId"].as_str().unwrap().to_owned();
    let task=client.execute(human,req("perf-cancel-task","task.create",json!({
        "runId":id,"title":"cancel while waiting for native permission","agentId":"Claude Code",
        "requestedScope":["worktree:write"],"branch":format!("bench/stop-{id}")
    })));
    let tid = task.result.unwrap()["taskId"].as_str().unwrap().to_owned();
    let start = Instant::now();
    let mut requested = None;
    while start.elapsed() < Duration::from_secs(45) {
        let snap = client.subscribe("main").unwrap();
        client.unsubscribe(&snap.subscription_id);
        let open = snap
            .approvals
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["taskId"] == tid && a["state"] == "open");
        if let Some(stopped) = requested {
            let cancelled = snap
                .tasks
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["id"] == tid && t["state"] == "cancelled");
            if cancelled
                && !open
                && snap.settings["activeSlots"] == 0
                && remaining_worktrees(root, &id) == 0
            {
                return Instant::now().duration_since(stopped).as_secs_f64() * 1000.;
            }
        } else if open {
            assert_eq!(snap.settings["activeSlots"], 1);
            requested = Some(Instant::now());
            let response = client.execute(
                human,
                req("perf-cancel-stop", "worker.stop", json!({"taskId":tid})),
            );
            assert!(response.ok, "{response:?}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("worker did not reach permission, cancellation and cleanup in time");
}

fn binary_digest(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).unwrap();
    let mut bytes = [0u8; 32768];
    let mut digest = Sha256::new();
    loop {
        let n = file.read(&mut bytes).unwrap();
        if n == 0 {
            return hex::encode(digest.finalize());
        }
        digest.update(&bytes[..n]);
    }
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
    let cli_hash = binary_digest(&cli_bin);
    let worker_hash = binary_digest(&worker_bin);
    let suite = std::env::current_exe().unwrap();
    let suite_hash = binary_digest(&suite);
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());

    let with_tree = process_tree::enabled();
    let with_interval = process_tree::interval_enabled(with_tree);
    let pairing = pairing::begin(&repo);
    let start_us = latency::now() / 1000;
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

        let mut disk = disk::Sampler::new(&repo, &data_dir, &wt_base, workers);
        let mut tree = with_tree.then(|| {
            let probe = process_tree::Sampler::new(workers);
            if with_interval {
                probe.with_interval()
            } else {
                probe
            }
        });
        disk.observe("baseline").unwrap();
        if let Some(probe) = &mut tree {
            probe.observe("baseline").unwrap();
        }
        let baseline_rss = read_rss_kb();
        let mut peak_rss = baseline_rss;
        let mut launches = std::collections::HashMap::new();
        let mut startup_ms = Vec::new();
        let mut snapshots_ms = Vec::new();
        let mut db_ms = Vec::new();
        let mut peak_slots = 0;
        let mut reached_barrier = false;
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
            let submitted = Instant::now();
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
            let task_id = t_resp.result.unwrap()["taskId"]
                .as_str()
                .unwrap()
                .to_owned();
            assert!(launches.insert(task_id, submitted).is_none());
        }

        let mut decided = std::collections::HashMap::<String, Instant>::new();
        let mut completed_seen = std::collections::HashSet::<String>::new();
        let mut appr_to_settle_ms = Vec::new();
        let mut wal_peak_bytes = 0u64;
        let deadline = Instant::now() + Duration::from_secs(30);

        while Instant::now() < deadline {
            let db_start = Instant::now();
            let slots = svc
                .with_store(|s| s.active_slot_count().map_err(|e| e.message_key))
                .unwrap();
            db_ms.push(db_start.elapsed().as_secs_f64() * 1000.);
            assert!(slots <= workers);
            peak_slots = peak_slots.max(slots);
            peak_rss = peak_rss.max(read_rss_kb());
            let fetch = Instant::now();
            let snap = client.subscribe("main").unwrap();
            client.unsubscribe(&snap.subscription_id);
            snapshots_ms.push(fetch.elapsed().as_secs_f64() * 1000.);
            let approvals = snap.approvals.as_array().cloned().unwrap_or_default();
            let tasks = snap.tasks.as_array().cloned().unwrap_or_default();
            let runs = snap.runs.as_array().cloned().unwrap_or_default();

            // Hold every native permission until the entire cohort is
            // demonstrably resident. Otherwise sequential workers could
            // masquerade as a concurrent capacity measurement.
            for a in approvals.iter().filter(|a| a["state"] == "open") {
                if let Some(at) = launches.remove(a["taskId"].as_str().unwrap()) {
                    startup_ms.push(at.elapsed().as_secs_f64() * 1000.);
                }
            }
            if !reached_barrier && launches.is_empty() && slots == workers {
                assert_eq!(
                    approvals.iter().filter(|a| a["state"] == "open").count(),
                    workers
                );
                disk.observe("blocked").unwrap();
                if let Some(probe) = &mut tree {
                    probe.observe("blocked").unwrap();
                }
                reached_barrier = true;
            }
            for appr in approvals.iter().filter(|_| reached_barrier) {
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
        assert!(reached_barrier);
        assert_eq!(startup_ms.len(), workers);
        assert_eq!(appr_to_settle_ms.len(), workers);
        assert_eq!(peak_slots, workers);
        assert!(wal_peak_bytes > 0);
        let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        disk.observe("settled").unwrap();
        if let Some(probe) = &mut tree {
            probe.observe("settled").unwrap();
        }
        let cancel_ms = cancellation_sample(&client, &human, &repo, &wt_base).await;
        let timing = latency::measure(&client, &human, &repo, &data_dir, &wt_base, workers).await;
        let shutdown = Instant::now();
        client.shutdown();
        let shutdown_ms = shutdown.elapsed().as_secs_f64() * 1000.;

        let released = Arc::downgrade(&svc);
        drop(client);
        drop(svc);
        tokio::time::timeout(Duration::from_secs(10), async {
            while released.strong_count() > 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the supervisor still owns the profile");
        let profile_timing = timing.reopen(&data_dir, workers);
        disk.observe("reopened").unwrap();
        if let Some(probe) = &mut tree {
            probe.observe("reopened").unwrap();
        }

        let run_wt_dir = wt_base.join(&run_id);
        let leftover = remaining_worktrees(&wt_base, &run_id);
        assert_eq!(leftover, 0, "leftover worktree dirs in {run_wt_dir:?}");

        appr_to_settle_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for samples in [&mut startup_ms, &mut snapshots_ms, &mut db_ms] {
            samples.sort_by(f64::total_cmp);
        }
        let rss_kb = read_rss_kb();
        let mut row = json!({
            "workers": workers,
            "questionCohort": profile_timing,
            "disk": disk.finish(),
            "driver": "production_supervisor",
            "provider": "isolated_fixture",
            "peakSlots": peak_slots,
            "startupToApprovalMs": startup_ms,
            "startupToApprovalP50Ms": percentile(&startup_ms,0.50),
            "startupToApprovalP95Ms": percentile(&startup_ms,0.95),
            "approvalToSettleMs": appr_to_settle_ms,
            "dbSlotQueryMs": db_ms,
            "dbSlotQueryP50Ms": percentile(&db_ms,0.50),
            "dbSlotQueryP95Ms": percentile(&db_ms,0.95),
            "snapshotMs": snapshots_ms,
            "snapshotP50Ms": percentile(&snapshots_ms,0.50),
            "snapshotP95Ms": percentile(&snapshots_ms,0.95),
            "snapshotSamples": snapshots_ms.len(),
            "cancelToCleanupMs": cancel_ms,
            "shutdownMs": shutdown_ms,
            "baselineCoreRssKb":baseline_rss,
            "sampledPeakCoreRssKb":peak_rss,
            "totalWallMs": (total_ms * 10.0).round() / 10.0,
            "approvalToSettleP50Ms": (percentile(&appr_to_settle_ms, 0.5) * 10.0).round() / 10.0,
            "approvalToSettleP95Ms": (percentile(&appr_to_settle_ms, 0.95) * 10.0).round() / 10.0,
            "rssKb": rss_kb,
            "walPeakBytes": wal_peak_bytes,
            "leftoverWorktrees": leftover
        });
        if let Some(probe) = tree {
            row["processTree"] = probe.finish();
        }
        summary.push(row);
    }
    let end_us = latency::now() / 1000;
    assert_eq!(cli_hash, binary_digest(&cli_bin));
    assert_eq!(worker_hash, binary_digest(&worker_bin));
    assert_eq!(suite_hash, binary_digest(&suite));
    let field = |name| std::env::var(name).unwrap_or_default();
    let mut context = json!({
        "version": if with_interval { 7 } else if with_tree { 5 } else { 3 }, "source": field("GITHUB_SHA"), "run": field("GITHUB_RUN_ID"),
        "attempt": field("GITHUB_RUN_ATTEMPT"), "job": field("GITHUB_JOB"),
        "platform": field("RUNNER_OS"), "architecture": field("RUNNER_ARCH"),
        "cliSha256":cli_hash, "workerSha256":worker_hash, "suiteSha256":suite_hash,
    });
    if let Some(pair) = pairing {
        context["version"] = json!(if with_interval {
            8
        } else if with_tree {
            6
        } else {
            4
        });
        context["pairing"] = pair.finish(&repo, start_us, end_us);
    }
    println!("ORCH_PERF_CONTEXT={context}");
    println!(
        "ORCH_PERF_METRICS={}",
        serde_json::to_string(&summary).unwrap()
    );
}
