//! Integration tests & 1/3/5-worker performance benchmark for Taomni Agent Orchestration Platform
//! (TASK-25 / AC-01–15, AC-17–19).

use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;
use taomni_lib::orchestration::actor_io::PermissionDecision;
use taomni_lib::orchestration::adapters::AdapterEvent;
use taomni_lib::orchestration::approval::OperationPlan;
use taomni_lib::orchestration::cc_actor::{CcActor, CcLaunchPlan};
use taomni_lib::orchestration::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, WorkerDoneParams, WorkerOutcome,
};
use taomni_lib::orchestration::service::OrchestrationService;
use taomni_lib::orchestration::store::now_ms;
use taomni_lib::orchestration::worktree_mgr::WorktreeManager;

fn req(id: &str, command: &str, params: serde_json::Value) -> OrchestrationRequest {
    OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: id.into(),
        command: command.into(),
        params,
    }
}

#[test]
fn orchestration_windowless_end_to_end_p0_p1_p2_flows() {
    let dir = tempfile::tempdir().unwrap();
    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let run_id: String;
    {
        let orch = OrchestrationService::open_persistent(dir.path(), "int-gen-1").unwrap();

        // P0: Create run + task via real persistent service execute.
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
                    "spec": {},
                    "requestedScope": ["worktree:read"]
                }),
            ),
        );
        assert!(t1.ok, "{t1:?}");
        let task_id = t1.result.unwrap()["taskId"].as_str().unwrap().to_string();

        // P1: Handoff prepare + confirm + domain.probe.
        let ho = orch.execute(
            &human,
            req(
                "int-ho-1",
                "handoff.prepare",
                json!({
                    "sourceTaskId": task_id,
                    "sourceRevision": 1,
                    "targetThread": "codex-target",
                    "budgetBytes": 4096,
                    "items": [
                        {
                            "itemId": "i1",
                            "kind": "summary",
                            "label": "public",
                            "content": "Sanitized diagnostic summary",
                            "priority": 10
                        }
                    ]
                }),
            ),
        );
        assert!(ho.ok, "{ho:?}");
        let ho_res = ho.result.unwrap();
        let ho_confirm = orch.execute(
            &human,
            req(
                "int-ho-2",
                "handoff.confirm",
                json!({
                    "handoffId": ho_res["handoffId"],
                    "targetThread": "codex-target",
                    "previewHash": ho_res["previewHash"],
                    "runId": run_id,
                    "deliveryMode": "native"
                }),
            ),
        );
        assert!(ho_confirm.ok, "{ho_confirm:?}");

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
                    "schedule": "0 * * * *",
                    "templateObjective": "Hourly check",
                    "leadAgent": "Claude Code",
                    "baseRef": "main"
                }),
            ),
        );
        assert!(tr_reg.ok, "{tr_reg:?}");
        let tr_fire = orch.execute(
            &human,
            req(
                "int-tr-2",
                "trigger.fire",
                json!({"triggerId": "cron-e2e", "slotSec": 1767225600}),
            ),
        );
        assert!(tr_fire.ok, "{tr_fire:?}");

        let pr_open = orch.execute(
            &human,
            req(
                "int-pr-1",
                "pr.watch",
                json!({
                    "prKey": "org/repo#99",
                    "runId": run_id,
                    "taskId": task_id,
                    "repoId": "org/repo",
                    "prNumber": 99,
                    "headOid": "abc123"
                }),
            ),
        );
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

    // Reopen fresh persistent instance and confirm persistence survived drop/restart!
    let orch2 = OrchestrationService::open_persistent(dir.path(), "int-gen-2").unwrap();
    let runs = orch2.execute(&human, req("int-list", "run.list", json!({})));
    assert!(runs.ok);
    let arr = runs.result.unwrap()["runs"].as_array().unwrap().clone();
    assert!(arr.iter().any(|r| r["id"] == run_id));
}

