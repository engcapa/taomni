//! Follow a real owner approval through the dedicated IPC call, budget
//! admission, usage ledger, worker completion, and a second owner decision.
use super::*;

#[path = "delegate_closed_tests.rs"]
mod closed;
#[path = "delegate_unused_tests.rs"]
mod unused;
use crate::orchestration::{
    contract::{WorkerDoneParams, WorkerOutcome},
    usage_ledger::CanonicalUsageInput,
};

fn running(limit: &str) -> (Fixture, ClaimedDispatch, ClaimedDispatch) {
    let f = setup("Codex", limit);
    f.accept();
    let branch = claim(&f.owner);
    let (_, lease) = f.tokens(&branch);
    let made = f.invoke(&lease, true, 'a', leaf(&branch));
    assert!(made.ok, "{:?}", made.error);
    let child = claim(&f.owner);
    assert_eq!(child.task_id, made.result.unwrap()["taskId"]);
    assert_eq!(f.reserve(), "240");
    (f, branch, child)
}

fn charge(f: &Fixture, d: &ClaimedDispatch, cost: u128) {
    let at = now_ms();
    let input = CanonicalUsageInput {
        record_key: format!("usage-{}", d.task_id),
        source_kind: "codex_jsonl".into(),
        provider_instance: "codex".into(),
        account_scope: "manual".into(),
        model: "gpt-5".into(),
        session_id: "delegated-private-session".into(),
        turn_id: Some("turn-1".into()),
        request_id: Some(format!("request-{}", d.dispatch_id)),
        dispatch_id: Some(d.dispatch_id.clone()),
        category: "primary".into(),
        non_cached_input: 1,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 2,
        reasoning: 0,
        usage_quality: "confirmed".into(),
        reported_cost_nano: Some(cost),
        observed_at_ms: at,
        correction_reason: None,
    };
    f.owner
        .commit(|s| s.upsert_canonical_usage(&input, at))
        .unwrap();
}

fn reported(f: &Fixture, d: &ClaimedDispatch, succeeded: bool) {
    f.owner
        .commit(|s| {
            let revision: i64 = s
                .conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id=?1",
                    [&d.task_id],
                    |r| r.get(0),
                )
                .unwrap();
            s.worker_done(
                &WorkerDoneParams {
                    task_id: d.task_id.clone(),
                    dispatch_id: d.dispatch_id.clone(),
                    revision: revision.to_string(),
                    outcome: if succeeded {
                        WorkerOutcome::Succeeded
                    } else {
                        WorkerOutcome::Failed
                    },
                    evidence_refs: vec!["private-evidence".into()],
                },
                now_ms(),
            )
            .map(drop)
        })
        .unwrap();
    assert!(roster(f, "main").is_null());
}

fn finish(f: &Fixture, d: &ClaimedDispatch, succeeded: bool) {
    reported(f, d, succeeded);
    f.owner
        .commit(|s| s.confirm_stop(&d.dispatch_id, now_ms()).map(drop))
        .unwrap();
}

fn successful(limit: &str, debit: u128) -> (Fixture, ClaimedDispatch, ClaimedDispatch) {
    let (f, branch, d) = running(limit);
    charge(&f, &d, debit);
    finish(&f, &d, true);
    (f, branch, d)
}

fn accept(f: &Fixture) -> Value {
    let mut op = extra(f);
    op["spec"]["delegateUnder"]["reviewedSettlements"] = json!(true);
    op
}

#[test]
fn r1021_reviewed_debit_replaces_one_hold_and_the_completed_child_never_becomes_an_open_slot() {
    let (f, branch, d) = successful("345", 25);
    assert_eq!(f.reserve(), "160");
    assert!(roster(&f, "side").is_null());
    let view = roster(&f, "main");
    assert_eq!(view["committedNano"], "185");
    assert_eq!(
        view["siblings"],
        json!([{
            "taskId":branch.task_id,"state":"running",
            "leaf":{"taskId":d.task_id,"state":"completed","settledNano":"25"}
        }])
    );
    for secret in [
        "private-evidence",
        "delegated-private-session",
        "Compare public labels",
        &d.dispatch_id,
    ] {
        assert!(!view.to_string().contains(secret));
    }
    let approved = accept(&f);
    let result = call(&f.owner, "main", "task.create", approved.clone());
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(f.reserve(), "240");
    assert!(!call(&f.owner, "main", "task.create", approved).ok);
    let (_, token) = f.tokens(&branch);
    assert!(!f.invoke(&token, true, 'b', leaf(&branch)).ok);
    assert_eq!(f.count(), 4);
    let next = claim(&f.owner);
    let (_, next_token) = f.tokens(&next);
    assert!(f.invoke(&next_token, true, 'c', leaf(&next)).ok);
    assert_eq!(f.reserve(), "320");
    assert!(roster(&f, "main").is_null());
}

