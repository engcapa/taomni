//! Use the actual session and event tables to bind the in-memory archive
//! to every shrinking background list of the current accepted turn.
use super::*;

fn activity(terminals: u32, tool_calls: u32, subagents: u32) -> AcpActivity {
    AcpActivity {
        reported: true,
        terminals,
        tool_calls,
        subagents,
        other: 0,
    }
}

fn mixed(s: &mut OrchestrationStore, enabled: bool) -> Binding {
    let mut value = serde_json::to_value(pin()).unwrap();
    value["backgroundResume"] = json!(true);
    if enabled {
        value["backgroundHistoryResume"] = json!(true);
    }
    let mut bound = seed(s, serde_json::from_value(value).unwrap(), 100).unwrap();
    started(s, &bound, 101);
    let c = &bound.claim;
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
    bound.prior_activity = vec![activity(2, 2, 2), activity(1, 2, 2)];
    bound.waiting = Some(activity(1, 1, 1));
    for (offset, counts) in bound
        .prior_activity
        .iter()
        .chain(bound.waiting.iter())
        .enumerate()
    {
        s.record_acp_activity(
            &c.dispatch_id,
            c.epoch,
            &bound.session,
            Some(*counts),
            102 + offset as i64,
        )
        .unwrap();
    }
    bound
}

fn snapshot(s: &OrchestrationStore, owner: &str) -> Value {
    s.build_snapshot_for_window("revision".into(), owner, true)
        .unwrap()
        .tasks[0]
        .clone()
}

#[test]
fn r441_verified_history_projects_only_finished_counts_to_the_connected_primary_window() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let bound = mixed(&mut s, true);
    let c = &bound.claim;
    let prior = bound.revision(&s, false, 106).unwrap();
    assert!(snapshot(&s, "main")["acpRecoveredHistory"].is_null());
    bound.transition(&s, true, 107).unwrap();
    assert_eq!(projection(&s), "reconnecting");
    assert!(snapshot(&s, "main")["acpRecoveredHistory"].is_null());
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert!(s.on_provider_idle(&c.dispatch_id, 108).is_err());
    assert_eq!(bound.revision(&s, true, 109).unwrap(), prior);
    bound.transition(&s, false, 110).unwrap();
    let view = snapshot(&s, "main");
    assert_eq!(view["acpRecoveredHistory"], json!(activity(1, 1, 1)));
    assert_eq!(view["acpBackground"], json!(activity(1, 1, 1)));
    assert_eq!(view["acpRecovery"], "reconnected");
    assert!(
        s.verify_background_history(c, Some(activity(1, 1, 1)))
            .unwrap()
            .is_some()
    );
    assert!(
        s.verify_background_history(c, Some(activity(1, 1, 2)))
            .is_err()
    );
    assert!(s.verify_background_history(c, None).is_err());
    assert!(!view.to_string().contains("private-"));
    assert!(snapshot(&s, "detached")["acpRecoveredHistory"].is_null());
    let raw: String = s
        .conn
        .query_row(
            "SELECT projection_json FROM events WHERE event_type='dispatch.acp_reconnected'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap(),
        json!(activity(1, 1, 1))
    );
    assert!(bound.revision(&s, false, 111).is_err());
    assert!(s.on_provider_idle(&c.dispatch_id, 112).is_err());
    s.record_acp_activity(&c.dispatch_id, c.epoch, &bound.session, None, 113)
        .unwrap();
    assert!(snapshot(&s, "main")["acpRecoveredHistory"].is_null());
}

#[test]
fn r441_history_refuses_changed_or_missing_receipts_and_same_size_substitutions() {
    for defect in [
        "policy",
        "missing",
        "repeat",
        "different",
        "other",
        "empty",
        "same-size",
        "increase",
        "overflow",
        "too-many",
        "epoch",
        "malformed",
        "latest",
        "cancel",
        "lost-live",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let mut bound = mixed(&mut s, defect != "policy");
        let c = &bound.claim;
        let mutate = |field: &str| {
            s.conn.execute(&format!("UPDATE events SET {field} WHERE seq=(SELECT MIN(seq) FROM events WHERE event_type='dispatch.acp_background')"),[]).unwrap();
        };
        match defect {
            "policy" => {}
            "missing" => mutate("event_type='other'"),
            "repeat" => {
                s.record_acp_activity(&c.dispatch_id, c.epoch, &bound.session, bound.waiting, 105)
                    .unwrap();
            }
            "different" => bound.prior_activity[0] = activity(2, 2, 3),
            "other" => bound.prior_activity[0].other = 1,
            "empty" => bound.prior_activity[1].reported = false,
            "same-size" => bound.prior_activity[1] = activity(2, 1, 3),
            "increase" => bound.prior_activity[1] = activity(1, 3, 1),
            "overflow" => bound.prior_activity[0].terminals = u32::MAX,
            "too-many" => bound.prior_activity = vec![activity(1, 2, 3); 32],
            "epoch" => mutate("revision=revision+1"),
            "malformed" => mutate("projection_json='null'"),
            "latest" => bound.waiting = Some(activity(2, 1, 1)),
            "cancel" => {
                s.append_event(
                    Some(&c.run_id),
                    &c.dispatch_id,
                    c.epoch,
                    "dispatch.acp_cancel",
                    &Value::Null,
                    105,
                )
                .unwrap();
            }
            "lost-live" => bound.waiting = None,
            _ => unreachable!(),
        }
        assert!(bound.revision(&s, false, 106).is_err(), "{defect}");
        assert_eq!(s.active_slot_count().unwrap(), 1);
    }
}

#[test]
fn r441_pending_recovery_rechecks_prior_event_sequences_before_replacement_install() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = mixed(&mut s, true);
    let before = b.revision(&s, false, 106).unwrap();
    b.transition(&s, true, 107).unwrap();
    assert_eq!(b.revision(&s, true, 108).unwrap(), before);
    s.conn
        .execute(
            "UPDATE events SET projection_json='null' WHERE seq=(
        SELECT MIN(seq) FROM events WHERE event_type='dispatch.acp_background')",
            [],
        )
        .unwrap();
    assert!(b.revision(&s, true, 109).is_err());
    b.mark_failed(&s).unwrap();
    assert_eq!(projection(&s), "unverified");
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert!(snapshot(&s, "main")["acpRecoveredHistory"].is_null());
}

#[test]
fn r441_malformed_recovery_metadata_cannot_supply_a_fresh_background_control() {
    for raw in [
        json!({"terminalId":"private-entity"}),
        json!(activity(32, 0, 0)),
        json!(activity(0, 0, 0)),
        json!({"reported":true,"terminals":1,"toolCalls":2,"subagents":1,"other":1}),
        json!({"reported":true,"terminals":1,"toolCalls":2,"subagents":1,"other":0,"sessionId":"hidden"}),
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = mixed(&mut s, true);
        b.revision(&s, false, 106).unwrap();
        b.transition(&s, true, 107).unwrap();
        b.revision(&s, true, 108).unwrap();
        b.transition(&s, false, 109).unwrap();
        s.conn
            .execute(
                "UPDATE events SET projection_json=?1 WHERE event_type='dispatch.acp_reconnected'",
                [raw.to_string()],
            )
            .unwrap();
        let view = snapshot(&s, "main");
        assert_eq!(view["acpRecovery"], "unverified");
        assert!(
            s.verify_background_history(&b.claim, Some(activity(1, 1, 1)))
                .is_err()
        );
        assert!(view["acpRecoveredHistory"].is_null());
        assert!(!view.to_string().contains("private-entity"));
    }
}
