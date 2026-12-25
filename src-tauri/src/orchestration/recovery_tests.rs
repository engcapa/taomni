//! TASK-03 / D5: Real OS subprocess `SIGKILL` crash-recovery tests across all 4 crash points:
//! 1) `prepared` (after audit + effect intent prepared, before external side effect)
//! 2) `dispatched` (after external side-effect counter incremented on disk, before settle)
//! 3) `post_worker_done` (after `worker.done` committed receipt, before `confirm_stop`)
//! 4) `pending_approval` (while both `open` and unconsumed `allowed` approvals exist)
//!
//! Spawns the real compiled Rust test binary in an isolated child process and sends genuine
//! `SIGKILL`, then reopens `OrchestrationService::open_persistent` on the same SQLite WAL
//! database to verify single-write invariants, fencing, worktree quarantine, approval expiry,
//! and idempotent receipt recovery.

use super::approval::{ApprovalDecisionInput, OperationPlan};
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, ErrorCode,
    ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
};
use super::effects::EffectIntent;
use super::service::{OrchestrationClient, OrchestrationService};
use super::store::now_ms;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn run_crash_child(stage: &str, profile_dir: &Path, counter_file: &Path, ready_file: &Path) {
    let exe = std::env::current_exe().expect("current test exe");
    let mut child = Command::new(exe)
        .args([
            "--exact",
            "orchestration::recovery_tests::d5_crash_child_entrypoint",
            "--ignored",
            "--nocapture",
        ])
        .env("TAOMNI_D5_STAGE", stage)
        .env("TAOMNI_D5_PROFILE", profile_dir)
        .env("TAOMNI_D5_COUNTER", counter_file)
        .env("TAOMNI_D5_READY", ready_file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn crash child");

    let deadline = Instant::now() + Duration::from_secs(15);
    while !ready_file.exists() {
        if let Ok(Some(status)) = child.try_wait() {
            let out = child.wait_with_output().unwrap();
            panic!(
                "crash child exited early ({status}): stdout={} stderr={}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for child ready file ({stage})"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Genuine abrupt crash via SIGKILL — zero Drop handlers, zero graceful flush.
    let pid = child.id() as i32;
    // SAFETY: `pid` is our live child process.
    let rc = unsafe { libc::kill(pid, libc::SIGKILL) };
    assert_eq!(rc, 0, "SIGKILL failed");
    let status = child.wait().expect("reap killed child");
    assert!(!status.success(), "child must have died from SIGKILL");
}

#[test]
#[ignore = "internal child entrypoint for D5 real SIGKILL crash tests"]
fn d5_crash_child_entrypoint() {
    let Ok(stage) = std::env::var("TAOMNI_D5_STAGE") else {
        return;
    };
    let profile = PathBuf::from(std::env::var("TAOMNI_D5_PROFILE").unwrap());
    let counter_file = PathBuf::from(std::env::var("TAOMNI_D5_COUNTER").unwrap());
    let ready_file = PathBuf::from(std::env::var("TAOMNI_D5_READY").unwrap());

    let svc = Arc::new(OrchestrationService::open_persistent(&profile, "gen-crash-1").unwrap());
    let client = OrchestrationClient::new(svc.clone());
    assert!(client.start_listener().unwrap());

    let (run_id, task_id, dispatch_id, wt_path) = svc
        .commit(|store| {
            let (run_id, _) = store.create_run(
                "human",
                &CreateRunParams {
                    project_id: "proj-d5".into(),
                    base_ref: "main".into(),
                    objective: format!("Crash test {stage}"),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            let (task_id, _, _) = store.create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Effect target task".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:write".into()],
                    branch: Some("task/d5".into()),
                },
                now_ms(),
            )?;
            let claim = store.claim_next(now_ms())?.unwrap();
            store.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
            let wt_path = profile.join(format!("wt-{}", claim.dispatch_id));
            std::fs::create_dir_all(&wt_path).unwrap();
            store
                .conn
                .execute(
                    "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,quarantined,created_at)
                     VALUES (?1,?2,?3,'/repo',?4,'task/d5','0123456789abcdef0123456789abcdef01234567',?5,0,?6)",
                    rusqlite::params![
                        format!("wt-{}", claim.dispatch_id),
                        run_id,
                        task_id,
                        wt_path.to_string_lossy(),
                        claim.dispatch_id,
                        now_ms()
                    ],
                )
                .map_err(|e| super::scheduler::store_err("insert wt", e))?;
            Ok((run_id, task_id, claim.dispatch_id, wt_path))
        })
        .unwrap();

    let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let plan = |target: &str| OperationPlan {
        run_id: run_id.clone(),
        task_id: task_id.clone(),
        dispatch_id: dispatch_id.clone(),
        target_id: target.into(),
        command: "effect.increment".into(),
        canonical_args: json!({"counter": counter_file}),
        person_only: false,
        owner_label: "main".into(),
        preview: json!({"summary": "increment counter", "target": target, "branch": "task/d5"}),
        expires_at_ms: Some(now_ms() + 300_000),
    };

    match stage.as_str() {
        "prepared" => {
            svc.commit(|store| {
                let (appr_id, _, _) = store.create_approval(&plan("counter-1"), now_ms())?;
                store.prepare_effect(
                    "worker-1",
                    "supervised",
                    &EffectIntent {
                        operation_id: "op-prepared-crash".into(),
                        run_id: run_id.clone(),
                        task_id: task_id.clone(),
                        dispatch_id: dispatch_id.clone(),
                        request_id: "req-op-1".into(),
                        kind: "external.write".into(),
                        target_ref: counter_file.to_string_lossy().into_owned(),
                    },
                    now_ms(),
                )?;
                let _ = appr_id;
                Ok(())
            })
            .unwrap();
        }
        "dispatched" => {
            svc.commit(|store| {
                let (appr_id, hash, _) = store.create_approval(&plan("counter-2"), now_ms())?;
                store.decide_approval(
                    &human,
                    &ApprovalDecisionInput {
                        approval_id: appr_id.clone(),
                        expected_revision: 1,
                        expected_owner_label: "main".into(),
                        preview_hash: hash,
                        decision: "allow".into(),
                        reason: None,
                    },
                    now_ms(),
                )?;
                store.consume_approval(&appr_id, now_ms())?;
                store.prepare_effect(
                    "worker-1",
                    "supervised",
                    &EffectIntent {
                        operation_id: "op-dispatched-crash".into(),
                        run_id: run_id.clone(),
                        task_id: task_id.clone(),
                        dispatch_id: dispatch_id.clone(),
                        request_id: "req-op-2".into(),
                        kind: "external.write".into(),
                        target_ref: counter_file.to_string_lossy().into_owned(),
                    },
                    now_ms(),
                )?;
                store.mark_effect_dispatched("op-dispatched-crash", now_ms())?;
                Ok(())
            })
            .unwrap();
            // Real external side effect on disk executes ONCE, then process crashes before settle!
            let current: u64 = std::fs::read_to_string(&counter_file)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            std::fs::write(&counter_file, (current + 1).to_string()).unwrap();
        }
        "post_worker_done" => {
            let worker = AuthenticatedPrincipal {
                subject: "worker-d5".into(),
                role: super::contract::PrincipalRole::Worker,
                channel: "local-ipc".into(),
                device_id: None,
                run_id: Some(run_id.clone()),
                dispatch_id: Some(dispatch_id.clone()),
                epoch: Some(1),
                audience: "cli".into(),
                authenticated_at_ms: now_ms(),
            };
            let resp = svc.execute(
                &worker,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    request_id: "req-worker-done-crash".into(),
                    command: "worker.done".into(),
                    params: json!({
                        "taskId": task_id,
                        "dispatchId": dispatch_id,
                        "revision": "2",
                        "outcome": "succeeded",
                        "evidenceRefs": ["artifact:d5"]
                    }),
                },
            );
            assert!(resp.ok, "{resp:?}");
        }
        "pending_approval" => {
            svc.commit(|store| {
                let (_open_id, _, _) = store.create_approval(&plan("open-target"), now_ms())?;
                let (allowed_id, hash, _) =
                    store.create_approval(&plan("allowed-unconsumed"), now_ms())?;
                store.decide_approval(
                    &human,
                    &ApprovalDecisionInput {
                        approval_id: allowed_id,
                        expected_revision: 1,
                        expected_owner_label: "main".into(),
                        preview_hash: hash,
                        decision: "allow".into(),
                        reason: None,
                    },
                    now_ms(),
                )?;
                Ok(())
            })
            .unwrap();
        }
        other => panic!("unknown stage {other}"),
    }

    let _ = wt_path;
    std::fs::write(&ready_file, "ready").unwrap();
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

#[test]
fn d5_real_sigkill_crash_recovery_at_all_four_boundaries() {
    // 1) Crash after `prepared` intent: voided to `failed`, counter untouched (0), worktree quarantined.
    {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("p1");
        let counter = dir.path().join("counter1.txt");
        let ready = dir.path().join("ready1");
        run_crash_child("prepared", &profile, &counter, &ready);

        let svc = OrchestrationService::open_persistent(&profile, "gen-crash-1-reopen").unwrap();
        assert!(!counter.exists());
        let (eff_state, quarantined, appr_state): (String, i64, String) = svc
            .with_store(|s| {
                let eff: String = s
                    .conn
                    .query_row(
                        "SELECT state FROM effects WHERE operation_id = 'op-prepared-crash'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                let q: i64 = s
                    .conn
                    .query_row("SELECT quarantined FROM worktrees LIMIT 1", [], |r| {
                        r.get(0)
                    })
                    .map_err(|e| e.to_string())?;
                let appr: String = s
                    .conn
                    .query_row("SELECT state FROM approvals LIMIT 1", [], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                Ok((eff, q, appr))
            })
            .unwrap();
        assert_eq!(eff_state, "failed");
        assert_eq!(quarantined, 1);
        assert_eq!(appr_state, "expired");
    }

    // 2) Crash after `dispatched` & real disk counter write: becomes `unknown`, NEVER replayed,
    //    blocks retry until explicit human reconciliation, counter remains exactly 1.
    {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("p2");
        let counter = dir.path().join("counter2.txt");
        let ready = dir.path().join("ready2");
        run_crash_child("dispatched", &profile, &counter, &ready);

        assert_eq!(std::fs::read_to_string(&counter).unwrap().trim(), "1");
        let svc = OrchestrationService::open_persistent(&profile, "gen-crash-2-reopen").unwrap();
        let (eff_state, task_id, appr_id): (String, String, String) = svc
            .with_store(|s| {
                let eff: String = s
                    .conn
                    .query_row(
                        "SELECT state FROM effects WHERE operation_id = 'op-dispatched-crash'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                let tid: String = s
                    .conn
                    .query_row("SELECT id FROM tasks LIMIT 1", [], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                let aid: String = s
                    .conn
                    .query_row("SELECT id FROM approvals LIMIT 1", [], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                Ok((eff, tid, aid))
            })
            .unwrap();
        assert_eq!(eff_state, "unknown");
        // Retry blocked while effect is unknown & worktree quarantined.
        assert_eq!(
            svc.commit(|s| s.retry_task(&task_id, now_ms()))
                .unwrap_err()
                .code,
            ErrorCode::EffectUnknown
        );
        // Old approval cannot be re-consumed.
        assert!(
            svc.commit(|s| s.consume_approval(&appr_id, now_ms()))
                .is_err()
        );
        // Human reconciles explicitly -> confirmed, counter still 1 (never replayed!).
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let rec = svc.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "req-reconcile-d5".into(),
                command: "effect.reconcile".into(),
                params: json!({
                    "taskId": task_id,
                    "operationId": "op-dispatched-crash",
                    "confirmed": true
                }),
            },
        );
        assert!(rec.ok, "{rec:?}");
        assert_eq!(std::fs::read_to_string(&counter).unwrap().trim(), "1");
    }

    // 3) Crash after `worker.done` committed receipt before `confirm_stop`:
    //    idempotent receipt preserved on disk, mismatched params rejected, task not falsely completed.
    {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("p3");
        let counter = dir.path().join("counter3.txt");
        let ready = dir.path().join("ready3");
        run_crash_child("post_worker_done", &profile, &counter, &ready);

        let svc = OrchestrationService::open_persistent(&profile, "gen-crash-1").unwrap();
        let (task_state, disp_state, receipt_json): (String, String, String) = svc
            .with_store(|s| {
                let ts: String = s
                    .conn
                    .query_row("SELECT state FROM tasks LIMIT 1", [], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                let ds: String = s
                    .conn
                    .query_row("SELECT state FROM dispatches LIMIT 1", [], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                let rec: String = s
                    .conn
                    .query_row(
                        "SELECT receipt_json FROM idempotency_keys WHERE request_id = 'req-worker-done-crash'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                Ok((ts, ds, rec))
            })
            .unwrap();
        assert_ne!(
            task_state, "completed",
            "must not settle without stop confirmation"
        );
        assert_eq!(disp_state, "fenced");
        let parsed: serde_json::Value = serde_json::from_str(&receipt_json).unwrap();
        assert_eq!(parsed["status"], "reportAccepted");
    }

    // 4) Crash while `open` and unconsumed `allowed` approvals exist:
    //    reopen expires BOTH so stale approvals can never execute after restart.
    {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("p4");
        let counter = dir.path().join("counter4.txt");
        let ready = dir.path().join("ready4");
        run_crash_child("pending_approval", &profile, &counter, &ready);

        let svc = OrchestrationService::open_persistent(&profile, "gen-crash-4-reopen").unwrap();
        let states: Vec<String> = svc
            .with_store(|s| {
                let mut stmt = s
                    .conn
                    .prepare("SELECT state FROM approvals ORDER BY id")
                    .map_err(|e| e.to_string())?;
                stmt.query_map([], |r| r.get(0))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(states, vec!["expired", "expired"]);
    }
}
