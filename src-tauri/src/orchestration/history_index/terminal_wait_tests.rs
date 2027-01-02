//! Store-contract fixtures, with no provider or operating-system exit claim.
//! The legacy fixture replays the exact pre-correction terminal writer SQL
//! after a real accepted report, retaining only the historical wait residue.
use super::*;
use crate::orchestration::{
    approval::{ApprovalDecisionInput, OperationPlan},
    contract::{
        AnswerQuestionParams, AskQuestionParams, AuthenticatedPrincipal, WorkerDoneParams,
        WorkerOutcome,
    },
    scheduler::ClaimedDispatch,
};

fn claim(s: &mut OrchestrationStore) -> ClaimedDispatch {
    let id = run(s, "desktop-human", "terminal wait evidence");
    task(s, &id, "read only");
    let c = s.claim_next(102).unwrap().unwrap();
    assert_eq!(c.run_id, id);
    s.mark_dispatch_active(&c.dispatch_id, 104).unwrap();
    c
}

fn ask(s: &mut OrchestrationStore, c: &ClaimedDispatch) -> String {
    s.ask_question(
        &AskQuestionParams {
            dispatch_id: c.dispatch_id.clone(),
            question_id: None,
            body: "fixture question".into(),
            allowed_responders: vec!["human".into()],
            deadline_ms: None,
        },
        106,
    )
    .unwrap()
    .0
}

fn approval(
    s: &mut OrchestrationStore,
    c: &ClaimedDispatch,
    decision: Option<&str>,
    consume: bool,
) -> String {
    let (id, hash, _) = s
        .create_approval(
            &OperationPlan {
                run_id: c.run_id.clone(),
                task_id: c.task_id.clone(),
                dispatch_id: c.dispatch_id.clone(),
                target_id: "fixture".into(),
                command: "worktree.read".into(),
                canonical_args: json!({"path":"fixture"}),
                person_only: true,
                owner_label: "main".into(),
                preview: json!({"summary":"read fixture"}),
                expires_at_ms: Some(5000),
            },
            106,
        )
        .unwrap();
    if let Some(decision) = decision {
        s.decide_approval(
            &AuthenticatedPrincipal::desktop_human("main", 107),
            &ApprovalDecisionInput {
                approval_id: id.clone(),
                expected_revision: 1,
                expected_owner_label: "main".into(),
                preview_hash: hash,
                decision: decision.into(),
                reason: None,
            },
            107,
        )
        .unwrap();
    }
    if consume {
        s.consume_approval(&id, 108).unwrap();
    }
    id
}

fn report(s: &mut OrchestrationStore, c: &ClaimedDispatch, outcome: WorkerOutcome) {
    let revision: i64 = s
        .conn
        .query_row(
            "SELECT revision FROM tasks WHERE id=?1",
            [&c.task_id],
            |row| row.get(0),
        )
        .unwrap();
    s.worker_done(
        &WorkerDoneParams {
            task_id: c.task_id.clone(),
            dispatch_id: c.dispatch_id.clone(),
            revision: revision.to_string(),
            outcome,
            evidence_refs: vec![],
        },
        109,
    )
    .unwrap();
}

fn record(s: &OrchestrationStore, sql: &str, id: &str) -> Value {
    let raw: String = s.conn.query_row(sql, [id], |row| row.get(0)).unwrap();
    serde_json::from_str(&raw).unwrap()
}

fn question(s: &OrchestrationStore, id: &str) -> Value {
    record(
        s,
        "SELECT json_array(status,revision,answer_message_id,answer_body,updated_at)
         FROM questions WHERE id=?1",
        id,
    )
}

fn decision(s: &OrchestrationStore, id: &str) -> Value {
    record(
        s,
        "SELECT json_array(state,version,decision,principal_ref,consumed_at,preview_hash,request_binding)
         FROM approvals WHERE id=?1",
        id,
    )
}

