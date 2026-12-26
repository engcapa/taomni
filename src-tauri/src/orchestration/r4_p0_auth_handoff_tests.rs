//! Round 4 P0 regression tests for R4-03 & R4-04 (split from `r4_p0_tests.rs` to stay <= 800 lines):
//! - R4-03: Transactional cross-Run & cross-subtree Coordinator control rejection + Core-owned parent/role
//! - R4-04: Handoff recipient delivery proof (real recipient principal, Run, target thread, deliveryId, consumerGeneration, consumed delivery)

use super::approval::OperationPlan;
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use serde_json::{Value, json};

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn bound(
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

/// R4-03: Dual-Run cross-control & delegation privilege-escalation negative tests.
/// Coordinator in Run A MUST NOT stop, abandon, answer questions, resolve gates, or create root/privileged
/// tasks in Run B or outside its own subtree; after rejections, Run B's state is completely unchanged!
#[test]
fn r4_03_cross_run_coordinator_control_and_privileged_root_creation_denied() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-03").unwrap();
    let h = human();

    // Create Run A with Coordinator task A_coord (scope: ["worktree:read"])
    let run_a = exec(
        &svc,
        &h,
        "r403-run-a",
        "run.create",
        json!({ "projectId": "repo-a", "baseRef": "main", "objective": "Run A", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_a_coord = exec(
        &svc,
        &h,
        "r403-a-coord",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Coord A",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator" },
            "requestedScope": ["worktree:read","delegate.task"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    // Create Run B with root task B_root, child B_child, open question, open gate, open approval
    let run_b = exec(
        &svc,
        &h,
        "r403-run-b",
        "run.create",
        json!({ "projectId": "repo-b", "baseRef": "main", "objective": "Run B", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_b_root = exec(
        &svc,
        &h,
        "r403-b-root",
        "task.create",
        json!({
            "runId": run_b,
            "title": "Root B",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator" },
            "requestedScope": ["worktree:read", "worktree:write"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_b_child = exec(
        &svc,
        &h,
        "r403-b-child",
        "task.create",
        json!({
            "runId": run_b,
            "parentTaskId": task_b_root,
            "title": "Child B",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    // Claim Coord A and Child B (and Root B)
    let _ = exec(
        &svc,
        &h,
        "r403-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 5 }),
    );
    let c1 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c3 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    for c in [&c1, &c2, &c3] {
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
    }
    let claim_a = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == task_a_coord)
        .unwrap();
    let claim_b_child = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == task_b_child)
        .unwrap();

    // Open question, gate, and approval on Run B
    let b_worker = bound(
        PrincipalRole::Worker,
        &run_b,
        &claim_b_child.dispatch_id,
        claim_b_child.epoch as u64,
    );
    let q_b = exec(
        &svc,
        &b_worker,
        "r403-b-ask",
        "question.ask",
        json!({
            "dispatchId": claim_b_child.dispatch_id,
            "body": "Need input in Run B",
            "allowedResponders": ["coordinator", "human"]
        }),
    )
    .result
    .unwrap()["questionId"]
        .as_str()
        .unwrap()
        .to_string();
    let (gate_b, _) = svc
        .commit(|s| s.create_gate(&run_b, &task_b_child, None, now_ms()))
        .unwrap();
    let (appr_b, _, _) = svc
        .commit(|s| {
            s.create_approval(
                &OperationPlan {
                    run_id: run_b.clone(),
                    task_id: task_b_child.clone(),
                    dispatch_id: claim_b_child.dispatch_id.clone(),
                    target_id: "file.txt".into(),
                    command: "worktree.write".into(),
                    canonical_args: json!({}),
                    person_only: false,
                    owner_label: "main".into(),
                    preview: json!({ "summary": "Write B" }),
                    expires_at_ms: Some(now_ms() + 300_000),
                },
                now_ms(),
            )
        })
        .unwrap();

    let coord_a = bound(
        PrincipalRole::Coordinator,
        &run_a,
        &claim_a.dispatch_id,
        claim_a.epoch as u64,
    );

    // 1. Cross-Run attacks from Coordinator A against Run B MUST ALL FAIL!
    let stop_b = exec(
        &svc,
        &coord_a,
        "atk-stop-b",
        "worker.stop",
        json!({ "taskId": task_b_root }),
    );
    assert!(
        !stop_b.ok,
        "R4-03: Coord A MUST NOT stop Run B task: {stop_b:?}"
    );

    let abandon_b = exec(
        &svc,
        &coord_a,
        "atk-abandon-b",
        "worker.abandon",
        json!({ "dispatchId": claim_b_child.dispatch_id }),
    );
    assert!(
        !abandon_b.ok,
        "R4-03: Coord A MUST NOT abandon Run B dispatch: {abandon_b:?}"
    );

    let answer_b = exec(
        &svc,
        &coord_a,
        "atk-answer-b",
        "question.answer",
        json!({ "questionId": q_b, "dispatchId": claim_b_child.dispatch_id, "revision": "1", "body": "Hijacked" }),
    );
    assert!(
        !answer_b.ok,
        "R4-03: Coord A MUST NOT answer Run B question: {answer_b:?}"
    );

    let gate_res_b = exec(
        &svc,
        &coord_a,
        "atk-gate-b",
        "gate.resolve",
        json!({ "gateId": gate_b, "revision": "1", "decision": "allow" }),
    );
    assert!(
        !gate_res_b.ok,
        "R4-03: Coord A MUST NOT resolve Run B gate: {gate_res_b:?}"
    );

    // 2. Privilege escalation via `task.create` with `parentTaskId: null` and elevated scope or coordinator role MUST FAIL!
    let escalate_scope = exec(
        &svc,
        &coord_a,
        "atk-escalate-scope",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Escalated root",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read", "worktree:write"]
        }),
    );
    assert!(
        !escalate_scope.ok && escalate_scope.error.as_ref().unwrap().code == ErrorCode::ScopeDenied,
        "R4-03: Coord A (only worktree:read) MUST NOT bypass parent subset check via parentTaskId=null: {escalate_scope:?}"
    );

    let priv_root = exec(
        &svc,
        &coord_a,
        "atk-priv-root",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Self-minted coordinator",
            "agentId": "Claude Code",
            "spec": { "role": "coordinator" },
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(
        !priv_root.ok && priv_root.error.as_ref().unwrap().code == ErrorCode::ScopeDenied,
        "R4-03: Coordinator MUST NOT mint a privileged coordinator root task: {priv_root:?}"
    );

    // Legitimate delegation within Coord A's scope succeeds AND Core automatically binds parent_task_id = task_a_coord & role = 'worker'!
    let ok_child = exec(
        &svc,
        &coord_a,
        "ok-child-a",
        "task.create",
        json!({
            "runId": run_a,
            "title": "Legit child A",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read"]
        }),
    );
    assert!(ok_child.ok, "{ok_child:?}");
    let ok_child_id = ok_child.result.unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let (parent_id, role): (Option<String>, String) = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT parent_task_id, role FROM tasks WHERE id = ?1",
                    [&ok_child_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(parent_id.as_deref(), Some(task_a_coord.as_str()));
    assert_eq!(role, "worker");

    // 3. Assert Run B tasks, subtree, dispatch, gate, question, and approval are ALL completely unchanged!
    svc.with_store(|s| {
        let b_root_state: String = s
            .conn
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                [&task_b_root],
                |r| r.get(0),
            )
            .unwrap();
        let b_child_state: String = s
            .conn
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                [&task_b_child],
                |r| r.get(0),
            )
            .unwrap();
        let b_disp_state: String = s
            .conn
            .query_row(
                "SELECT state FROM dispatches WHERE id = ?1",
                [&claim_b_child.dispatch_id],
                |r| r.get(0),
            )
            .unwrap();
        let q_status: String = s
            .conn
            .query_row("SELECT status FROM questions WHERE id = ?1", [&q_b], |r| {
                r.get(0)
            })
            .unwrap();
        let g_state: String = s
            .conn
            .query_row("SELECT state FROM gates WHERE id = ?1", [&gate_b], |r| {
                r.get(0)
            })
            .unwrap();
        let a_state: String = s
            .conn
            .query_row(
                "SELECT state FROM approvals WHERE id = ?1",
                [&appr_b],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(b_root_state, "running");
        assert_eq!(b_child_state, "waiting_input");
        assert_eq!(b_disp_state, "active");
        assert_eq!(q_status, "open");
        assert_eq!(g_state, "open");
        assert_eq!(a_state, "open");
        Ok(())
    })
    .unwrap();
}

/// R4-04: Handoff ack MUST prove the REAL recipient session in the target Run consumed & acked the
/// exact mailbox delivery at the current consumerGeneration. Source task, Desktop Human, other Worker,
/// stale consumerGeneration, and unconsumed delivery MUST all be rejected; reconnect delivers once.
#[test]
fn r4_04_handoff_ack_requires_real_recipient_consumption_delivery_id_and_generation() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r4-04").unwrap();
    let h = human();
    let _ = exec(
        &svc,
        &h,
        "r404-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 5 }),
    );

    let run_id = exec(
        &svc,
        &h,
        "r404-run",
        "run.create",
        json!({ "projectId": "repo-h", "baseRef": "main", "objective": "Handoff proof", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();

    let src_task = exec(
        &svc,
        &h,
        "r404-src",
        "task.create",
        json!({ "runId": run_id, "title": "Source task", "agentId": "Claude Code", "requestedScope": ["worktree:read"] }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let dst_task = exec(
        &svc,
        &h,
        "r404-dst",
        "task.create",
        json!({ "runId": run_id, "title": "Target task", "agentId": "Codex", "requestedScope": ["worktree:read"] }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let other_task = exec(
        &svc,
        &h,
        "r404-other",
        "task.create",
        json!({ "runId": run_id, "title": "Bystander worker", "agentId": "Codex", "requestedScope": ["worktree:read"] }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();

    let c1 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    let c3 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    for c in [&c1, &c2, &c3] {
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
    }
    let src_c = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == src_task)
        .unwrap();
    let dst_c = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == dst_task)
        .unwrap();
    let oth_c = [&c1, &c2, &c3]
        .into_iter()
        .find(|c| c.task_id == other_task)
        .unwrap();

    let src_w = bound(
        PrincipalRole::Worker,
        &run_id,
        &src_c.dispatch_id,
        src_c.epoch as u64,
    );
    let dst_w = bound(
        PrincipalRole::Worker,
        &run_id,
        &dst_c.dispatch_id,
        dst_c.epoch as u64,
    );
    let oth_w = bound(
        PrincipalRole::Worker,
        &run_id,
        &oth_c.dispatch_id,
        oth_c.epoch as u64,
    );

    // Prepare & confirm handoff targeting `dst_task`
    let prep = exec(
        &svc,
        &h,
        "r404-prep",
        "handoff.prepare",
        json!({
            "sourceTaskId": src_task,
            "sourceRevision": 1,
            "targetThread": dst_task,
            "budgetBytes": 4096,
            "items": [{ "itemId": "diag-1", "kind": "summary", "label": "internal", "content": "sanitized findings", "priority": 10 }]
        }),
    );
    assert!(prep.ok, "{prep:?}");
    let pv = prep.result.unwrap();
    let hid = pv["handoffId"].as_str().unwrap().to_string();
    let phash = pv["previewHash"].as_str().unwrap().to_string();

    let conf = exec(
        &svc,
        &h,
        "r404-conf",
        "handoff.confirm",
        json!({
            "handoffId": hid,
            "targetThread": dst_task,
            "previewHash": phash,
            "runId": run_id,
            "deliveryMode": "native"
        }),
    );
    assert!(conf.ok, "{conf:?}");
    let conf_val = conf.result.unwrap();
    assert_eq!(conf_val["deliveryState"], json!("pending"));
    let delivery_id = conf_val["deliveryId"]
        .as_str()
        .expect("R4-04: handoff.confirm must return bound deliveryId")
        .to_string();

    // Disconnect/reconnect retry of confirm MUST NOT re-deliver (`EffectUnknown`)!
    let conf_again = exec(
        &svc,
        &h,
        "r404-conf-retry-after-reconnect",
        "handoff.confirm",
        json!({
            "handoffId": hid,
            "targetThread": dst_task,
            "previewHash": phash,
            "runId": run_id,
            "deliveryMode": "native"
        }),
    );
    assert!(!conf_again.ok && conf_again.error.unwrap().code == ErrorCode::EffectUnknown);

    // 1. Desktop Human (from source UI) MUST NOT ack recipient delivery!
    let human_ack = exec(
        &svc,
        &h,
        "r404-ack-human",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(
        !human_ack.ok,
        "R4-04: Desktop Human MUST NOT forge recipient handoff.ack!"
    );

    // 2. Source worker MUST NOT ack its own handoff!
    let src_ack = exec(
        &svc,
        &src_w,
        "r404-ack-src",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(!src_ack.ok, "R4-04: Source worker MUST NOT ack handoff!");

    // 3. Other bystander worker MUST NOT ack!
    let oth_ack = exec(
        &svc,
        &oth_w,
        "r404-ack-oth",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(!oth_ack.ok, "R4-04: Unrelated worker MUST NOT ack handoff!");

    // 4. Target worker BEFORE consuming & acking mailbox delivery MUST FAIL!
    let unconsumed_ack = exec(
        &svc,
        &dst_w,
        "r404-ack-unconsumed",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(
        !unconsumed_ack.ok,
        "R4-04: Unconsumed mailbox delivery MUST NOT transition handoff to injected!"
    );

    // 5. Target checks & acks mail at gen=1, then mailbox generation bumps to 2 -> stale gen=1 ack MUST FAIL!
    let checked = exec(
        &svc,
        &dst_w,
        "r404-check-1",
        "mail.check",
        json!({ "mailboxId": dst_task }),
    );
    assert!(checked.ok, "{checked:?}");
    let deliveries = checked.result.unwrap()["deliveries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(deliveries.len(), 1);
    assert_eq!(
        deliveries[0]["deliveryId"].as_str(),
        Some(delivery_id.as_str())
    );

    // Bump consumer generation (simulating reconnect/takeover)
    let new_gen = svc
        .commit(|s| s.bump_mailbox_generation(&dst_task))
        .unwrap();
    assert_eq!(new_gen, 2);

    let stale_ack = exec(
        &svc,
        &dst_w,
        "r404-ack-stale-gen",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 1 }),
    );
    assert!(
        !stale_ack.ok,
        "R4-04: Stale consumerGeneration MUST NOT transition handoff to injected!"
    );

    // 6. After lease expires / reconnect, target re-checks under gen=2, acks delivery under gen=2, then handoff.ack succeeds!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE deliveries SET lease_until = 0 WHERE id = ?1",
                [&delivery_id],
            )
            .map_err(|e| super::scheduler::store_err("expire lease", e))?;
        Ok(())
    })
    .unwrap();
    let checked2 = exec(
        &svc,
        &dst_w,
        "r404-check-2",
        "mail.check",
        json!({ "mailboxId": dst_task }),
    );
    assert!(checked2.ok, "{checked2:?}");
    let del2 = checked2.result.unwrap()["deliveries"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(del2.len(), 1);
    assert_eq!(del2[0]["consumerGeneration"].as_u64(), Some(2));
    assert_eq!(del2[0]["redelivered"], json!(true));

    let mail_ack = exec(
        &svc,
        &dst_w,
        "r404-mail-ack-2",
        "mail.ack",
        json!({ "mailboxId": dst_task, "deliveryId": delivery_id, "consumerGeneration": 2 }),
    );
    assert!(mail_ack.ok, "{mail_ack:?}");

    // Even if the process disappears before handoff.ack, no pending delivery is stranded.
    svc.with_store(|s| {
        let proof: (String, i64) = s
            .conn
            .query_row(
                "SELECT delivery_state,acked_consumer_generation FROM handoffs WHERE id=?1",
                [&hid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(proof, ("injected".into(), 2));
        Ok(())
    })
    .unwrap();
    let final_ack = exec(
        &svc,
        &dst_w,
        "r404-ack-ok",
        "handoff.ack",
        json!({ "handoffId": hid, "recipientThread": dst_task, "deliveryId": delivery_id, "consumerGeneration": 2 }),
    );
    assert!(
        final_ack.ok,
        "R4-04: Verified target recipient ack should succeed: {final_ack:?}"
    );
    assert_eq!(
        final_ack.result.unwrap()["deliveryState"],
        json!("injected")
    );

    // Verify mailbox has ONLY 1 delivery total (delivered once across reconnect)
    let total_deliveries: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT COUNT(*) FROM deliveries WHERE mailbox_id = ?1",
                    [&dst_task],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(total_deliveries, 1);
}
