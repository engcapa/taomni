//! Legal P0 lifecycle from a real disposable Core store. Positive exit
//! receipts here are internal store-contract fixtures, not OS proof.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof,
    adapters::LivenessState,
    contract::{AskQuestionParams, ErrorCode, WorkerDoneParams, WorkerOutcome},
    effects::EffectIntent,
    scheduler::ClaimedDispatch,
};

fn claim(s: &mut OrchestrationStore) -> ClaimedDispatch {
    let id = run(s, "desktop-human", "orphan review evidence");
    task(s, &id, "read only");
    let claim = s.claim_next(102).unwrap().unwrap();
    assert_eq!(claim.run_id, id);
    s.mark_dispatch_active(&claim.dispatch_id, 104).unwrap();
    claim
}

fn fence(s: &mut OrchestrationStore, c: &ClaimedDispatch) {
    s.abandon_dispatch(&c.dispatch_id, 110).unwrap();
}

fn confirm_exit(s: &mut OrchestrationStore, c: &ClaimedDispatch, at: i64) {
    // Pure store-contract fixture, no actual actor or PID inspection.
    s.record_fenced_exit(
        &c.dispatch_id,
        &ProcessExitProof {
            pid: None,
            confirmed_exited: true,
            exit_code: Some(1),
            liveness: LivenessState::ExitedReclaimed,
        },
        at,
    )
    .unwrap();
}

fn snapshot(s: &OrchestrationStore, c: &ClaimedDispatch) -> Value {
    s.conn.query_row(
        "SELECT json_array(r.state,r.settled_at,t.state,t.active_dispatch_id,t.failure_reason,
            d.state,d.slot_held,d.fenced_at,d.settled_at,
            (SELECT COUNT(*) FROM fenced_dispatch_exits WHERE dispatch_id=d.id),
            (SELECT COUNT(*) FROM events WHERE run_id=r.id AND event_type='run.archived'),
            (SELECT COUNT(*) FROM history_indexes WHERE run_id=r.id))
         FROM runs r JOIN tasks t ON t.run_id=r.id JOIN dispatches d ON d.task_id=t.id WHERE d.id=?1",
        [&c.dispatch_id],|r|r.get::<_,String>(0),
    ).map(|raw|serde_json::from_str(&raw).unwrap()).unwrap()
}

fn deny_unchanged(s: &mut OrchestrationStore, c: &ClaimedDispatch, now: i64) {
    let before = snapshot(s, c);
    let seq = s.watermark_seq().unwrap();
    // Catch the denial and commit the enclosing transaction. No archive,
    // index erasure or event may have occurred before the guard.
    s.atomic(|s| {
        let err = s.archive_run(&c.run_id, now).unwrap_err();
        assert_eq!(err.code, ErrorCode::RunBusy);
        Ok(())
    })
    .unwrap();
    assert_eq!(snapshot(s, c), before);
    assert_eq!(s.watermark_seq().unwrap(), seq);
}

#[test]
fn r3101_legal_abandoned_live_slot_cannot_archive_or_erase_original_history() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    // Actual valid derived owner index in the active Run.
    let handle = binding(&begin(&mut s, &c.run_id, "objective"));
    let other = run(&mut s, "desktop-human", "separate objective");
    let other_handle = binding(&begin(&mut s, &other, "objective"));
    fence(&mut s, &c);
    assert_eq!(
        snapshot(&s, &c),
        json!([
            "active",
            null,
            "failed",
            c.dispatch_id,
            "EXIT_UNVERIFIED",
            "fenced",
            1,
            110,
            null,
            0,
            0,
            1
        ])
    );
    deny_unchanged(&mut s, &c, 120);
    assert_eq!(
        search(&mut s, &c.run_id, &[handle], "orphan").unwrap()[0]["entities"],
        json!([c.run_id])
    );
    assert_eq!(
        search(&mut s, &other, &[other_handle], "separate").unwrap()[0]["entities"],
        json!([other])
    );
}

#[test]
fn r3102_verified_fenced_exit_allows_archival_without_rewriting_original_fence() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    begin(&mut s, &c.run_id, "objective");
    fence(&mut s, &c);
    confirm_exit(&mut s, &c, 115);
    assert!(s.has_fenced_exit_proof(&c.dispatch_id).unwrap());
    assert_eq!(
        snapshot(&s, &c),
        json!([
            "active",
            null,
            "failed",
            c.dispatch_id,
            "EXIT_UNVERIFIED",
            "fenced",
            0,
            110,
            null,
            1,
            0,
            1
        ])
    );
    // Direct call exercises the same atomic archive boundary; verified
    // historical active pointer/fence and actual exit witness stay intact.
    s.archive_run(&c.run_id, 120).unwrap();
    assert_eq!(
        snapshot(&s, &c),
        json!([
            "archived",
            120,
            "failed",
            c.dispatch_id,
            "EXIT_UNVERIFIED",
            "fenced",
            0,
            110,
            null,
            1,
            1,
            0
        ])
    );
}

