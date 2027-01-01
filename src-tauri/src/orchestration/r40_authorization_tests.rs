//! R40 approval, retry, and live-writer authority invariants.
use super::contract::{
    AuthenticatedPrincipal, CreateRunParams, ErrorCode, ORCHESTRATION_PROTOCOL_V1,
    OrchestrationRequest, WorkerDoneParams, WorkerOutcome,
};
use super::service::OrchestrationService;
use super::store::{OrchestrationStore, now_ms};
use serde_json::json;
use std::sync::{Arc, Barrier};
use std::time::Duration;

fn r40_request(
    svc: &OrchestrationService,
    command: &str,
    id: &str,
    params: serde_json::Value,
) -> super::contract::OrchestrationResponse {
    svc.execute(
        &AuthenticatedPrincipal::desktop_human("main", now_ms()),
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: id.into(),
            command: command.into(),
            params,
        },
    )
}

fn r40_plan(svc: &OrchestrationService, id: &str) -> serde_json::Value {
    let plan = r40_request(
        svc,
        "run.plan",
        id,
        json!({"projectId":"demo","baseRef":"main","objective":"Review",
            "leadAgent":"Codex","requestedScope":["worktree:read","fs.stat"]}),
    );
    assert!(plan.ok, "{plan:?}");
    plan.result.unwrap()
}

#[test]
fn r40_cancelled_plan_has_no_retry_authority_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("orchestration.db");
    let (run, task) = {
        let svc = OrchestrationService::open_in_memory("g").unwrap();
        let plan = r40_plan(&svc, "plan");
        let run = plan["runId"].as_str().unwrap().to_owned();
        let task = plan["taskId"].as_str().unwrap().to_owned();
        assert!(
            r40_request(
                &svc,
                "run.approve",
                "cancel",
                json!({"runId":run,"decision":"cancel"})
            )
            .ok
        );
        let retry = r40_request(&svc, "worker.retry", "retry", json!({"taskId":task}));
        assert!(
            !retry.ok,
            "cancelled preview never conveys execution approval"
        );
        assert!(svc.commit(|s| s.claim_next(now_ms())).unwrap().is_none());
        let tasks = svc.commit(|s| s.list_tasks_json(Some(&run))).unwrap();
        assert!(
            tasks
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["state"] == "cancelled" && t["retryBlocked"] == true)
        );
        // Check the durable representation independently after store startup.
        let mut s = OrchestrationStore::open(&db, "g").unwrap();
        let (r, t, _) = s
            .create_scoped_plan(
                "human",
                &CreateRunParams {
                    project_id: "demo".into(),
                    base_ref: "main".into(),
                    objective: "Review".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                &["fs.stat".into()],
                now_ms(),
            )
            .unwrap();
        s.approve_or_cancel_plan(
            &r,
            "pr-watch:superseded",
            "cancel",
            None,
            None,
            None,
            now_ms(),
        )
        .unwrap();
        // Simulate the historical representation from earlier releases: the
        // durable cancellation actor existed before failure_reason did.
        s.conn
            .execute("UPDATE tasks SET failure_reason=NULL WHERE run_id=?1", [&r])
            .unwrap();
        (r, t)
    };
    let mut s = OrchestrationStore::open(&db, "g").unwrap();
    assert!(s.retry_task(&task, now_ms()).is_err());
    assert!(s.claim_next(now_ms()).unwrap().is_none());
    assert_eq!(
        s.list_runs_json()
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == run)
            .unwrap()["state"],
        "settled"
    );
}

