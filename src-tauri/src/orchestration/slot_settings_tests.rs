use super::*;
use crate::orchestration::{
    contract::{
        ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, OrchestrationResponse, WorkerDoneParams,
        WorkerOutcome,
    },
    service::OrchestrationService as Service,
    store::now_ms,
};

fn owner() -> Service {
    Service::open_in_memory("test-profile").unwrap()
}

fn invoke(
    s: &Service,
    window: &str,
    id: &str,
    command: &str,
    params: Value,
) -> OrchestrationResponse {
    s.execute(
        &AuthenticatedPrincipal::desktop_human(window, now_ms()),
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.to_string(),
            request_id: id.into(),
            command: command.into(),
            params,
        },
    )
}

fn write(s: &Service, id: &str, params: Value) -> OrchestrationResponse {
    invoke(s, "main", id, "settings.update", params)
}

fn approved(s: &Service) -> Value {
    let snap = s.subscribe("main").unwrap();
    let review = snap.settings["slotReview"].clone();
    assert_eq!(
        review["maxConcurrentSlots"],
        snap.settings["maxConcurrentSlots"]
    );
    assert_eq!(review["generation"], snap.generation);
    assert_eq!(review["writer"], s.instance_id());
    assert_eq!(review["vaultEpoch"], s.vault_epoch().to_string());
    s.unsubscribe(&snap.subscription_id);
    review
}

fn propose(old: &Value, slots: usize) -> Value {
    json!({"expected":old,"maxConcurrentSlots":slots})
}

fn state(s: &Service) -> (Value, u64) {
    (
        approved(s),
        s.store_guard().unwrap().watermark_seq().unwrap(),
    )
}

#[test]
fn r1436_default_and_exact_saved_receipt_belong_to_the_unlocked_main_window() {
    let s = owner();
    assert!(
        s.subscribe("detached")
            .unwrap()
            .settings
            .get("slotReview")
            .is_none()
    );
    let (initial, before) = state(&s);
    assert_eq!(initial["revision"], "0");
    assert_eq!(initial["maxConcurrentSlots"], 3);
    let op = propose(&initial, 16);
    assert!(!invoke(&s, "other", "foreign", "settings.update", op.clone()).ok);
    assert_eq!(state(&s), (initial.clone(), before));
    let response = write(&s, "first", op.clone());
    assert!(response.ok, "{response:?}");
    let (after, seq) = state(&s);
    assert_eq!(seq, before + 1);
    assert_eq!(
        response.result,
        Some(json!({"maxConcurrentSlots":16,"slotReview":after}))
    );
    assert_ne!(after["revision"], initial["revision"]);
    let replay = write(&s, "first", op);
    assert!(replay.ok);
    assert_eq!(replay.result, response.result);
    assert_eq!(state(&s), (after, seq));
}

#[test]
fn r1436_round_trip_and_legacy_edits_retire_the_original_review_and_cached_receipt() {
    let s = owner();
    let start = approved(&s);
    let first = propose(&start, 1);
    assert!(write(&s, "a", first.clone()).ok);
    let one = approved(&s);
    assert!(write(&s, "b", json!({"maxConcurrentSlots":3})).ok);
    let again = approved(&s);
    assert_ne!(again["revision"], start["revision"]);
    let before = state(&s);
    for (id, op) in [
        ("a", first),
        ("c", propose(&start, 4)),
        ("d", propose(&one, 3)),
    ] {
        let result = write(&s, id, op);
        assert!(!result.ok, "{id}");
        assert_eq!(result.error.unwrap().code, ErrorCode::StaleRevision);
        assert_eq!(state(&s), before);
    }
    let legacy = write(&s, "e", json!({"maxConcurrentSlots":40}));
    assert_eq!(legacy.result, Some(json!({"maxConcurrentSlots":16})));
    assert!(write(&s, "f", json!({"maxConcurrentSlots":0})).ok);
    assert_eq!(approved(&s)["maxConcurrentSlots"], 1);
    assert!(!write(&s, "a", propose(&start, 1)).ok);
}

#[test]
fn r1436_malformed_or_mixed_preconditions_never_fall_back_to_legacy_updates() {
    let s = owner();
    let before = state(&s);
    let mut bad = vec![
        json!({"maxConcurrentSlots":2,"expect":before.0}),
        json!({"maxConcurrentSlots":2,"expected":null}),
        json!({"maxConcurrentSlots":2,"expected":before.0,"unrelated":false}),
    ];
    for key in [
        "generation",
        "writer",
        "revision",
        "vaultEpoch",
        "maxConcurrentSlots",
        "extra",
    ] {
        let mut op = propose(&before.0, 6);
        op["expected"][key] = Value::Null;
        bad.push(op);
    }
    for number in [
        Value::Null,
        json!(0),
        json!(17),
        json!(1.5),
        json!("3"),
        json!(-1),
        json!(true),
    ] {
        bad.push(json!({"maxConcurrentSlots":number,"expected":before.0}));
    }
    for (i, op) in bad.into_iter().enumerate() {
        assert!(!write(&s, &format!("invalid-{i}"), op).ok, "{i}");
    }
    assert_eq!(state(&s), before);
}