#[test]
fn r3103_idle_slot_zero_is_not_an_exit_receipt_after_legal_abandon() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    // Real permitted idle transition releases foreground slot, not actor.
    s.on_provider_idle(&c.dispatch_id, 108).unwrap();
    fence(&mut s, &c);
    begin(&mut s, &c.run_id, "objective");
    assert_eq!(
        snapshot(&s, &c),
        json!([
            "active",
            null,
            "failed",
            c.dispatch_id,
            "EXIT_UNVERIFIED",
            "fenced",
            0,
            110,
            null,
            0,
            0,
            1
        ])
    );
    deny_unchanged(&mut s, &c, 120);
    // Internal proof fixture with nonconfirmed exit cannot grant archive.
    s.record_fenced_exit(
        &c.dispatch_id,
        &ProcessExitProof {
            pid: None,
            confirmed_exited: false,
            exit_code: None,
            liveness: LivenessState::Unverifiable,
        },
        115,
    )
    .unwrap();
    deny_unchanged(&mut s, &c, 120);
}

#[test]
fn r3104_malformed_reordered_or_future_fenced_exit_receipt_cannot_archive() {
    for (bad, now) in [
        ("future", 114),
        ("reordered", 120),
        ("noninteger", 120),
        ("held", 120),
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let c = claim(&mut s);
        fence(&mut s, &c);
        confirm_exit(&mut s, &c, 115);
        begin(&mut s, &c.run_id, "objective");
        // Explicit negative corruption/clock rollback controls, not
        // presented as normal legal writer histories. Start from actual
        // internally produced, chronologically valid original receipt.
        match bad {
            "future" => (),
            "reordered" => {
                s.conn
                    .execute(
                        "UPDATE fenced_dispatch_exits SET confirmed_at_ms=109 WHERE dispatch_id=?1",
                        [&c.dispatch_id],
                    )
                    .unwrap();
            }
            "noninteger" => {
                s.conn.execute("UPDATE fenced_dispatch_exits SET confirmed_at_ms='invalid' WHERE dispatch_id=?1",[&c.dispatch_id]).unwrap();
            }
            "held" => {
                s.conn
                    .execute(
                        "UPDATE dispatches SET slot_held=1 WHERE id=?1",
                        [&c.dispatch_id],
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }
        deny_unchanged(&mut s, &c, now);
    }
}

#[test]
fn r3105_ordinary_settlement_existing_wait_and_unknown_effect_archive_controls() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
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
    .unwrap();
    deny_unchanged(&mut s, &c, 120);

    // Verified fenced exit alone cannot overcome an existing unconfirmed
    // effect guard. Store-contract crash fixture: no effect is sent.
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    s.prepare_effect(
        "worker",
        "supervised",
        &EffectIntent {
            operation_id: "fixture-effect".into(),
            run_id: c.run_id.clone(),
            task_id: c.task_id.clone(),
            dispatch_id: c.dispatch_id.clone(),
            request_id: "fixture-request".into(),
            kind: "external.write".into(),
            target_ref: "fixture".into(),
        },
        106,
    )
    .unwrap();
    s.mark_effect_dispatched("fixture-effect", 107).unwrap();
    s.recover_unsettled_effects(108).unwrap();
    fence(&mut s, &c);
    confirm_exit(&mut s, &c, 115);
    // Effect is still unknown, regardless of confirmed process exit.
    assert_eq!(
        s.conn
            .query_row(
                "SELECT state FROM effects WHERE operation_id='fixture-effect'",
                [],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "unknown"
    );
    deny_unchanged(&mut s, &c, 120);

    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let c = claim(&mut s);
    let revision: i64 = s
        .conn
        .query_row(
            "SELECT revision FROM tasks WHERE id=?1",
            [&c.task_id],
            |r| r.get(0),
        )
        .unwrap();
    s.worker_done(
        &WorkerDoneParams {
            task_id: c.task_id.clone(),
            dispatch_id: c.dispatch_id.clone(),
            revision: revision.to_string(),
            outcome: WorkerOutcome::Succeeded,
            evidence_refs: vec![],
        },
        106,
    )
    .unwrap();
    s.confirm_stop(&c.dispatch_id, 110).unwrap();
    begin(&mut s, &c.run_id, "objective");
    s.archive_run(&c.run_id, 120).unwrap();
    assert_eq!(
        snapshot(&s, &c),
        json!([
            "archived",
            120,
            "completed",
            null,
            null,
            "settled",
            0,
            null,
            110,
            0,
            1,
            0
        ])
    );
}