#[test]
fn r1021_neither_missing_usage_nor_a_failed_or_over_limit_child_releases_capacity() {
    let (f, _, d) = running("640");
    finish(&f, &d, true);
    assert!(roster(&f, "main").is_null());
    let (f, _, d) = running("640");
    charge(&f, &d, 25);
    finish(&f, &d, false);
    assert!(roster(&f, "main").is_null());
    for (limit, debit, visible) in [
        ("344", 25, false),
        ("345", 25, true),
        ("320", 0, true),
        ("401", 82, false),
        ("402", 82, true),
    ] {
        let (f, _, _) = successful(limit, debit);
        assert_eq!(!roster(&f, "main").is_null(), visible, "{limit} {debit}");
    }
}

#[test]
fn r1021_only_the_owner_can_acknowledge_the_exact_complete_settlement() {
    let (f, _, _) = successful("640", 25);
    assert!(!call(&f.owner, "main", "task.create", extra(&f)).ok);
    let valid = accept(&f);
    assert!(!call(&f.owner, "side", "task.create", valid.clone()).ok);
    for change in 0..7 {
        let mut altered = valid.clone();
        let op = &mut altered["spec"]["delegateUnder"];
        match change {
            0 => op["reviewedSettlements"] = Value::Null,
            1 => op["reviewedSettlements"] = json!(false),
            2 => op["review"]["siblings"][0]["leaf"]["settledNano"] = json!("0"),
            3 => op["review"]["siblings"][0]["leaf"]["state"] = json!("running"),
            4 => op["review"]["siblings"][0]["leaf"] = Value::Null,
            5 => op["review"]["committedNano"] = json!("160"),
            _ => op["review"]["siblings"][0]["leaf"]["settledNano"] = json!(25),
        }
        assert!(!call(&f.owner, "main", "task.create", altered).ok);
    }
    assert_eq!(f.reserve(), "160");
    assert!(call(&f.owner, "main", "task.create", valid).ok);
}

#[test]
fn r1021_missing_evidence_changed_grants_or_unresolved_side_effects_hide_the_entire_offer() {
    for change in [
        "DELETE FROM events WHERE event_type='dispatch.settled'",
        "DELETE FROM events WHERE event_type='task.ready' AND entity_id IN (SELECT id FROM tasks WHERE depth=2)",
        "UPDATE dispatches SET submission='prepared' WHERE state='settled'",
        "UPDATE dispatches SET epoch=2 WHERE state='settled'",
        "UPDATE grants SET revoked_at=1 WHERE dispatch_id IN (SELECT id FROM dispatches WHERE state='settled')",
        "UPDATE budget_reservations SET settled_nano='5' WHERE state='settled'",
        "UPDATE budget_reservations SET reserved_nano='81' WHERE state='settled'",
        "INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at)
         SELECT 'unclear',t.run_id,t.id,d.id,'request','read','target','unknown',1,1
         FROM tasks t JOIN dispatches d ON d.task_id=t.id WHERE t.depth=2",
        "DELETE FROM usage_records",
        "UPDATE usage_records SET usage_quality='ambiguous'",
        "UPDATE usage_records SET reported_cost_nano='26'",
    ] {
        let (f, _, _) = successful("640", 25);
        let input = accept(&f);
        f.mutate(change);
        assert!(roster(&f, "main").is_null(), "{change}");
        assert!(!call(&f.owner, "main", "task.create", input).ok);
    }
}

#[test]
fn r1021_same_amount_correction_requires_a_fresh_review_and_another_approval() {
    let (f, _, _) = successful("640", 25);
    let valid = accept(&f);
    f.mutate("UPDATE usage_records SET correction_reason='reclassified'");
    let current = accept(&f);
    assert_ne!(valid, current);
    assert_eq!(
        current["spec"]["delegateUnder"]["review"]["committedNano"],
        "185"
    );
    assert!(!call(&f.owner, "main", "task.create", valid).ok);
    assert!(call(&f.owner, "main", "task.create", current).ok);
}

#[test]
fn r1021_a_charge_changed_during_the_owner_write_rolls_back_the_appointment_and_its_hold() {
    let (f, _, _) = successful("640", 25);
    let valid = accept(&f);
    f.mutate(
        "CREATE TEMP TRIGGER drift_after_assignment AFTER INSERT ON audit_log
        WHEN NEW.policy='delegate.subCoordinator.v1'
        BEGIN UPDATE usage_records SET correction_reason='during approval'; END;",
    );
    assert!(!call(&f.owner, "main", "task.create", valid.clone()).ok);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "160");
    assert_eq!(accept(&f), valid);
    f.mutate("DROP TRIGGER drift_after_assignment");
    assert!(call(&f.owner, "main", "task.create", valid).ok);
}