#[test]
fn r40_writer_wait_rechecks_mutation_authority() {
    for (command, freeze) in [
        ("run.approve", false),
        ("budget.set", false),
        ("trigger.fire", false),
        ("budget.set", true),
    ] {
        let svc = Arc::new(OrchestrationService::open_in_memory("g").unwrap());
        let plan = r40_plan(&svc, "plan");
        let run = plan["runId"].as_str().unwrap();
        let scope = format!("run:{run}");
        assert!(r40_request(&svc, "trigger.register", "register", json!({
            "id":"queued-trigger","projectId":"demo","kind":"cron","timezone":"UTC",
            "schedule":"* * * * *","templateObjective":"Review","leadAgent":"Codex","baseRef":"main"
        })).ok);
        let args = match command {
            "run.approve" => {
                json!({"runId":run,"decision":"approve","approvedScope":["worktree:read"]})
            }
            "budget.set" => json!({"scopeKey":scope,"limitNano":"10000"}),
            _ => json!({"triggerId":"queued-trigger"}),
        };
        let writer = svc.store_guard().unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let caller = svc.clone();
        let gate = barrier.clone();
        let worker = std::thread::spawn(move || {
            gate.wait();
            r40_request(&caller, command, "queued-mutation", args)
        });
        barrier.wait();
        std::thread::sleep(Duration::from_millis(100));
        let mut revoke = None;
        if freeze {
            svc.shutdown();
        } else {
            let revoker = svc.clone();
            revoke = Some(std::thread::spawn(move || {
                revoker.on_vault_locked(now_ms())
            }));
            while !svc.is_vault_locked() {
                std::thread::yield_now();
            }
            // Lock increments the epoch before waiting for the writer.
            while svc.vault_epoch() == 1 {
                std::thread::yield_now();
            }
        }
        drop(writer);
        let response = worker.join().unwrap();
        if let Some(revoke) = revoke {
            revoke.join().unwrap().unwrap();
        }
        assert!(
            !response.ok,
            "queued {command} admitted after authority loss: {response:?}"
        );
        assert_eq!(
            response.error.unwrap().code,
            if freeze {
                ErrorCode::RuntimeUnavailable
            } else {
                ErrorCode::VaultLocked
            }
        );
        svc.with_store(|s| {
            assert!(s.list_tasks_json(Some(run)).unwrap().as_array().unwrap().iter().all(|t|t["planOnly"]==true));
            assert!(!s.conn.query_row("SELECT EXISTS(SELECT 1 FROM idempotency_keys WHERE request_id='queued-mutation')",[],|r|r.get::<_,bool>(0)).unwrap());
            Ok(())
        }).unwrap();
    }
}

