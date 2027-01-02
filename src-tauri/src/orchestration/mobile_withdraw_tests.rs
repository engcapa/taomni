//! Exercise both sides of a pending mobile transfer inside the real store.
//! No mobile endpoint, repository or external process is needed.
use super::*;

const START: i64 = 1700000;

fn seed() -> OrchestrationStore {
    let store = OrchestrationStore::open_in_memory("active-generation").unwrap();
    store
        .conn
        .execute(
            "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,
            lead_agent,policy_version,state,created_at)
         VALUES('run-a','synthetic','main','check','owner','Codex','v1','active',?1)",
            [START],
        )
        .unwrap();
    for (id, direction) in [("offer-a", "mobile"), ("request-b", "desktop")] {
        store
            .conn
            .execute(
                "INSERT INTO mobile_handovers(id,run_id,generation,device,target,state,expires,
                created,direction,device_epoch)
             VALUES(?1,'run-a',?2,'phone-a','/removed/workspace','pending',?3,?4,?5,9)",
                params![id, store.generation(), START + 300000, START, direction],
            )
            .unwrap();
    }
    store
}

fn offer() -> Value {
    json!({"id":"offer-a","decision":"withdraw","runId":"run-a",
        "targetDir":"/removed/workspace","deviceId":"phone-a","_deviceEpoch":9})
}

