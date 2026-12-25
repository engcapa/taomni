//! Exhaustive wire-command dispatch & principal authority matrix regression tests (R3-16 / CR-20).

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole, WorkerOutcome,
};
use super::schema_export::COMMANDS;
use super::service::OrchestrationService;
use super::store::now_ms;
use serde_json::{Value, json};

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn mobile_human(device_id: &str) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("mobile:{device_id}"),
        role: PrincipalRole::Human,
        channel: format!("mobile:{device_id}"),
        device_id: Some(device_id.into()),
        run_id: None,
        dispatch_id: None,
        epoch: None,
        audience: "mobile".into(),
        authenticated_at_ms: now_ms(),
    }
}

fn bound_principal(
    role: PrincipalRole,
    run_id: &str,
    dispatch_id: &str,
    epoch: u64,
) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("{role:?}:{dispatch_id}"),
        role,
        channel: "cli".into(),
        device_id: None,
        run_id: Some(run_id.into()),
        dispatch_id: Some(dispatch_id.into()),
        epoch: Some(epoch),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    }
}

fn exec(
    svc: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req_id: &str,
    command: &str,
    params: Value,
) -> super::contract::OrchestrationResponse {
    svc.execute(
        principal,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: req_id.into(),
            command: command.into(),
            params,
        },
    )
}

#[test]
fn r3_16_every_wire_command_enforces_authority_matrix_and_dispatches_real_handlers() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-all-matrix").unwrap();
    let h = human();
    let mob = mobile_human("dev-matrix-1");
    let unbound_worker = AuthenticatedPrincipal {
        subject: "worker:unbound".into(),
        role: PrincipalRole::Worker,
        channel: "cli".into(),
        device_id: None,
        run_id: None,
        dispatch_id: None,
        epoch: Some(1),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    };
    let unbound_coord = AuthenticatedPrincipal {
        subject: "coord:unbound".into(),
        role: PrincipalRole::Coordinator,
        channel: "cli".into(),
        device_id: None,
        run_id: None,
        dispatch_id: None,
        epoch: Some(1),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    };

    // 1. Every schema command must have a real handler (never unknownCommand).
    assert_eq!(COMMANDS.len(), 66);
    for (idx, cmd) in COMMANDS.iter().enumerate() {
        let resp = exec(&svc, &h, &format!("h-{idx}"), cmd, json!({}));
        if let Some(err) = resp.error {
            assert_ne!(
                err.message_key, "orch.error.unknownCommand",
                "wire command '{cmd}' fell through to unknownCommand!"
            );
        }
        // Unbound worker MUST be denied on EVERY single command (never allowed without active lease)!
        let w_resp = exec(&svc, &unbound_worker, &format!("uw-{idx}"), cmd, json!({}));
        assert!(
            !w_resp.ok && w_resp.error.as_ref().unwrap().code == ErrorCode::Unauthorized,
            "unbound worker MUST be rejected for '{cmd}', got {w_resp:?}"
        );
        // Unbound coordinator may ONLY call run.create (never admin/domain/approval/settings commands)!
        let c_resp = exec(&svc, &unbound_coord, &format!("uc-{idx}"), cmd, json!({}));
        if *cmd != "run.create" {
            assert!(
                !c_resp.ok && c_resp.error.as_ref().unwrap().code == ErrorCode::Unauthorized,
                "unbound coordinator MUST be rejected for '{cmd}', got {c_resp:?}"
            );
        }
        // Mobile principal may ONLY call its explicit 7-command subset!
        let m_resp = exec(&svc, &mob, &format!("m-{idx}"), cmd, json!({}));
        let mobile_allowed = matches!(
            *cmd,
            "events.since"
                | "run.list"
                | "task.list"
                | "question.answer"
                | "approval.decide"
                | "worker.stop"
                | "settings.get"
        );
        if !mobile_allowed {
            assert!(
                !m_resp.ok && m_resp.error.as_ref().unwrap().code == ErrorCode::Unauthorized,
                "mobile human MUST be rejected for '{cmd}', got {m_resp:?}"
            );
        }
    }

    // 2. Verify Desktop Human is blocked from worker-only primitives (`worker.done`, `question.ask`, `mail.*`).
    for worker_only in [
        "worker.done",
        "question.ask",
        "mail.send",
        "mail.check",
        "mail.ack",
    ] {
        let resp = exec(
            &svc,
            &h,
            &format!("h-block-{worker_only}"),
            worker_only,
            json!({}),
        );
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, ErrorCode::Unauthorized);
    }

    // 3. Create real run + task, claim active dispatch, verify bound Worker vs Coordinator scope!
    let run = exec(
        &svc,
        &unbound_coord,
        "c-run-create",
        "run.create",
        json!({
            "projectId": "demo-auth",
            "baseRef": "main",
            "objective": "Authority matrix check",
            "leadAgent": "Claude Code"
        }),
    );
    assert!(run.ok, "{run:?}");
    let run_id = run.result.unwrap()["runId"].as_str().unwrap().to_string();

    let t = exec(
        &svc,
        &h,
        "h-task-1",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Bound worker task",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(t.ok, "{t:?}");
    let task_id = t.result.unwrap()["taskId"].as_str().unwrap().to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();

    let worker = bound_principal(
        PrincipalRole::Worker,
        &run_id,
        &claim.dispatch_id,
        claim.epoch as u64,
    );
    // Worker can update its own progress, ask a question, check/send mail in its run.
    let prog = exec(
        &svc,
        &worker,
        "w-prog",
        "task.progress",
        json!({ "taskId": task_id, "note": "step 1" }),
    );
    assert!(prog.ok, "{prog:?}");
    let q = exec(
        &svc,
        &worker,
        "w-ask",
        "question.ask",
        json!({ "dispatchId": claim.dispatch_id, "body": "Proceed?" }),
    );
    assert!(q.ok, "{q:?}");
    let qid = q.result.unwrap()["questionId"]
        .as_str()
        .unwrap()
        .to_string();

    // Worker CANNOT approve plans, update settings, decide approvals, or answer questions!
    for forbidden in [
        "run.approve",
        "settings.update",
        "approval.decide",
        "question.answer",
        "budget.set",
    ] {
        let r = exec(
            &svc,
            &worker,
            &format!("w-deny-{forbidden}"),
            forbidden,
            json!({}),
        );
        assert!(!r.ok && r.error.unwrap().code == ErrorCode::Unauthorized);
    }

    // Human answers the question; park waiting input to release slot then re-claim resumed dispatch!
    let ans = exec(
        &svc,
        &h,
        "h-ans",
        "question.answer",
        json!({ "questionId": qid, "dispatchId": claim.dispatch_id, "revision": "1", "body": "Yes" }),
    );
    assert!(ans.ok, "{ans:?}");
    svc.commit(|s| s.on_provider_idle(&claim.dispatch_id, now_ms()))
        .unwrap();
    let resumed = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let worker2 = bound_principal(
        PrincipalRole::Worker,
        &run_id,
        &resumed.dispatch_id,
        resumed.epoch as u64,
    );
    let cur_rev: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id = ?1",
                    [&task_id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    let done = exec(
        &svc,
        &worker2,
        "w-done",
        "worker.done",
        json!({
            "taskId": task_id,
            "dispatchId": resumed.dispatch_id,
            "revision": cur_rev.to_string(),
            "outcome": WorkerOutcome::Succeeded,
            "evidenceRefs": ["proof:1"]
        }),
    );
    assert!(done.ok, "{done:?}");
}
