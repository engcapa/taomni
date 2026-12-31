use super::*;

fn progress() -> AcpActivity {
    AcpActivity {
        reported: true,
        terminals: 1,
        tool_calls: 1,
        subagents: 1,
        other: 0,
    }
}

fn holder(s: &mut OrchestrationStore, enabled: bool) -> Binding {
    let mut value = serde_json::to_value(pin()).unwrap();
    if enabled {
        value["backgroundResume"] = json!(true);
    }
    let mut b = seed(s, serde_json::from_value(value).unwrap(), 100).unwrap();
    started(s, &b, 101);
    let c = &b.claim;
    s.record_reservation_turn_link(&c.dispatch_id, "turn-1", Some("acp-3"), None, 101)
        .unwrap();
    s.record_reservation_request_link(
        &c.dispatch_id,
        "turn-1",
        Some("acp-3"),
        Some("acp-3"),
        None,
        101,
    )
    .unwrap();
    b.waiting = Some(progress());
    s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, b.waiting, 102)
        .unwrap();
    b
}

#[test]
fn r401_original_actor_must_be_confirmed_reclaimed_before_starting_a_replacement() {
    for state in [
        LivenessState::Live,
        LivenessState::ExitedRecoverable,
        LivenessState::Unverifiable,
        LivenessState::ExitedReclaimed,
    ] {
        for confirmed in [false, true] {
            let proof = ProcessExitProof {
                pid: Some(1),
                exit_code: Some(0),
                confirmed_exited: confirmed,
                liveness: state,
            };
            assert_eq!(
                reclaimed(&proof),
                confirmed && state == LivenessState::ExitedReclaimed
            );
        }
    }
}

#[test]
fn r401_waiting_transition_blocks_old_cancellation_and_keeps_runtime_authority_scoped() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = holder(&mut s, true);
    let c = &b.claim;
    let task = |s: &OrchestrationStore| s.list_tasks_json(Some(&c.run_id)).unwrap()[0].clone();
    let current = |s: &OrchestrationStore| {
        crate::orchestration::supervisor_events::ensure_current_event(s, &c.dispatch_id, c.epoch)
    };
    assert!(current(&s).is_ok());
    let initial = task(&s);
    assert_eq!(initial["acpBackground"], json!(progress()));
    let prior = b.revision(&s, false, 103).unwrap();
    b.transition(&s, true, 104).unwrap();
    assert_eq!(projection(&s), "reconnecting");
    assert!(current(&s).is_err());
    assert!(s.on_provider_idle(&c.dispatch_id, 104).is_err());
    assert!(task(&s)["acpBackground"].is_null());
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert!(b.transition(&s, true, 105).is_err());
    assert!(b.revision(&s, false, 105).is_err());
    assert!(
        s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, None, 106)
            .is_err()
    );
    assert!(
        !s.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch, None)
            .unwrap()
    );
    assert_eq!(b.revision(&s, true, 107).unwrap(), prior);
    b.transition(&s, false, 108).unwrap();
    assert_eq!(projection(&s), "reconnected");
    assert!(current(&s).is_ok());
    assert_eq!(task(&s)["acpBackground"], initial["acpBackground"]);
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert!(b.revision(&s, false, 109).is_err());
    assert!(
        !s.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch, None)
            .unwrap()
    );
    assert!(s.on_provider_idle(&c.dispatch_id, 110).is_err());
    assert_eq!(s.active_slot_count().unwrap(), 1);
}

#[test]
fn r401_registration_requires_a_matching_pin_latest_count_and_prior_foreground() {
    for defect in [
        "pin",
        "counts",
        "unknown",
        "many",
        "no-start",
        "no-turn",
        "session",
        "wrong-actor",
        "cancel",
        "replaced",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let mut b = holder(&mut s, defect != "pin");
        let c = &b.claim;
        match defect {
            "pin" => assert!(!b.pin.background_resume()),
            "counts" => b.waiting.as_mut().unwrap().terminals = 2,
            "unknown" => b.waiting.as_mut().unwrap().reported = false,
            "many" => b.waiting.as_mut().unwrap().terminals = u32::MAX,
            "no-start" => {
                s.conn
                    .execute(
                        "DELETE FROM events WHERE event_type='dispatch.acp_foreground'",
                        [],
                    )
                    .unwrap();
            }
            "no-turn" => {
                s.conn
                    .execute("DELETE FROM reservation_request_links", [])
                    .unwrap();
            }
            "session" => b.session = "not-the-original".into(),
            "wrong-actor" => b.prompt += 1,
            "cancel" => {
                s.append_event(
                    Some(&c.run_id),
                    &c.dispatch_id,
                    c.epoch,
                    "dispatch.acp_cancel",
                    &json!({"status":"requested"}),
                    103,
                )
                .unwrap();
            }
            "replaced" => {
                s.record_acp_activity(
                    &c.dispatch_id,
                    c.epoch,
                    &b.session,
                    Some(AcpActivity {
                        terminals: 3,
                        reported: true,
                        ..Default::default()
                    }),
                    103,
                )
                .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(b.revision(&s, false, 104).is_err(), "{defect}");
        assert_eq!(s.active_slot_count().unwrap(), 1);
    }
}

#[test]
fn r401_concurrent_stop_loss_of_membership_or_replacement_receipt_blocks_installation() {
    for change in [
        "stop",
        "fence",
        "new-event",
        "cancel",
        "turn",
        "other-task-state",
        "session",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = holder(&mut s, true);
        let c = &b.claim;
        let reviewed = b.revision(&s, false, 103).unwrap();
        b.transition(&s, true, 104).unwrap();
        let changed = match change {
            "stop" => s
                .conn
                .execute("UPDATE dispatches SET state='stopping'", [])
                .unwrap(),
            "fence" => s
                .conn
                .execute("UPDATE dispatches SET fenced_at=105", [])
                .unwrap(),
            "turn" => s
                .conn
                .execute(
                    "UPDATE reservation_turn_links SET native_turn_id='replaced'",
                    [],
                )
                .unwrap(),
            "other-task-state" => s
                .conn
                .execute("UPDATE tasks SET state='cancelled'", [])
                .unwrap(),
            "session" => s
                .conn
                .execute("UPDATE sessions SET native_session_ref='new'", [])
                .unwrap(),
            "new-event" | "cancel" => {
                let kind = if change == "cancel" {
                    "dispatch.acp_cancel"
                } else {
                    "dispatch.acp_background"
                };
                s.append_event(
                    Some(&c.run_id),
                    &c.dispatch_id,
                    c.epoch,
                    kind,
                    &json!(progress()),
                    105,
                )
                .unwrap();
                1
            }
            _ => unreachable!(),
        };
        assert!(changed > 0);
        assert!(
            !b.revision(&s, true, 106).is_ok_and(|next| next == reviewed),
            "{change}"
        );
        b.mark_failed(&s).unwrap();
        assert_eq!(projection(&s), "unverified");
        assert_eq!(s.active_slot_count().unwrap(), 1);
    }
}

#[test]
fn r401_background_deadline_includes_events_waiting_in_the_pump() {
    let eof = std::time::Instant::now();
    assert!(timely(eof));
    assert!(!timely(eof - Duration::from_secs(30)));
}

#[path = "acp_fenced_tests.rs"]
mod fenced;