#[test]
fn r1436_another_writer_or_a_lock_cycle_cannot_reuse_a_slot_decision() {
    let s = owner();
    let other = owner();
    let op = propose(&approved(&s), 2);
    assert!(!write(&other, "writer", op.clone()).ok);
    s.on_vault_locked(now_ms()).unwrap();
    assert!(
        s.subscribe("main")
            .unwrap()
            .settings
            .get("slotReview")
            .is_none()
    );
    assert!(!write(&s, "locked", op.clone()).ok);
    s.on_vault_unlocked();
    assert!(!write(&s, "reopened", op).ok);
    let next = approved(&s);
    assert_eq!(next["maxConcurrentSlots"], 3);
    assert!(write(&s, "fresh", propose(&next, 2)).ok);
}

#[test]
fn r1436_rolled_back_event_restores_revision_setting_and_in_memory_admission() {
    let s = owner();
    let before = state(&s);
    s.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER block_slots BEFORE INSERT ON events WHEN NEW.event_type='settings.updated'
         BEGIN SELECT RAISE(ABORT,'blocked settings event'); END;"
    ).unwrap();
    let op = propose(&before.0, 12);
    assert!(!write(&s, "rollback", op.clone()).ok);
    assert_eq!(state(&s), before);
    s.store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER block_slots")
        .unwrap();
    assert!(write(&s, "rollback", op).ok);
    assert_eq!(approved(&s)["maxConcurrentSlots"], 12);
}

#[test]
fn r1436_revision_stays_exact_past_js_integer_range_and_cannot_wrap_or_advance_twice() {
    let s = owner();
    s.store_guard()
        .unwrap()
        .conn
        .execute(
            "INSERT INTO settings VALUES ('max_concurrent_slots','3',?1)",
            [i64::MAX - 1],
        )
        .unwrap();
    let original = approved(&s);
    let ok = write(&s, "ceiling", propose(&original, 3));
    assert!(ok.ok);
    let before = state(&s);
    assert_eq!(before.0["revision"], i64::MAX.to_string());
    assert!(!write(&s, "overflow", propose(&before.0, 8)).ok);
    assert!(!write(&s, "unconditional", json!({"maxConcurrentSlots":1})).ok);
    assert_eq!(state(&s), before);
}

#[test]
fn r1436_invalid_optional_review_does_not_hide_emergency_controls() {
    let s = owner();
    s.store_guard()
        .unwrap()
        .conn
        .execute(
            "INSERT INTO settings VALUES('max_concurrent_slots','not-a-limit',3)",
            [],
        )
        .unwrap();
    let view = s.subscribe("main").unwrap();
    assert!(view.settings.get("slotReview").is_none());
    assert_eq!(view.settings["maxConcurrentSlots"], 3);
    assert_eq!(view.settings["activeSlots"], 0);
    assert!(!write(&s, "missing", propose(&Value::Null, 8)).ok);
}

#[test]
fn r1436_lowering_a_busy_limit_leaves_existing_dispatches_until_they_finish() {
    let s = owner();
    let original = approved(&s);
    let run=invoke(&s,"main","start","run.create",json!({
        "projectId":"example","baseRef":"main","objective":"check slots","leadAgent":"Claude Code"
    })).result.unwrap();
    for i in 0..3 {
        let id = format!("task-{i}");
        let response = invoke(
            &s,
            "main",
            &id,
            "task.create",
            json!({
                "runId":run["runId"],"title":id,"agentId":"Claude Code","requestedScope":["worktree:read"]
            }),
        );
        assert!(response.ok, "{response:?}");
    }
    let claims = s
        .commit(|store| {
            let mut claims = Vec::new();
            for _ in 0..2 {
                let next = store.claim_next(now_ms())?.unwrap();
                store.mark_dispatch_active(&next.dispatch_id, now_ms())?;
                claims.push(next);
            }
            Ok(claims)
        })
        .unwrap();
    assert_eq!(approved(&s), original);
    assert!(write(&s, "reduce", propose(&original, 1)).ok);
    for (i, c) in claims.into_iter().enumerate() {
        s.commit(|store| {
            assert_eq!(store.active_slot_count()?, 2 - i);
            assert!(store.claim_next(now_ms())?.is_none());
            let revision: i64 = store
                .conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id=?1",
                    [&c.task_id],
                    |r| r.get(0),
                )
                .unwrap();
            store.worker_done(
                &WorkerDoneParams {
                    task_id: c.task_id,
                    dispatch_id: c.dispatch_id.clone(),
                    revision: revision.to_string(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec!["proof:1".into()],
                },
                now_ms(),
            )?;
            // A worker report leaves the dispatch stopping. The slot is held
            // until the supervisor confirms stop, even above the new cap.
            assert_eq!(store.active_slot_count()?, 2 - i);
            assert!(store.claim_next(now_ms())?.is_none());
            store.confirm_stop(&c.dispatch_id, now_ms())?;
            assert_eq!(store.active_slot_count()?, 1 - i);
            Ok(())
        })
        .unwrap();
    }
    s.commit(|store| {
        assert_eq!(store.active_slot_count()?, 0);
        assert!(store.claim_next(now_ms())?.is_some());
        assert_eq!(store.active_slot_count()?, 1);
        Ok(())
    })
    .unwrap();
}