fn state(store: &OrchestrationStore, id: &str) -> String {
    store
        .conn
        .query_row(
            "SELECT state FROM mobile_handovers WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

fn withdraw(
    store: &mut OrchestrationStore,
    p: &Value,
    now: i64,
) -> Result<Value, OrchestrationError> {
    let human = AuthenticatedPrincipal::desktop_human("main", now);
    store.atomic(|s| {
        s.decide_mobile_handover(&human, p, now)
            .map(|(_, v, _, _)| v)
    })
}

#[test]
fn r1206_desktop_may_only_find_the_recipient_in_the_reviewed_direction() {
    let store = seed();
    for decision in [
        "accepted", "rejected", "withdraw", "offer", "revoked", "unknown",
    ] {
        for id in ["offer-a", "request-b"] {
            let value = store.mobile_handover_device(id, "run-a", decision).unwrap();
            let eligible = match decision {
                "accepted" | "rejected" => id == "request-b",
                "withdraw" => id == "offer-a",
                _ => false,
            };
            assert_eq!(
                value.as_deref(),
                eligible.then_some("phone-a"),
                "{id} {decision}"
            );
        }
    }
    assert!(
        store
            .mobile_handover_device("offer-a", "other", "withdraw")
            .unwrap()
            .is_none()
    );
}

#[test]
fn r1206_withdrawal_commits_a_redacted_event_and_blocks_a_late_phone_answer() {
    let mut store = seed();
    let receipt = withdraw(&mut store, &offer(), START + 1).unwrap();
    assert_eq!(
        receipt,
        json!({"id":"offer-a","runId":"run-a","direction":"mobile","state":"revoked"})
    );
    assert_eq!(state(&store, "offer-a"), "revoked");
    assert_eq!(state(&store, "request-b"), "pending");
    assert!(store.visible_handover("offer-a", "phone-a", 9));
    assert!(!store.visible_handover("offer-a", "phone-b", 9));
    assert!(!store.visible_handover("offer-a", "phone-a", 10));
    let event: String = store
        .conn
        .query_row(
            "SELECT projection_json FROM events WHERE entity_id='offer-a'
         AND event_type='mobile.handover.decided' AND revision=2",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&event).unwrap(), receipt);
    assert!(withdraw(&mut store, &offer(), START + 2).is_err());
    assert!(
        store
            .atomic(|s| s.decide_phone_handover(
                "phone-a",
                9,
                "run-a",
                "offer-a",
                "/removed/workspace",
                "rejected",
                START + 3
            ))
            .is_err()
    );
    assert_eq!(store.watermark_seq().unwrap(), 1);
    assert_eq!(state(&store, "offer-a"), "revoked");
}

#[test]
fn r1206_invalid_or_substituted_offer_never_withdraws_its_neighbor() {
    let mut store = seed();
    for (key, value) in [
        ("id", json!("request-b")),
        ("id", json!("next-offer")),
        ("runId", json!("run-b")),
        ("deviceId", json!("phone-b")),
        ("targetDir", json!("/replaced")),
        ("_deviceEpoch", json!(8)),
        ("direction", json!("mobile")),
        ("deviceId", Value::Null),
        ("id", Value::Null),
        ("targetDir", Value::Null),
        ("_deviceEpoch", Value::Null),
    ] {
        let mut changed = offer();
        changed[key] = value;
        assert!(withdraw(&mut store, &changed, START + 1).is_err(), "{key}");
    }
    for window in ["settings", "mobile", "detached", "main:other"] {
        let human = AuthenticatedPrincipal::desktop_human(window, START + 1);
        assert!(
            store
                .atomic(|s| s.decide_mobile_handover(&human, &offer(), START + 1))
                .is_err()
        );
    }
    assert_eq!(state(&store, "offer-a"), "pending");
    assert_eq!(state(&store, "request-b"), "pending");
    assert_eq!(store.watermark_seq().unwrap(), 0);
}

#[test]
fn r1206_no_rewriting_answered_expired_future_or_previous_generation_receipts() {
    for final_state in ["accepted", "rejected", "revoked", "expired"] {
        let mut store = seed();
        store
            .conn
            .execute(
                "UPDATE mobile_handovers SET state=?1 WHERE id='offer-a'",
                [final_state],
            )
            .unwrap();
        assert!(withdraw(&mut store, &offer(), START + 1).is_err());
        assert_eq!(state(&store, "offer-a"), final_state);
        assert_eq!(store.watermark_seq().unwrap(), 0);
    }
    let mut store = seed();
    for t in [START - 1, START + 300000, START + 300001] {
        assert!(withdraw(&mut store, &offer(), t).is_err());
    }
    store
        .conn
        .execute("UPDATE mobile_handovers SET generation='old'", [])
        .unwrap();
    assert!(withdraw(&mut store, &offer(), START + 1).is_err());
    assert!(
        store
            .mobile_handover_device("offer-a", "run-a", "withdraw")
            .unwrap()
            .is_none()
    );
    assert_eq!(state(&store, "offer-a"), "pending");
    assert_eq!(store.watermark_seq().unwrap(), 0);
}

#[test]
fn r1206_recorded_phone_rejection_wins_over_late_desktop_withdrawal() {
    let mut store = seed();
    let result = store
        .atomic(|s| {
            s.decide_phone_handover(
                "phone-a",
                9,
                "run-a",
                "offer-a",
                "/removed/workspace",
                "rejected",
                START + 1,
            )
        })
        .unwrap();
    assert_eq!(result["state"], "rejected");
    assert!(withdraw(&mut store, &offer(), START + 2).is_err());
    assert_eq!(state(&store, "offer-a"), "rejected");
    assert_eq!(store.watermark_seq().unwrap(), 1);
}

#[test]
fn r1206_a_failed_event_append_preserves_the_pending_offer_for_an_explicit_retry() {
    let mut store = seed();
    store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER reject_withdraw_event BEFORE INSERT ON events
          WHEN NEW.event_type='mobile.handover.decided'
          BEGIN SELECT RAISE(ABORT,'event unavailable'); END;",
        )
        .unwrap();
    assert!(withdraw(&mut store, &offer(), START + 1).is_err());
    assert_eq!(state(&store, "offer-a"), "pending");
    assert_eq!(store.watermark_seq().unwrap(), 0);
    store
        .conn
        .execute_batch("DROP TRIGGER reject_withdraw_event")
        .unwrap();
    assert_eq!(
        withdraw(&mut store, &offer(), START + 2).unwrap()["state"],
        "revoked"
    );
    assert_eq!(store.watermark_seq().unwrap(), 1);
}

const ORIGINAL: &str = "/removed/workspace";

fn recall(store: &mut OrchestrationStore, now: i64) -> Result<Value, OrchestrationError> {
    store.atomic(|s| s.withdraw_desktop_request("phone-a", 9, "run-a", "request-b", ORIGINAL, now))
}

#[test]
fn r2821_original_phone_can_withdraw_once_only_and_the_late_desktop_answer_loses() {
    let mut store = seed();
    let receipt = recall(&mut store, START).unwrap();
    assert_eq!(
        receipt,
        json!({"id":"request-b","runId":"run-a","direction":"desktop","state":"revoked"})
    );
    let event:String = store.conn.query_row(
        "SELECT projection_json FROM events WHERE event_type='mobile.handover.decided' AND revision=2 AND entity_id='request-b'",
        [], |row| row.get(0)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&event).unwrap(), receipt);
    assert_eq!(state(&store, "request-b"), "revoked");
    assert!(store.visible_handover("request-b", "phone-a", 9));
    assert!(!store.visible_handover("request-b", "phone-b", 9));
    assert!(!store.visible_handover("request-b", "phone-a", 10));
    let reject = json!({"id":"request-b","runId":"run-a","decision":"rejected","targetDir":ORIGINAL,"_deviceEpoch":9});
    assert!(withdraw(&mut store, &reject, START + 1).is_err());
    assert!(recall(&mut store, START + 2).is_err());
    assert_eq!(state(&store, "offer-a"), "pending");
    assert_eq!(state(&store, "request-b"), "revoked");
    assert_eq!(store.watermark_seq().unwrap(), 1);
}

#[test]
fn r2821_phone_cannot_withdraw_a_different_request_or_reuse_an_old_epoch() {
    let mut store = seed();
    for (device, epoch, run, id, target) in [
        ("phone-b", 9, "run-a", "request-b", ORIGINAL),
        ("phone-a", 8, "run-a", "request-b", ORIGINAL),
        ("phone-a", 10, "run-a", "request-b", ORIGINAL),
        ("phone-a", 9, "run-b", "request-b", ORIGINAL),
        ("phone-a", 9, "run-a", "offer-a", ORIGINAL),
        ("phone-a", 9, "run-a", "other", ORIGINAL),
        ("phone-a", 9, "run-a", "request-b", "/removed/other"),
    ] {
        assert!(
            store
                .atomic(|s| s.withdraw_desktop_request(device, epoch, run, id, target, START + 1))
                .is_err()
        );
    }
    for time in [START - 1, START + 300000, START + 300001] {
        assert!(recall(&mut store, time).is_err());
    }
    store
        .conn
        .execute(
            "UPDATE mobile_handovers SET generation='previous' WHERE id='request-b'",
            [],
        )
        .unwrap();
    assert!(recall(&mut store, START + 1).is_err());
    assert_eq!(state(&store, "offer-a"), "pending");
    assert_eq!(state(&store, "request-b"), "pending");
    assert_eq!(store.watermark_seq().unwrap(), 0);
}

#[test]
fn r2822_a_committed_desktop_decision_is_final_even_when_the_phone_disconnected() {
    for decision in ["accepted", "rejected"] {
        let mut store = seed();
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let path = root.to_str().unwrap();
        store
            .conn
            .execute("UPDATE runs SET pinned_repo_root=?1", [path])
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE mobile_handovers SET target=?1 WHERE id='request-b'",
                [path],
            )
            .unwrap();
        let p = json!({"id":"request-b","runId":"run-a","targetDir":path,"_deviceEpoch":9,"decision":decision});
        assert_eq!(
            withdraw(&mut store, &p, START + 1).unwrap()["state"],
            decision
        );
        assert!(
            store
                .atomic(|s| s.withdraw_desktop_request(
                    "phone-a",
                    9,
                    "run-a",
                    "request-b",
                    path,
                    START + 2
                ))
                .is_err()
        );
        assert_eq!(state(&store, "request-b"), decision);
        assert_eq!(store.watermark_seq().unwrap(), 1);
    }
}

