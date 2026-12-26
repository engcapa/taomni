use super::*;
fn bound_worker(run_id: &str, dispatch_id: &str, epoch: u64) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("worker:{dispatch_id}"),
        role: PrincipalRole::Worker,
        channel: "cli".into(),
        device_id: None,
        run_id: Some(run_id.into()),
        dispatch_id: Some(dispatch_id.into()),
        epoch: Some(epoch),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    }
}

fn create_task(
    svc: &OrchestrationService,
    h: &AuthenticatedPrincipal,
    req_id: &str,
    run_id: &str,
    title: &str,
    agent_id: &str,
) -> String {
    exec(
        svc,
        h,
        req_id,
        "task.create",
        json!({ "runId": run_id, "title": title, "agentId": agent_id }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string()
}

fn confirm_handoff(
    svc: &OrchestrationService,
    h: &AuthenticatedPrincipal,
    tag: &str,
    run_id: &str,
    src_tid: &str,
    dst_tid: &str,
) -> (String, String) {
    let prep = exec(
        svc,
        h,
        &format!("p-{tag}"),
        "handoff.prepare",
        json!({
            "sourceTaskId": src_tid,
            "sourceRevision": 1,
            "targetThread": dst_tid,
            "budgetBytes": 4096,
            "items": [{ "itemId": format!("ctx-{tag}"), "kind": "summary", "label": "internal", "content": format!("{tag} ctx"), "priority": 10 }]
        }),
    )
    .result
    .unwrap();
    let hid = prep["handoffId"].as_str().unwrap().to_string();
    let ph = prep["previewHash"].as_str().unwrap().to_string();
    let del = exec(
        svc,
        h,
        &format!("c-{tag}"),
        "handoff.confirm",
        json!({ "handoffId": hid, "targetThread": dst_tid, "previewHash": ph, "runId": run_id, "deliveryMode": "native" }),
    )
    .result
    .unwrap()["deliveryId"]
        .as_str()
        .unwrap()
        .to_string();
    (hid, del)
}

#[test]
fn r5_05_handoff_consumer_generation_wired_into_takeover_and_reconnect_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r5-05").unwrap();
    let h = human();
    let _ = exec(
        &svc,
        &h,
        "r505-slots",
        "settings.update",
        json!({ "maxConcurrentSlots": 6 }),
    );

    let run_id = exec(
        &svc,
        &h,
        "r505-run",
        "run.create",
        json!({ "projectId": "repo-r505", "baseRef": "main", "objective": "Handoff lifecycle", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let src_tid = create_task(&svc, &h, "r505-src", &run_id, "Source", "Claude Code");
    let dst_reconnect = create_task(
        &svc,
        &h,
        "r505-dst1",
        &run_id,
        "Reconnect recipient",
        "Codex",
    );
    let dst_takeover = create_task(
        &svc,
        &h,
        "r505-dst2",
        &run_id,
        "Takeover recipient",
        "Codex",
    );

    let mut claims = Vec::new();
    while let Some(c) = svc.commit(|s| s.claim_next(now_ms())).unwrap() {
        svc.commit(|s| s.mark_dispatch_active(&c.dispatch_id, now_ms()))
            .unwrap();
        claims.push(c);
    }
    let c_rec = claims
        .iter()
        .find(|c| c.task_id == dst_reconnect)
        .unwrap()
        .clone();
    let c_take = claims
        .iter()
        .find(|c| c.task_id == dst_takeover)
        .unwrap()
        .clone();

    // Part A: Reconnect lifecycle (`question.ask` -> `on_provider_idle` -> `question.answer` -> `claim_next` resume)
    let (hid1, del1) = confirm_handoff(&svc, &h, "r505-1", &run_id, &src_tid, &dst_reconnect);

    let w_rec_e1 = bound_worker(&run_id, &c_rec.dispatch_id, c_rec.epoch as u64);
    let chk1 = exec(
        &svc,
        &w_rec_e1,
        "r505-chk1",
        "mail.check",
        json!({ "mailboxId": dst_reconnect }),
    )
    .result
    .unwrap();
    assert_eq!(chk1["deliveries"][0]["consumerGeneration"], 1);
    assert_eq!(chk1["deliveries"][0]["redelivered"], false);

    let qid = exec(
        &svc,
        &w_rec_e1,
        "r505-q1",
        "question.ask",
        json!({ "dispatchId": c_rec.dispatch_id, "body": "Wait for human", "allowedResponders": ["human"] }),
    )
    .result
    .unwrap()["questionId"]
        .as_str()
        .unwrap()
        .to_string();
    svc.commit(|s| s.on_provider_idle(&c_rec.dispatch_id, now_ms()))
        .unwrap();
    assert!(
        exec(
            &svc,
            &h,
            "r505-ans1",
            "question.answer",
            json!({ "questionId": qid, "dispatchId": c_rec.dispatch_id, "revision": "1", "body": "Proceed" }),
        )
        .ok
    );
    let resumed = svc
        .commit(|s| s.claim_next(now_ms()))
        .unwrap()
        .expect("resumed dispatch must be claimed");
    assert!(resumed.resumed);

    // Old consumer principal (stale epoch 1) MUST be rejected!
    assert!(
        !exec(
            &svc,
            &w_rec_e1,
            "r505-stale-principal-mack",
            "mail.ack",
            json!({ "mailboxId": dst_reconnect, "deliveryId": del1, "consumerGeneration": 1 }),
        )
        .ok
    );

    // Even the active reconnected principal (epoch 2) attempting old consumerGeneration=1
    // MUST be rejected with StaleRevision because production `claim_next` bumped mailbox generation!
    let w_rec_e2 = bound_worker(&run_id, &resumed.dispatch_id, resumed.epoch as u64);
    let stale_mail_ack = exec(
        &svc,
        &w_rec_e2,
        "r505-stale-mack",
        "mail.ack",
        json!({ "mailboxId": dst_reconnect, "deliveryId": del1, "consumerGeneration": 1 }),
    );
    assert!(!stale_mail_ack.ok && stale_mail_ack.error.unwrap().code == ErrorCode::StaleRevision);

    // Reconnected consumer checks mail WITHOUT manual lease reset -> gets gen>=2, redelivered=true!
    let chk2 = exec(
        &svc,
        &w_rec_e2,
        "r505-chk2",
        "mail.check",
        json!({ "mailboxId": dst_reconnect }),
    )
    .result
    .unwrap();
    let dels2 = chk2["deliveries"].as_array().unwrap();
    assert_eq!(dels2.len(), 1);
    let new_gen = dels2[0]["consumerGeneration"].as_u64().unwrap();
    assert!(new_gen >= 2);
    assert_eq!(dels2[0]["redelivered"], true);

    assert!(
        exec(
            &svc,
            &w_rec_e2,
            "r505-mack2",
            "mail.ack",
            json!({ "mailboxId": dst_reconnect, "deliveryId": del1, "consumerGeneration": new_gen }),
        )
        .ok
    );
    let hack1 = exec(
        &svc,
        &w_rec_e2,
        "r505-hack1",
        "handoff.ack",
        json!({ "handoffId": hid1, "recipientThread": dst_reconnect, "deliveryId": del1, "consumerGeneration": new_gen }),
    );
    assert!(hack1.ok, "{hack1:?}");
    assert_eq!(hack1.result.unwrap()["deliveryState"], "injected");
    let empty_chk = exec(
        &svc,
        &w_rec_e2,
        "r505-chk3",
        "mail.check",
        json!({ "mailboxId": dst_reconnect }),
    )
    .result
    .unwrap();
    assert_eq!(empty_chk["deliveries"].as_array().unwrap().len(), 0);
    let total_rec_dels: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT COUNT(*) FROM deliveries WHERE mailbox_id = ?1",
                    [&dst_reconnect],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(total_rec_dels, 1);

    // Part B: Takeover lifecycle (attempt 1 fails -> worker.retry -> attempt 2 takes over & bumps gen;
    // AND worker.abandon immediately bumps mailbox generation!)
    let (hid2, del2) = confirm_handoff(&svc, &h, "r505-2", &run_id, &src_tid, &dst_takeover);

    let w_take_1 = bound_worker(&run_id, &c_take.dispatch_id, c_take.epoch as u64);
    let tc1 = exec(
        &svc,
        &w_take_1,
        "r505-tchk1",
        "mail.check",
        json!({ "mailboxId": dst_takeover }),
    )
    .result
    .unwrap();
    assert_eq!(tc1["deliveries"][0]["consumerGeneration"], 1);

    let rev_take: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id = ?1",
                    [&dst_takeover],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert!(
        exec(
            &svc,
            &w_take_1,
            "r505-take1-fail",
            "worker.done",
            json!({ "taskId": dst_takeover, "dispatchId": c_take.dispatch_id, "revision": rev_take.to_string(), "outcome": "failed", "evidenceRefs": ["fail1"] }),
        )
        .ok
    );
    svc.commit(|s| s.confirm_stop(&c_take.dispatch_id, now_ms()))
        .unwrap();
    assert!(
        exec(
            &svc,
            &h,
            "r505-retry-take",
            "worker.retry",
            json!({ "taskId": dst_takeover })
        )
        .ok
    );
    let c_take_2 = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    assert_eq!(c_take_2.attempt_seq, 2);
    svc.commit(|s| s.mark_dispatch_active(&c_take_2.dispatch_id, now_ms()))
        .unwrap();
    let w_take_2 = bound_worker(&run_id, &c_take_2.dispatch_id, c_take_2.epoch as u64);

    let stale_take_ack = exec(
        &svc,
        &w_take_2,
        "r505-stale-take",
        "mail.ack",
        json!({ "mailboxId": dst_takeover, "deliveryId": del2, "consumerGeneration": 1 }),
    );
    assert!(!stale_take_ack.ok && stale_take_ack.error.unwrap().code == ErrorCode::StaleRevision);

    let tc2 = exec(
        &svc,
        &w_take_2,
        "r505-tchk2",
        "mail.check",
        json!({ "mailboxId": dst_takeover }),
    )
    .result
    .unwrap();
    let take_gen = tc2["deliveries"][0]["consumerGeneration"].as_u64().unwrap();
    assert!(take_gen >= 2 && tc2["deliveries"][0]["redelivered"] == true);
    assert!(
        exec(
            &svc,
            &w_take_2,
            "r505-tmack2",
            "mail.ack",
            json!({ "mailboxId": dst_takeover, "deliveryId": del2, "consumerGeneration": take_gen }),
        )
        .ok
    );
    let hack2 = exec(
        &svc,
        &w_take_2,
        "r505-thack2",
        "handoff.ack",
        json!({ "handoffId": hid2, "recipientThread": dst_takeover, "deliveryId": del2, "consumerGeneration": take_gen }),
    );
    assert!(hack2.ok && hack2.result.unwrap()["deliveryState"] == "injected");

    assert!(
        exec(
            &svc,
            &h,
            "r505-abandon-2",
            "worker.abandon",
            json!({ "dispatchId": c_take_2.dispatch_id })
        )
        .ok
    );
    let gen_after_abandon: i64 = svc
        .with_store(|s| {
            s.conn
                .query_row(
                    "SELECT consumer_generation FROM mailboxes WHERE id = ?1",
                    [&dst_takeover],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
        })
        .unwrap();
    assert_eq!(gen_after_abandon as u64, take_gen + 1);
}