#[test]
fn r2939_active_coordinator_or_leaf_receipts_are_required_for_exact_owner_appointment() {
    for leaf_target in [false, true] {
        for damage in [
            "DELETE FROM events WHERE entity_id='@target' AND event_type='dispatch.claimed'",
            "INSERT INTO fenced_dispatch_exits(dispatch_id,confirmed_at_ms,pid) SELECT id,created_at+1,NULL FROM dispatches WHERE id='@target'",
            "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,NULL,entity_id,1,'dispatch.fenced_exit_confirmed',json_object('dispatchId',entity_id,'confirmedAtMs',created_at),created_at FROM events WHERE entity_id='@target' AND event_type='dispatch.claimed'",
            "DELETE FROM events WHERE entity_id='@target' AND event_type='dispatch.active'",
            "UPDATE events SET run_id='foreign' WHERE entity_id='@target' AND event_type='dispatch.claimed'",
            "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','foreign') WHERE entity_id='@target' AND event_type='dispatch.active'",
            "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='@target' AND event_type='dispatch.active'",
            "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,entity_id,revision,'dispatch.stopping',projection_json,created_at FROM events WHERE entity_id='@target' AND event_type='dispatch.active'",
        ] {
            let (f, branch, child) = running("640");
            assert!(roster(&f, "main").is_object());
            let original = extra(&f);
            let id = if leaf_target {
                child.dispatch_id
            } else {
                branch.dispatch_id
            };
            f.mutate(&damage.replace("@target", &id));
            assert!(roster(&f, "main").is_null(), "{damage}");
            assert!(
                !call(&f.owner, "main", "task.create", original).ok,
                "{damage}"
            );
            assert_eq!(f.reserve(), "240");
            assert_eq!(f.count(), 3);
        }
    }
}

#[test]
fn r2940_active_receipt_drift_invalidates_old_approval_and_rolls_back_without_changing_ready_path()
{
    // Preserve the genuine ready-only assignment and original consent.
    let f = setup("Codex", "640");
    f.accept();
    let valid = extra(&f);
    assert!(call(&f.owner, "main", "task.create", valid).ok);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "240");

    // Produce a real first claim and a distinct activation time, with no
    // worker/provider. Only a changed observation timestamp is injected.
    let f = setup("Codex", "640");
    f.accept();
    let branch = f
        .owner
        .commit(|s| Ok(billing_admission::claim(s, true, now_ms())?.unwrap().0))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    f.owner
        .commit(|s| {
            s.mark_dispatch_active(&branch.dispatch_id, now_ms())?;
            s.record_submission(
                &branch.dispatch_id,
                crate::orchestration::contract::SubmissionState::Accepted,
                now_ms(),
            )?;
            Ok(())
        })
        .unwrap();
    let valid = extra(&f);
    let change = format!(
        "UPDATE events SET created_at=created_at-1 WHERE entity_id='{}' AND event_type='dispatch.active'",
        branch.dispatch_id
    );
    f.mutate(&change);
    assert!(roster(&f, "main").is_object());
    assert_ne!(extra(&f), valid);
    assert!(!call(&f.owner, "main", "task.create", valid.clone()).ok);
    assert_eq!(f.count(), 2);
    assert_eq!(f.reserve(), "160");
    f.mutate(&change.replace("created_at-1", "created_at+1"));
    assert_eq!(extra(&f), valid);
    f.mutate(&format!(
        "CREATE TEMP TRIGGER drift_active_receipt AFTER INSERT ON audit_log
       WHEN NEW.policy='delegate.subCoordinator.v1' BEGIN {change}; END;"
    ));
    // This is not a settled roster. The same final atomic revalidation is
    // now required without adding reviewedSettlements to the owner's input.
    assert!(!call(&f.owner, "main", "task.create", valid.clone()).ok);
    assert_eq!(extra(&f), valid);
    assert_eq!(f.count(), 2);
    assert_eq!(f.reserve(), "160");
    f.mutate("DROP TRIGGER drift_active_receipt");
    assert!(call(&f.owner, "main", "task.create", valid).ok);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "240");
}