#[test]
fn r2822_failed_phone_recall_rolls_back_and_can_be_explicitly_retried() {
    let mut store = seed();
    store
        .conn
        .execute_batch(
            "CREATE TEMP TRIGGER block_recall BEFORE INSERT ON events
        BEGIN SELECT RAISE(ABORT,'event unavailable'); END;",
        )
        .unwrap();
    assert!(recall(&mut store, START + 1).is_err());
    assert_eq!(state(&store, "request-b"), "pending");
    assert_eq!(store.watermark_seq().unwrap(), 0);
    store
        .conn
        .execute_batch("DROP TRIGGER block_recall")
        .unwrap();
    assert_eq!(
        recall(&mut store, START + 299999).unwrap()["state"],
        "revoked"
    );
    assert_eq!(store.watermark_seq().unwrap(), 1);
}

#[test]
fn r2822_reconnect_reuses_only_the_exact_pending_request_without_renewing_it() {
    let mut store = seed();
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    let path = root.to_str().unwrap();
    store
        .conn
        .execute("DELETE FROM mobile_handovers", [])
        .unwrap();
    store
        .conn
        .execute("UPDATE runs SET pinned_repo_root=?1", [path])
        .unwrap();
    let ask = |s: &mut OrchestrationStore, when| {
        s.atomic(|s| s.request_mobile_handover("phone-a", 9, "run-a", &root, when))
    };
    let id = ask(&mut store, START).unwrap();
    assert_eq!(ask(&mut store, START + 40).unwrap(), id);
    assert!(ask(&mut store, START - 1).is_err());
    store
        .conn
        .execute("UPDATE mobile_handovers SET target=?1", [ORIGINAL])
        .unwrap();
    assert!(ask(&mut store, START + 41).is_err());
    assert_eq!(store.watermark_seq().unwrap(), 1);
    store
        .conn
        .execute("UPDATE mobile_handovers SET target=?1", [path])
        .unwrap();
    let next = ask(&mut store, START + 300000).unwrap();
    assert_ne!(id, next);
    assert!(
        store
            .atomic(|s| s.withdraw_desktop_request(
                "phone-a",
                9,
                "run-a",
                &id,
                path,
                START + 300001
            ))
            .is_err()
    );
    assert_eq!(state(&store, &next), "pending");
    assert_eq!(store.watermark_seq().unwrap(), 2);
}
