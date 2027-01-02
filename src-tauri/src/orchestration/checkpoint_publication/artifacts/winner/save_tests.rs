//! In-memory authority and receipt tests. No checkout, subprocess or IPC.
use super::*;

impl WinnerReview {
    pub(in crate::orchestration) fn pending_for_test() -> Self {
        Self::issue("isolated".into(), 100).unwrap()
    }
}

#[test]
fn r2891_preview_is_single_use_and_expires_on_either_clock() {
    assert!(WinnerReview::issue("a".into(), 0).is_err());
    assert!(WinnerReview::issue("a".into(), i64::MAX).is_err());
    let mut pending = Some(WinnerReview::issue("first".into(), 100).unwrap());
    let earlier = pending.as_ref().unwrap().id.clone();
    let mut fresh = WinnerReview::issue("second".into(), 200).unwrap();
    let current = fresh.id.clone();
    assert_ne!(earlier, current);
    assert!(fresh.current("first", 200).is_err());
    assert!(fresh.current("second", 199).is_err());
    assert!(fresh.current("second", 200).is_ok());
    assert!(fresh.current("second", 60_199).is_ok());
    assert!(fresh.current("second", 60_200).is_err());
    fresh.start = Instant::now() - Duration::from_secs(61);
    pending.replace(fresh);
    assert!(WinnerReview::take(&mut pending, &earlier).is_err());
    assert!(WinnerReview::take(&mut pending, "").is_err());
    let ticket = WinnerReview::take(&mut pending, &current).unwrap();
    assert!(ticket.current("second", 200).is_err());
    assert!(WinnerReview::take(&mut pending, &current).is_err());
}

fn store() -> OrchestrationStore {
    OrchestrationStore::open_in_memory("winner-save").unwrap()
}

fn slot() -> Slot {
    Slot::new("d-1", "a".repeat(64)).unwrap()
}

