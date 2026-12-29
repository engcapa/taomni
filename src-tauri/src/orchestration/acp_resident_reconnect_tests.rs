use super::*;
use crate::orchestration::contract::{AnswerQuestionParams, AskQuestionParams};

pub(super) fn resident_pin() -> Pin {
    let mut v = serde_json::to_value(pin()).unwrap();
    v["residentResume"] = json!(true);
    serde_json::from_value(v).unwrap()
}

fn claimed(pin: Pin) -> (OrchestrationStore, Binding) {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let mut b = seed(&mut s, pin, 100).unwrap();
    let dispatch = b.claim.dispatch_id.clone();
    started(&s, &b, 101);
    let question = s
        .ask_question(
            &AskQuestionParams {
                dispatch_id: dispatch.clone(),
                question_id: None,
                body: "continue?".into(),
                allowed_responders: vec!["human".into()],
                deadline_ms: None,
            },
            102,
        )
        .unwrap()
        .0;
    s.on_provider_idle(&dispatch, 103).unwrap();
    s.answer_question(
        "human",
        &AnswerQuestionParams {
            question_id: question,
            dispatch_id: dispatch.clone(),
            revision: "1".into(),
            body: "decision".into(),
        },
        104,
    )
    .unwrap();
    b.claim = s.claim_next(105).unwrap().unwrap();
    assert!(b.claim.resumed);
    assert_eq!(b.claim.epoch, 2);
    assert_eq!(b.claim.dispatch_id, dispatch);
    b.prompt = 4;
    s.conn
        .execute_batch(
            "UPDATE sessions SET context_generation=2,foreground_state='running';
         UPDATE question_wakes SET status='delivered' WHERE status='queued';",
        )
        .unwrap();
    s.record_reservation_turn_link(&dispatch, "resume-2", Some("acp-4"), None, 106)
        .unwrap();
    s.record_reservation_request_link(
        &dispatch,
        "resume-2",
        Some("acp-4"),
        Some("acp-4"),
        None,
        106,
    )
    .unwrap();
    s.record_acp_foreground(&dispatch, 2, &b.session, 107)
        .unwrap();
    (s, b)
}

#[test]
fn r316_only_the_approved_resident_claim_and_exact_current_budget_can_be_reattached() {
    let (old, first_only) = claimed(pin());
    assert!(first_only.revision(&old, false, 108).is_err());
    let (mut s, mut b) = claimed(resident_pin());
    b.revision(&s, false, 108).unwrap();
    b.prompt = 3;
    assert!(b.revision(&s, false, 108).is_err());
    b.prompt = 4;
    let scope = format!("run:{}", b.claim.run_id);
    s.set_budget_policy(&scope, 100, None, 109).unwrap();
    s.reserve_budget_turn(&scope, &b.claim.dispatch_id, "turn-1", Some(10), true, 110)
        .unwrap();
    assert!(b.revision(&s, false, 111).is_err());
    s.reserve_budget_turn(
        &scope,
        &b.claim.dispatch_id,
        "resume-2",
        Some(12),
        true,
        112,
    )
    .unwrap();
    let before = b.revision(&s, false, 113).unwrap();
    b.transition(&s, true, 114).unwrap();
    assert_eq!(projection(&s), "reconnecting");
    assert_eq!(before, b.revision(&s, true, 115).unwrap());
    s.conn
        .execute(
            "UPDATE budget_reservations SET reserved_nano='14' WHERE turn_id='resume-2'",
            [],
        )
        .unwrap();
    assert_ne!(before, b.revision(&s, true, 116).unwrap());
    s.conn
        .execute(
            "UPDATE budget_reservations SET reserved_nano='12' WHERE turn_id='resume-2'",
            [],
        )
        .unwrap();
    b.transition(&s, false, 117).unwrap();
    assert_eq!(projection(&s), "reconnected");
    assert!(b.revision(&s, false, 118).is_err());
    let after:(i64,i64,String,i64)=s.conn.query_row(
        "SELECT d.slot_held,d.epoch,w.status,(SELECT COUNT(*) FROM budget_reservations WHERE dispatch_id=d.id)
         FROM dispatches d JOIN question_wakes w ON d.id=w.dispatch_id",[],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap();
    assert_eq!(after, (1, 2, "delivered".into(), 2));
}

#[test]
fn r316_resident_recovery_refuses_stale_wakes_receipt_mixing_and_prior_recoveries() {
    for sql in [
        "DELETE FROM question_wakes",
        "UPDATE question_wakes SET status='delivery_unknown'",
        "UPDATE question_wakes SET wake_generation=2",
        "UPDATE questions SET answer_message_id=NULL",
        "UPDATE questions SET status='open'",
        "UPDATE reservation_turn_links SET native_turn_id='acp-3'",
        "UPDATE reservation_request_links SET reservation_turn_id='turn-1' WHERE local_turn_id!=''",
        "DELETE FROM events WHERE event_type='dispatch.resumed'",
        "UPDATE events SET event_type='dispatch.acp_reconnected' WHERE event_type='dispatch.acp_foreground' AND revision=1",
        "UPDATE events SET event_type='dispatch.acp_interrupt' WHERE event_type='dispatch.acp_foreground' AND revision=1",
        "UPDATE sessions SET context_generation=1",
        "UPDATE tasks SET spec_json=json_remove(spec_json,'$.acpPeerRef')",
    ] {
        let (s, b) = claimed(resident_pin());
        b.revision(&s, false, 108).unwrap();
        b.transition(&s, true, 109).unwrap();
        assert_ne!(s.conn.execute(sql, []).unwrap(), 0, "{sql}");
        assert!(b.revision(&s, true, 110).is_err(), "{sql}");
        assert_eq!(s.active_slot_count().unwrap(), 1);
    }
    let (s, b) = claimed(resident_pin());
    let reviewed = b.revision(&s, false, 108).unwrap();
    b.transition(&s, true, 109).unwrap();
    s.conn
        .execute("UPDATE questions SET answer_body='changed'", [])
        .unwrap();
    assert_ne!(b.revision(&s, true, 110).unwrap(), reviewed);
}