fn snapshot(s: &OrchestrationStore, c: &ClaimedDispatch) -> Value {
    record(
        s,
        "SELECT json_array(r.state,r.settled_at,t.state,t.active_dispatch_id,d.state,d.slot_held,d.settled_at,
             (SELECT COUNT(*) FROM history_indexes WHERE run_id=r.id),
             (SELECT COUNT(*) FROM events WHERE run_id=r.id AND event_type IN ('run.archived','run.settled')),
             (SELECT COUNT(*) FROM audit_log WHERE decision='archived'))
         FROM runs r JOIN tasks t ON t.run_id=r.id JOIN dispatches d ON d.task_id=t.id WHERE d.id=?1",
        &c.dispatch_id,
    )
}

fn legacy_terminal_receipt(s: &mut OrchestrationStore, c: &ClaimedDispatch) {
    report(s, c, WorkerOutcome::Succeeded);
    // Reproduce the pre-correction confirmed-success transaction. There
    // are no descendants, effects, resume rows or configured budgets.
    // No later mutation reopens or fabricates an already closed wait.
    s.atomic(|s| {
        s.conn
            .execute(
                "UPDATE dispatches SET state = 'settled', slot_held = 0, settled_at = ?2 WHERE id = ?1",
                params![c.dispatch_id, 110],
            )
            .unwrap();
        s.conn
            .execute(
                "DELETE FROM resume_queue WHERE dispatch_id = ?1",
                [&c.dispatch_id],
            )
            .unwrap();
        s.conn
            .execute(
                "UPDATE tasks SET state = ?2, active_dispatch_id = NULL, revision = revision + 1, updated_at = ?3
                 WHERE id = ?1 AND active_dispatch_id = ?4",
                params![c.task_id, "completed", 110, c.dispatch_id],
            )
            .unwrap();
        s.append_event(
            Some(&c.run_id),
            &c.dispatch_id,
            2,
            "dispatch.settled",
            &json!({"dispatchId":c.dispatch_id,"taskId":c.task_id,
                "taskState":"completed","promotedTasks":[]}),
            110,
        )
        .unwrap();
        Ok(())
    })
    .unwrap();
}

#[test]
fn r3111_confirmed_report_cancels_open_question_and_expires_open_approval() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    let q = ask(&mut s, &c);
    let a = approval(&mut s, &c, None, false);
    let original_a = decision(&s, &a);
    begin(&mut s, &c.run_id, "objective");
    report(&mut s, &c, WorkerOutcome::Succeeded);
    // Report alone is not confirmation and must not rewrite waits.
    assert_eq!(question(&s, &q), json!(["open", 1, null, null, 106]));
    assert_eq!(decision(&s, &a), original_a);
    s.confirm_stop(&c.dispatch_id, 110).unwrap();
    assert_eq!(question(&s, &q), json!(["cancelled", 1, null, null, 110]));
    let mut expired = original_a;
    expired[0] = json!("expired");
    expired[1] = json!(2);
    assert_eq!(decision(&s, &a), expired);
    assert!(s.settle_terminal_run(&c.run_id, 111).unwrap().is_some());
    s.archive_run(&c.run_id, 120).unwrap();
    assert_eq!(
        snapshot(&s, &c),
        json!([
            "archived",
            111,
            "completed",
            null,
            "settled",
            0,
            110,
            0,
            2,
            1
        ])
    );
}