#[test]
fn r40_locked_vault_still_allows_emergency_stop() {
    let svc = OrchestrationService::open_in_memory("g").unwrap();
    let plan = r40_plan(&svc, "plan");
    assert!(
        r40_request(
            &svc,
            "run.approve",
            "approve",
            json!({
                "runId":plan["runId"],"decision":"approve","approvedScope":["worktree:read"]
            })
        )
        .ok
    );
    let claim = svc
        .commit(|s| {
            let claim = s.claim_next(now_ms())?.unwrap();
            s.mark_dispatch_active(&claim.dispatch_id, now_ms())?;
            Ok(claim)
        })
        .unwrap();
    svc.on_vault_locked(now_ms()).unwrap();
    let stopped = r40_request(&svc, "worker.stop", "stop", json!({"taskId":claim.task_id}));
    assert!(stopped.ok, "{stopped:?}");
    svc.with_store(|s| {
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT state FROM dispatches WHERE id=?1",
                    [&claim.dispatch_id],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "stopping"
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn r40_approved_plan_failure_retains_narrowed_scope_on_retry() {
    let svc = OrchestrationService::open_in_memory("g").unwrap();
    let plan = r40_plan(&svc, "plan");
    let run = plan["runId"].as_str().unwrap();
    let task = plan["taskId"].as_str().unwrap();
    let approved = r40_request(
        &svc,
        "run.approve",
        "approve",
        json!({
            "runId":run, "decision":"approve", "approvedScope":["worktree:read"]
        }),
    );
    assert!(approved.ok, "{approved:?}");
    let first = svc
        .commit(|s| {
            let first = s.claim_next(now_ms())?.unwrap();
            assert_eq!(first.task_id, task);
            s.mark_dispatch_active(&first.dispatch_id, now_ms())?;
            let revision: i64 = s
                .conn
                .query_row("SELECT revision FROM tasks WHERE id=?1", [task], |r| {
                    r.get(0)
                })
                .unwrap();
            s.worker_done(
                &WorkerDoneParams {
                    dispatch_id: first.dispatch_id.clone(),
                    task_id: task.into(),
                    revision: revision.to_string(),
                    outcome: WorkerOutcome::Failed,
                    evidence_refs: vec![],
                },
                now_ms(),
            )?;
            s.confirm_stop(&first.dispatch_id, now_ms())?;
            assert!(
                super::grant_lineage::dispatch_binding(
                    s,
                    &first.run_id,
                    &first.dispatch_id,
                    now_ms()
                )
                .is_err()
            );
            Ok(first)
        })
        .unwrap();
    let retry = r40_request(&svc, "worker.retry", "retry", json!({"taskId":task}));
    assert!(retry.ok, "{retry:?}");
    svc.commit(|s| {
        let next = s.claim_next(now_ms())?.unwrap();
        assert_eq!(next.task_id, task);
        assert_ne!(next.dispatch_id, first.dispatch_id);
        assert_eq!(next.attempt_seq, first.attempt_seq + 1);
        let requested: String = s
            .conn
            .query_row(
                "SELECT requested_scope_json FROM tasks WHERE id=?1",
                [task],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&requested).unwrap(),
            json!(["worktree:read"])
        );
        assert!(
            super::grant_lineage::dispatch_binding(s, &first.run_id, &first.dispatch_id, now_ms())
                .is_err()
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn r40_failed_start_cannot_keep_or_reopen_its_grant() {
    let svc = OrchestrationService::open_in_memory("g").unwrap();
    let plan = r40_plan(&svc, "plan");
    let run = plan["runId"].as_str().unwrap();
    let approved = r40_request(
        &svc,
        "run.approve",
        "approve",
        json!({
            "runId": run, "decision": "approve", "approvedScope": ["worktree:read"]
        }),
    );
    assert!(approved.ok, "{approved:?}");
    svc.commit(|s| {
        let first = s.claim_next(now_ms())?.unwrap();
        assert!(
            super::grant_lineage::dispatch_binding(s, run, &first.dispatch_id, now_ms()).is_ok()
        );
        assert_eq!(
            s.record_start_failure(&first.dispatch_id, "transient_start_failure", now_ms())?,
            "ready"
        );
        assert!(
            super::grant_lineage::dispatch_binding(s, run, &first.dispatch_id, now_ms()).is_err()
        );
        let next = s.claim_next(now_ms())?.unwrap();
        assert_ne!(first.dispatch_id, next.dispatch_id);
        assert!(
            super::grant_lineage::dispatch_binding(s, run, &next.dispatch_id, now_ms()).is_ok()
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn r40_reauthorization_does_not_accept_a_stale_request_epoch() {
    let svc = OrchestrationService::open_in_memory("g").unwrap();
    let plan = r40_plan(&svc, "plan");
    let old = svc.vault_epoch();
    svc.on_vault_locked(now_ms()).unwrap();
    svc.on_vault_unlocked();
    let err = svc
        .commit(|_| super::command_authority::verify_live_mutation(&svc, "run.approve", old))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::VaultLocked);
    assert_eq!(err.message_key, "orch.error.vaultEpochChanged");
    let approved = r40_request(
        &svc,
        "run.approve",
        "approve-new",
        json!({
            "runId":plan["runId"],"decision":"approve","approvedScope":["worktree:read"]
        }),
    );
    assert!(approved.ok, "{approved:?}");
}

#[test]
fn r44_locked_admission_is_rejected_without_waiting_for_the_writer() {
    use std::sync::mpsc;
    let svc = Arc::new(OrchestrationService::open_in_memory("r44-locked-entry").unwrap());
    svc.on_vault_locked(now_ms()).unwrap();
    let writer = svc.store_guard().unwrap();
    let (send, receive) = mpsc::channel();
    let worker = svc.clone();
    let call = std::thread::spawn(move || {
        let result = r40_request(
            &worker,
            "budget.set",
            "locked-entry",
            json!({
                "scopeKey":"global","limitNano":"10000"
            }),
        );
        send.send(result).unwrap();
    });
    // A lock-time request must return a denial while the writer is still held.
    let response = receive.recv_timeout(Duration::from_secs(2));
    drop(writer);
    svc.on_vault_unlocked();
    call.join().unwrap();
    let response = response.expect("locked request attempted to queue behind the writer");
    assert_eq!(response.error.unwrap().code, ErrorCode::VaultLocked);
    svc.with_store(|s| {
        assert!(
            !s.conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM idempotency_keys WHERE request_id='locked-entry')",
                    [],
                    |r| r.get::<_, bool>(0)
                )
                .unwrap()
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn r44_transport_admission_epoch_survives_blocking_pool_delay() {
    let svc = OrchestrationService::open_in_memory("r44-transport").unwrap();
    let old = svc.capture_request_epoch("budget.set").unwrap();
    svc.on_vault_locked(now_ms()).unwrap();
    assert_eq!(
        svc.capture_request_epoch("budget.set").unwrap_err().code,
        ErrorCode::VaultLocked
    );
    svc.on_vault_unlocked();
    let response = svc.execute_at_epoch(
        &AuthenticatedPrincipal::desktop_human("main", now_ms()),
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "stale-transport".into(),
            command: "budget.set".into(),
            params: json!({"scopeKey":"global","limitNano":"10000"}),
        },
        Ok(None),
        old,
    );
    assert_eq!(response.error.unwrap().code, ErrorCode::VaultLocked);
    assert!(svc.capture_request_epoch("budget.set").is_ok());
}

#[test]
fn r44_state_commit_rolls_back_after_revocation_but_keeps_external_receipt() {
    use std::sync::mpsc;
    for (command, receipt_survives) in [
        ("settings.update", false),
        ("domain.execute", true),
        ("race.select", false),
        ("race.create", true),
    ] {
        let svc = Arc::new(OrchestrationService::open_in_memory("r44-commit").unwrap());
        let epoch = svc.capture_request_epoch(command).unwrap();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (finish_tx, finish_rx) = mpsc::channel();
        let worker = svc.clone();
        let call = std::thread::spawn(move || {
            worker.commit_for_request(command, epoch, |store| {
                store.conn.execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES('r44-receipt','true',1)",
                [],
            ).unwrap();
                ready_tx.send(()).unwrap();
                finish_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                Ok(())
            })
        });
        ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let revoker = svc.clone();
        let revoke = std::thread::spawn(move || revoker.on_vault_locked(now_ms()));
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !svc.is_vault_locked() {
            assert!(
                std::time::Instant::now() < deadline,
                "revocation waited for the writer"
            );
            std::thread::yield_now();
        }
        finish_tx.send(()).unwrap();
        assert_eq!(
            call.join().unwrap().unwrap_err().code,
            ErrorCode::VaultLocked
        );
        revoke.join().unwrap().unwrap();
        svc.with_store(|store| {
            let persisted: bool = store
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM settings WHERE key='r44-receipt')",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(persisted, receipt_survives, "{command}");
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn r44_bootstrap_preserves_empty_profile_but_fences_initialized_locked_vault() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault.db");
    let vault = crate::vault::Vault::open(&path).unwrap();
    let empty = OrchestrationService::open_in_memory("r44-empty-vault").unwrap();
    empty.initialize_vault_authority(&vault).unwrap();
    assert!(empty.capture_request_epoch("run.plan").is_ok());
    vault.init("fixture-password").unwrap();
    drop(vault);
    let locked = crate::vault::Vault::open(&path).unwrap();
    let svc = OrchestrationService::open_in_memory("r44-locked-vault").unwrap();
    svc.initialize_vault_authority(&locked).unwrap();
    assert_eq!(
        svc.capture_request_epoch("run.plan").unwrap_err().code,
        ErrorCode::VaultLocked
    );
    assert!(svc.capture_request_epoch("worker.stop").is_ok());
    assert!(svc.capture_request_epoch("mcp.grant_revoke").is_ok());
}