#[test]
fn r2949_ready_coordinator_and_leaf_require_the_original_ready_event_for_owner_appointment() {
    for leaf_target in [false, true] {
        for damage in [
            "DELETE FROM events WHERE entity_id='@target' AND event_type='task.ready'",
            "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,'orphan-dispatch',2,'dispatch.claimed',json_object('dispatchId','orphan-dispatch','taskId',entity_id,'attemptSeq',1,'branch',json_extract(projection_json,'$.branch'),'slotHeld',json('true')),created_at FROM events WHERE entity_id='@target' AND event_type='task.ready'",
            "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,'orphan-dispatch',1,'dispatch.active',json_object('dispatchId','orphan-dispatch','taskId',entity_id),created_at FROM events WHERE entity_id='@target' AND event_type='task.ready'",
            "UPDATE events SET run_id='foreign' WHERE entity_id='@target' AND event_type='task.ready'",
            "UPDATE events SET generation='foreign' WHERE entity_id='@target' AND event_type='task.ready'",
            "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','foreign') WHERE entity_id='@target' AND event_type='task.ready'",
            "UPDATE events SET projection_json=json_object('taskId','@target','unlockedBy','foreign') WHERE entity_id='@target' AND event_type='task.ready'",
            "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at) SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='@target' AND event_type='task.ready'",
        ] {
            let f = setup("Codex", "640");
            let assigned = f.accept();
            let id = if leaf_target {
                let branch = claim(&f.owner);
                let (_, token) = f.tokens(&branch);
                let made = f.invoke(&token, true, 'a', leaf(&branch));
                assert!(made.ok, "{:?}", made.error);
                made.result.unwrap()["taskId"].as_str().unwrap().to_owned()
            } else {
                assigned
            };
            assert!(roster(&f, "main").is_object());
            let before = extra(&f);
            let count = f.count();
            let held = f.reserve();
            f.mutate(&damage.replace("@target", &id));
            assert!(roster(&f, "main").is_null(), "{damage}");
            assert!(
                !call(&f.owner, "main", "task.create", before).ok,
                "{damage}"
            );
            assert_eq!(f.count(), count);
            assert_eq!(f.reserve(), held);
        }
    }
}

#[test]
fn r2950_ready_receipt_drift_rolls_back_and_valid_queued_retry_keeps_original_creation() {
    let f = setup("Codex", "640");
    let task = f.accept();
    let valid = extra(&f);
    let original_seq: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT seq FROM events WHERE entity_id=?1 AND event_type='task.ready'",
            [&task],
            |r| r.get(0),
        )
        .unwrap();
    let change = format!(
        "UPDATE events SET seq=(SELECT max(seq)+5 FROM events) WHERE entity_id='{task}' AND event_type='task.ready'"
    );
    f.mutate(&change);
    assert!(roster(&f, "main").is_object());
    assert_ne!(extra(&f), valid);
    assert!(!call(&f.owner, "main", "task.create", valid.clone()).ok);
    assert_eq!(f.count(), 2);
    assert_eq!(f.reserve(), "160");
    f.mutate(&format!(
        "UPDATE events SET seq={original_seq} WHERE entity_id='{task}' AND event_type='task.ready'"
    ));
    assert_eq!(extra(&f), valid);
    f.mutate(&format!(
        "CREATE TEMP TRIGGER drift_ready_receipt AFTER INSERT ON audit_log
       WHEN NEW.policy='delegate.subCoordinator.v1' BEGIN {change}; END;"
    ));
    assert!(!call(&f.owner, "main", "task.create", valid.clone()).ok);
    assert_eq!(extra(&f), valid);
    assert_eq!(f.count(), 2);
    assert_eq!(f.reserve(), "160");
    f.mutate("DROP TRIGGER drift_ready_receipt");
    assert!(call(&f.owner, "main", "task.create", valid).ok);
    assert_eq!(f.count(), 3);
    assert_eq!(f.reserve(), "240");

    let f = setup("Codex", "640");
    let task = f.accept();
    let origin = || {
        f.owner.store_guard().unwrap().conn.query_row(
        "SELECT seq,projection_json FROM events WHERE entity_id=?1 AND event_type='task.ready'",[&task],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).unwrap()
    };
    let initial = origin();
    assert!(call(&f.owner, "main", "worker.stop", json!({"taskId":task})).ok);
    let after_stop = f.reserve();
    assert!(call(&f.owner, "main", "worker.retry", json!({"taskId":task})).ok);
    assert_eq!(origin(), initial, "retry is not a fresh original creation");
    assert_eq!(
        f.reserve(),
        after_stop,
        "retry must not recreate a released hold"
    );
    assert_eq!(f.count(), 2);
    let state: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row("SELECT state FROM tasks WHERE id=?1", [&task], |r| r.get(0))
        .unwrap();
    assert_eq!(state, "ready");
    // The existing reservation gate, not the creation proof, determines
    // whether this requeued task can appear in the owner roster.
    assert!(roster(&f, "main").is_null());
}