#[test]
fn r3112_confirmed_stop_preserves_answered_consumed_and_denied_original_history() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    let q = ask(&mut s, &c);
    s.answer_question(
        "human",
        &AnswerQuestionParams {
            dispatch_id: c.dispatch_id.clone(),
            question_id: q.clone(),
            revision: "1".into(),
            body: "fixture answer".into(),
        },
        107,
    )
    .unwrap();
    let answered = question(&s, &q);
    assert_eq!(answered[0], "answered");
    let wake = |s: &OrchestrationStore| {
        record(
            s,
            "SELECT json_array(id,wake_generation,status,created_at)
             FROM question_wakes WHERE question_id=?1",
            &q,
        )
    };
    let original_wake = wake(&s);
    assert_eq!(original_wake[2], "pending_idle");
    let unused = approval(&mut s, &c, Some("allow"), false);
    let mut expired = decision(&s, &unused);
    expired[0] = json!("expired");
    expired[1] = json!(3);
    let consumed = approval(&mut s, &c, Some("allow"), true);
    let denied = approval(&mut s, &c, Some("deny"), false);
    let before_consumed = decision(&s, &consumed);
    let before_denied = decision(&s, &denied);
    report(&mut s, &c, WorkerOutcome::Failed);
    s.confirm_stop(&c.dispatch_id, 110).unwrap();
    assert_eq!(question(&s, &q), answered);
    assert_eq!(wake(&s), original_wake); // not a delivery receipt
    assert_eq!(decision(&s, &unused), expired);
    assert_eq!(decision(&s, &consumed), before_consumed);
    assert_eq!(decision(&s, &denied), before_denied);

    // Confirmed abnormal store-boundary fixture. Replay the same original
    // live-epoch check and SQL as supervisor_terminal after an internally
    // supplied successful stop, calling the real shared closure. This is
    // not a provider/OS callback or exit-proving Native test.
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    let q = ask(&mut s, &c);
    let a = approval(&mut s, &c, Some("allow"), false);
    let mut expired = decision(&s, &a);
    expired[0] = json!("expired");
    expired[1] = json!(3);
    s.conn.execute(
        "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
         VALUES('fixture-session',?1,'Codex','fixture','fixture','fixture','fixture',104)",
        [&c.dispatch_id],
    ).unwrap();
    s.atomic(|s| {
        assert_eq!(s.stopped_actor_state(&c.dispatch_id, Some(c.epoch))?, "active");
        s.conn.execute(
            "UPDATE sessions SET liveness='exited_reclaimed', foreground_state=?2, updated_at=?3
             WHERE dispatch_id=?1",
            params![c.dispatch_id, "failed", 110],
        ).unwrap();
        s.close_terminal_waits(&c.dispatch_id, 110)?;
        s.conn.execute(
            "UPDATE dispatches SET state='settled', outcome=?2, slot_held=0, settled_at=?3
             WHERE id=?1 AND state IN ('starting', 'active', 'stopping')",
            params![c.dispatch_id, "failed", 110],
        ).unwrap();
        s.conn.execute(
            "UPDATE tasks SET state = ?2, active_dispatch_id = NULL, failure_reason = ?3,
             revision = revision + 1, updated_at = ?4
             WHERE id = ?1 AND active_dispatch_id=?5 AND state IN ('running', 'waiting_input')",
            params![c.task_id, "failed", "fixture_terminal", 110, c.dispatch_id],
        ).unwrap();
        crate::orchestration::grant_lineage::revoke_dispatch_lineage(s, &c.dispatch_id, 110)?;
        s.settle_dispatch_budgets(&c.dispatch_id, "settled", 110)?;
        s.append_event(
            Some(&c.run_id), &c.dispatch_id, 1, "dispatch.failed",
            &json!({"dispatchId":c.dispatch_id,"taskId":c.task_id,
                "outcome":"failed","stopReason":"fixture_terminal","failureReason":"fixture_terminal",
                "confirmedExited":true,"fullyPreserved":true}), 110,
        ).unwrap();
        Ok(())
    }).unwrap();
    assert_eq!(question(&s, &q), json!(["cancelled", 1, null, null, 110]));
    assert_eq!(decision(&s, &a), expired);
    assert!(!s.has_unresolved_waits(&c.run_id).unwrap());
    s.archive_run(&c.run_id, 120).unwrap();
}