#[cfg(target_os = "linux")]
fn write_fast_worker_script(dir: &Path) -> PathBuf {
    let p = dir.join("bench_worker.py");
    let code = r#"#!/usr/bin/env python3
import json, sys
def emit(o):
    sys.stdout.write(json.dumps(o) + "\n")
    sys.stdout.flush()
for raw in sys.stdin:
    if not raw.strip():
        continue
    msg = json.loads(raw)
    if msg.get("type") == "user":
        emit({"type":"system","subtype":"init","session_id":"bench-sid","tools":["Write"]})
        emit({"type":"control_request","request_id":"req-1","request":{"subtype":"can_use_tool","tool_name":"Write","tool_use_id":"tu-1","input":{"path":"ok.txt"}}})
        resp = json.loads(sys.stdin.readline())
        assert resp["response"]["response"]["behavior"] == "allow"
        emit({"type":"result","subtype":"success","session_id":"bench-sid","is_error":False,"usage":{"input_tokens":100,"output_tokens":50}})
"#;
    std::fs::write(&p, code).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Real 1 / 3 / 5 isolated worktree worker performance benchmark on a disposable Git repository.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn orchestration_perf_benchmark_1_3_5_workers() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("bench-repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Bench"],
        vec!["config", "user.email", "bench@example.invalid"],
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
    std::fs::write(repo.join("README.md"), "bench repo\n").unwrap();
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
    let worker_bin = write_fast_worker_script(dir.path());

    let mut summary = Vec::new();
    for workers in [1usize, 3, 5] {
        let data_dir = dir.path().join(format!("data-{workers}"));
        let wt_base = dir.path().join(format!("wts-{workers}"));
        let svc = Arc::new(
            OrchestrationService::open_persistent(&data_dir, format!("gen-{workers}")).unwrap(),
        );
        svc.with_store(|s| {
            s.save_max_concurrent_slots(workers)
                .map_err(|e| e.to_string())
        })
        .unwrap();
        let mgr = Arc::new(WorktreeManager::default());
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());

        let t_total = Instant::now();
        let (run_id, _) = svc
            .with_store(|s| {
                s.create_run(
                    "human",
                    &CreateRunParams {
                        project_id: repo.to_string_lossy().into_owned(),
                        base_ref: "main".into(),
                        objective: format!("Bench {workers} workers"),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap();
        for i in 0..workers {
            svc.with_store(|s| {
                s.create_task(
                    &CreateTaskParams {
                        run_id: run_id.clone(),
                        title: format!("Worker task {i}"),
                        agent_id: "Claude Code".into(),
                        parent_task_id: None,
                        depends_on: vec![],
                        spec: json!({}),
                        requested_scope: vec!["worktree:write".into()],
                        branch: Some(format!("bench/w{workers}-{i}")),
                    },
                    now_ms(),
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap();
        }

        let mut wt_ms = Vec::new();
        let mut appr_ms = Vec::new();
        let mut settle_ms = Vec::new();
        let mut provisioned = Vec::new();
        let mut actors = Vec::new();

        for i in 0..workers {
            let claim = svc
                .with_store(|s| s.claim_next(now_ms()).map_err(|e| format!("{e:?}")))
                .unwrap()
                .unwrap();
            let t_wt = Instant::now();
            let wt = mgr
                .provision_attempt(
                    &svc,
                    &wt_base,
                    &repo,
                    "main",
                    &run_id,
                    &claim.task_id,
                    &claim.dispatch_id,
                    &format!("bench/w{workers}-{i}"),
                    None,
                )
                .unwrap();
            wt_ms.push(t_wt.elapsed().as_secs_f64() * 1000.0);
            svc.with_store(|s| {
                s.mark_dispatch_active(&claim.dispatch_id, now_ms())
                    .map_err(|e| format!("{e:?}"))
            })
            .unwrap();
            let actor = Arc::new(
                CcActor::spawn(CcLaunchPlan {
                    binary: worker_bin.to_string_lossy().into_owned(),
                    worktree_cwd: wt.worktree_path.clone(),
                    attempt_epoch: claim.epoch as u64,
                    context_generation: 1,
                    resume_session_id: None,
                    permission_prompts_host: true,
                    restricted: true,
                    extra_args: vec![],
                    proxy_url: None,
                    extra_env: vec![],
                })
                .await
                .unwrap(),
            );
            actor.submit_prompt("bench").await.unwrap();
            provisioned.push((claim, wt));
            actors.push(actor);
        }

        let mut wal_peak_bytes = 0u64;
        for idx in 0..workers {
            let (claim, wt) = &provisioned[idx];
            let actor = &actors[idx];
            let mut rx = actor.subscribe();
            let t_appr = Instant::now();
            while actor.pending_permissions().is_empty() {
                let _ = rx.recv().await;
            }
            let key = actor.pending_permissions()[0].key.clone();
            let (aid, hash, _) = svc
                .with_store(|s| {
                    s.create_approval(
                        &OperationPlan {
                            run_id: run_id.clone(),
                            task_id: claim.task_id.clone(),
                            dispatch_id: claim.dispatch_id.clone(),
                            target_id: "ok.txt".into(),
                            command: "provider.Write".into(),
                            canonical_args: json!({"path":"ok.txt"}),
                            person_only: false,
                            owner_label: "main".into(),
                            preview: json!({"target":"ok.txt","branch":"main","summary":"write"}),
                            expires_at_ms: Some(now_ms() + 60_000),
                        },
                        now_ms(),
                    )
                    .map_err(|e| format!("{e:?}"))
                })
                .unwrap();
            let dec = svc.execute(
                &human,
                req(
                    &format!("b-appr-{workers}-{idx}"),
                    "approval.decide",
                    json!({
                        "approvalId": aid,
                        "expectedRevision": 1,
                        "expectedOwnerLabel": "main",
                        "previewHash": hash,
                        "decision": "allow"
                    }),
                ),
            );
            assert!(dec.ok, "{dec:?}");
            actor
                .answer_permission(
                    &key,
                    PermissionDecision::AllowOnce {
                        updated_input: None,
                    },
                )
                .await
                .unwrap();
            loop {
                if matches!(rx.recv().await, Ok(e) if matches!(e.event, AdapterEvent::ForegroundEnded { .. }))
                {
                    break;
                }
            }
            appr_ms.push(t_appr.elapsed().as_secs_f64() * 1000.0);

            let t_set = Instant::now();
            svc.with_store(|s| {
                s.worker_done(
                    &WorkerDoneParams {
                        task_id: claim.task_id.clone(),
                        dispatch_id: claim.dispatch_id.clone(),
                        revision: "2".into(),
                        outcome: WorkerOutcome::Succeeded,
                        evidence_refs: vec![],
                    },
                    now_ms(),
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap();
            let proof = actor.stop().await;
            assert!(proof.confirmed_exited);
            svc.with_store(|s| {
                s.confirm_stop(&claim.dispatch_id, now_ms())
                    .map_err(|e| format!("{e:?}"))
            })
            .unwrap();
            mgr.safe_cleanup(&svc, &wt.worktree_id, &proof).unwrap();
            assert!(!wt.worktree_path.exists());
            settle_ms.push(t_set.elapsed().as_secs_f64() * 1000.0);

            let wal = std::fs::metadata(data_dir.join("orchestration.db-wal"))
                .map(|m| m.len())
                .unwrap_or(0);
            wal_peak_bytes = wal_peak_bytes.max(wal);
        }

        wt_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        appr_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        settle_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;
        let rss_kb = read_rss_kb();
        summary.push(json!({
            "workers": workers,
            "totalWallMs": (total_ms * 10.0).round() / 10.0,
            "worktreeP50Ms": (percentile(&wt_ms, 0.5) * 10.0).round() / 10.0,
            "worktreeP95Ms": (percentile(&wt_ms, 0.95) * 10.0).round() / 10.0,
            "approvalRoundtripP50Ms": (percentile(&appr_ms, 0.5) * 10.0).round() / 10.0,
            "approvalRoundtripP95Ms": (percentile(&appr_ms, 0.95) * 10.0).round() / 10.0,
            "settleCleanupP50Ms": (percentile(&settle_ms, 0.5) * 10.0).round() / 10.0,
            "settleCleanupP95Ms": (percentile(&settle_ms, 0.95) * 10.0).round() / 10.0,
            "rssKb": rss_kb,
            "walPeakBytes": wal_peak_bytes,
            "leftoverWorktrees": 0
        }));
    }
    println!(
        "ORCH_PERF_METRICS={}",
        serde_json::to_string(&summary).unwrap()
    );
}