fn audits(s: &OrchestrationStore) -> Vec<(String, String)> {
    s.conn
        .prepare(
            "SELECT operation_id,result FROM audit_log WHERE policy='race.commit.v1'
         AND actor='desktop:main' AND decision='ownerConfirmed' ORDER BY id",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn r2892_only_a_matching_reservation_and_the_exact_ref_can_prove_current_presence() {
    let mut s = store();
    let slot = slot();
    assert_eq!(receipt::status(None, Ok(false)), "absent");
    assert_eq!(receipt::status(None, Ok(true)), "uncertain");
    assert_eq!(receipt::status(None, Err(changed())), "uncertain");
    assert!(slot.reserve(&s, 1).is_err());
    assert!(slot.load(&s).unwrap().is_none());
    let pending = s.atomic(|s| slot.reserve(s, 20)).unwrap();
    let id = audits(&s)[0].0.clone();
    assert!(valid_token(&id));
    assert_eq!(audits(&s), [(id.clone(), "pending".into())]);
    for _ in 0..2 {
        // No resubmission while the writer is running or after losing the acknowledgement.
        assert!(s.atomic(|s| slot.reserve(s, 21)).is_err());
        let read = slot.load(&s).unwrap();
        assert_eq!(read.as_ref(), Some(&pending));
        assert_eq!(receipt::status(read.as_ref(), Ok(true)), "saved");
        assert_eq!(receipt::status(read.as_ref(), Ok(false)), "uncertain");
        assert_eq!(receipt::status(read.as_ref(), Err(changed())), "uncertain");
    }
    assert!(
        s.atomic(|s| slot.confirm(s, slot.load(s)?.unwrap(), 19))
            .is_err()
    );
    s.atomic(|s| slot.confirm(s, pending, 22)).unwrap();
    let saved = slot.load(&s).unwrap().unwrap();
    assert_eq!(receipt::status(Some(&saved), Ok(false)), "uncertain");
    assert_eq!(receipt::status(Some(&saved), Ok(true)), "saved");
    assert!(s.atomic(|s| slot.confirm(s, saved, 23)).is_err());
    assert!(s.atomic(|s| slot.reserve(s, 24)).is_err());
    assert_eq!(
        audits(&s),
        [(id.clone(), "pending".into()), (id, "saved".into())]
    );
}

#[test]
fn r2893_receipts_do_not_cross_targets_and_bad_evidence_cannot_reopen_a_slot() {
    assert!(Slot::new("../d-1", "a".repeat(64)).is_err());
    assert!(Slot::new("d-1", "0".repeat(64)).is_err());
    assert!(Slot::new("d-1", "a".repeat(40)).is_err());
    for change in [
        "json_set(value_json,'$.binding','other')",
        "json_set(value_json,'$.operation','wrong')",
        "json_set(value_json,'$.started',0)",
        "json_set(value_json,'$.saved',19)",
        "json_set(value_json,'$.path','/not-allowed')",
        "'{}'",
    ] {
        let mut s = store();
        let slot = slot();
        let pending = s.atomic(|s| slot.reserve(s, 20)).unwrap();
        let other = Slot::new("d-1", "b".repeat(64)).unwrap();
        assert!(other.load(&s).is_err());
        assert!(s.atomic(|s| other.reserve(s, 21)).is_err());
        assert!(
            Slot::new("d-2", "a".repeat(64))
                .unwrap()
                .load(&s)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            s.conn
                .execute(
                    &format!(
                        "UPDATE settings SET value_json={change} WHERE key='race.commit.v1.d-1'"
                    ),
                    []
                )
                .unwrap(),
            1
        );
        assert!(slot.load(&s).is_err(), "{change}");
        assert!(s.atomic(|s| slot.reserve(s, 22)).is_err());
        assert!(s.atomic(|s| slot.confirm(s, pending, 23)).is_err());
        assert_eq!(audits(&s).len(), 1);
    }
}

#[test]
fn r2894_sql_failure_preserves_the_last_durable_boundary() {
    let mut s = store();
    let slot = slot();
    let deny = "CREATE TRIGGER deny_candidate BEFORE INSERT ON audit_log
                WHEN NEW.policy='race.commit.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;";
    s.conn.execute_batch(deny).unwrap();
    assert!(s.atomic(|s| slot.reserve(s, 12)).is_err());
    assert!(slot.load(&s).unwrap().is_none());
    assert!(audits(&s).is_empty());
    s.conn
        .execute_batch("DROP TRIGGER deny_candidate;")
        .unwrap();
    let pending = s.atomic(|s| slot.reserve(s, 13)).unwrap();
    let original = slot.load(&s).unwrap();
    s.conn.execute_batch(deny).unwrap();
    assert!(s.atomic(|s| slot.confirm(s, pending, 14)).is_err());
    assert_eq!(slot.load(&s).unwrap(), original);
    assert_eq!(audits(&s).len(), 1);
    assert_eq!(receipt::status(original.as_ref(), Ok(true)), "saved");
}

#[test]
fn r2895_no_repository_author_or_destination_can_be_supplied_on_the_wire() {
    let request = json!({"generation":"g","runId":"r","command":{
        "type":"saveWinnerCommit","againstRunBase":"main","object":"f".repeat(40),
        "review":Uuid::new_v4().to_string(),"confirmed":true,
        "target":{"subscriptionId":"main-1","raceId":"race-1","taskId":"t","revision":"1",
            "dispatchId":"d","eventSeq":"9"}
    }});
    let accepts = |value| {
        serde_json::from_value::<Request>(value).is_ok_and(|r| {
            matches!(
                r.command,
                Action::SaveWinnerCommit {
                    confirmed: true,
                    ..
                }
            )
        })
    };
    assert!(accepts(request.clone()));
    for key in [
        "repository",
        "reference",
        "author",
        "parent",
        "tree",
        "message",
        "force",
        "merge",
    ] {
        let mut changed = request.clone();
        changed["command"][key] = json!("override");
        assert!(!accepts(changed), "{key}");
    }
    for key in ["target", "againstRunBase", "object", "review", "confirmed"] {
        let mut changed = request.clone();
        changed["command"].as_object_mut().unwrap().remove(key);
        assert!(!accepts(changed), "{key}");
    }
    let mut changed = request.clone();
    changed["command"]["confirmed"] = json!(false);
    assert!(!accepts(changed));
    for name in ["checkWinnerCommit", "reviewWinnerCommit"] {
        let mut changed = request.clone();
        changed["command"]["type"] = json!(name);
        assert!(serde_json::from_value::<Request>(changed.clone()).is_err());
        let command = changed["command"].as_object_mut().unwrap();
        command.remove("review");
        command.remove("confirmed");
        if name == "checkWinnerCommit" {
            command.remove("object");
        }
        assert!(serde_json::from_value::<Request>(changed).is_ok());
    }
}

#[path = "recovery_tests.rs"]
mod interrupted;

#[path = "recovery_fencing_tests.rs"]
mod recovery_fencing;