#[test]
fn r3113_old_terminal_unresolved_question_preserves_index_and_refuses_run_settlement() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    let q = ask(&mut s, &c);
    let handle = binding(&begin(&mut s, &c.run_id, "objective"));
    legacy_terminal_receipt(&mut s, &c);
    let before = snapshot(&s, &c);
    let seq = s.watermark_seq().unwrap();
    assert_eq!(question(&s, &q)[0], "open");
    // Both guards hold inside the writer, including a caught archive denial
    // whose enclosing transaction is then deliberately committed.
    s.atomic(|s| {
        assert!(s.settle_terminal_run(&c.run_id, 111).unwrap().is_none());
        assert_eq!(
            s.archive_run(&c.run_id, 120).unwrap_err().code,
            ErrorCode::RunBusy
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(snapshot(&s, &c), before);
    assert_eq!(s.watermark_seq().unwrap(), seq);
    assert_eq!(question(&s, &q), json!(["open", 1, null, null, 106]));
    assert_eq!(
        search(&mut s, &c.run_id, &[handle], "terminal").unwrap()[0]["entities"],
        json!([c.run_id])
    );
}

#[test]
fn r3114_old_terminal_open_or_allowed_unconsumed_approval_preserves_original_review() {
    for decision_kind in [None, Some("allow")] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let c = claim(&mut s);
        let a = approval(&mut s, &c, decision_kind, false);
        begin(&mut s, &c.run_id, "objective");
        legacy_terminal_receipt(&mut s, &c);
        let before = snapshot(&s, &c);
        let approval_before = decision(&s, &a);
        let seq = s.watermark_seq().unwrap();
        assert!(s.settle_terminal_run(&c.run_id, 111).unwrap().is_none());
        assert_eq!(
            s.archive_run(&c.run_id, 120).unwrap_err().code,
            ErrorCode::RunBusy
        );
        assert_eq!(snapshot(&s, &c), before);
        assert_eq!(decision(&s, &a), approval_before);
        assert_eq!(s.watermark_seq().unwrap(), seq);
        assert!(s.consume_approval(&a, 121).is_err());
    }
}

#[test]
fn r3115_confirmed_stop_and_run_guards_are_scoped_and_rollback_safe() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    let q = ask(&mut s, &c);
    let a = approval(&mut s, &c, Some("allow"), false);
    let other = claim(&mut s);
    let other_q = ask(&mut s, &other);
    let other_a = approval(&mut s, &other, None, false);
    let other_q_before = question(&s, &other_q);
    let other_a_before = decision(&s, &other_a);
    let other_before = snapshot(&s, &other);
    begin(&mut s, &c.run_id, "objective");
    report(&mut s, &c, WorkerOutcome::Succeeded);
    let before = snapshot(&s, &c);
    let original_q = question(&s, &q);
    let original_a = decision(&s, &a);
    let seq = s.watermark_seq().unwrap();
    // Inject only a transaction failure after the real terminal writer;
    // neither closure nor terminal event/state can survive its rollback.
    let denied: Result<()> = s.atomic(|s| {
        s.confirm_stop(&c.dispatch_id, 110)?;
        Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "fixture rollback",
        ))
    });
    assert!(denied.is_err());
    assert_eq!(snapshot(&s, &c), before);
    assert_eq!(question(&s, &q), original_q);
    assert_eq!(decision(&s, &a), original_a);
    assert_eq!(s.watermark_seq().unwrap(), seq);
    s.confirm_stop(&c.dispatch_id, 110).unwrap();
    assert!(s.settle_terminal_run(&c.run_id, 111).unwrap().is_some());
    s.archive_run(&c.run_id, 120).unwrap();
    // Last element is the global archive audit count, which correctly
    // increases for c; all run-scoped fields of the unrelated attempt stay.
    assert_eq!(
        snapshot(&s, &other).as_array().unwrap()[..9],
        other_before.as_array().unwrap()[..9]
    );
    assert_eq!(question(&s, &other_q), other_q_before);
    assert_eq!(decision(&s, &other_a), other_a_before);
}
