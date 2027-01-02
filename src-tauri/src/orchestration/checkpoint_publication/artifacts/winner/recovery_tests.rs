//! State-machine tests for an owner's decision to close an interrupted save.
//! Git's real verify-only lock is exercised separately with a disposable repo.
use super::*;

#[test]
fn only_an_expired_single_pending_audit_can_be_closed_and_never_replayed() {
    let mut s = store();
    let slot = slot();
    assert!(slot.interrupted(&s, 60_100).is_err());
    let prior = s.atomic(|s| slot.reserve(s, 100)).unwrap();
    let id = audits(&s)[0].0.clone();
    for now in [99, 100, 60_099] {
        assert!(slot.interrupted(&s, now).is_err());
        assert!(s.atomic(|s| slot.close_absent(s, &prior, now)).is_err());
    }
    assert_eq!(slot.interrupted(&s, 60_100).unwrap(), prior);
    assert!(slot.close_absent(&s, &prior, 60_100).is_err());
    s.atomic(|s| slot.close_absent(s, &prior, 60_100)).unwrap();
    assert!(slot.load(&s).unwrap().is_none());
    assert_eq!(
        audits(&s),
        [
            (id.clone(), "pending".into()),
            (id, "absenceConfirmed".into())
        ]
    );
    let fresh = s.atomic(|s| slot.reserve(s, 60_101)).unwrap();
    assert_ne!(fresh, prior);
    assert!(s.atomic(|s| slot.close_absent(s, &prior, 121_000)).is_err());
    assert!(s.atomic(|s| slot.confirm(s, prior, 121_000)).is_err());
    s.atomic(|s| slot.confirm(s, fresh, 60_102)).unwrap();
    assert!(slot.interrupted(&s, 121_000).is_err());
}

#[test]
fn missing_duplicate_foreign_or_acknowledged_audit_never_permits_absence_settlement() {
    for damage in [
        "DELETE FROM audit_log",
        "UPDATE audit_log SET actor='other'",
        "UPDATE audit_log SET decision='other'",
        "UPDATE audit_log SET policy='other'",
        "UPDATE audit_log SET created_at=99",
        "UPDATE audit_log SET result='saved'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log",
    ] {
        let mut s = store();
        let slot = slot();
        let pending = s.atomic(|s| slot.reserve(s, 100)).unwrap();
        s.conn.execute_batch(damage).unwrap();
        assert!(slot.interrupted(&s, 60_100).is_err(), "{damage}");
        assert!(
            s.atomic(|s| slot.close_absent(s, &pending, 60_100))
                .is_err()
        );
        assert_eq!(slot.load(&s).unwrap().as_ref(), Some(&pending));
    }
}

#[test]
fn another_real_same_time_operation_cannot_settle_this_slot_or_replace_its_origin() {
    let mut s = store();
    let one = slot();
    let two = Slot::new("d-2", "a".repeat(64)).unwrap();
    let original = s.atomic(|s| one.reserve(s, 10)).unwrap();
    s.atomic(|s| two.reserve(s, 10)).unwrap();
    let swapped = audits(&s)[1].0.clone();
    let key = "race.commit.v1.d-1";
    let before = read(&s, key).unwrap().unwrap();
    s.conn
        .execute(
            "UPDATE settings SET value_json=json_set(value_json,'$.operation',?1)
                    WHERE key=?2",
            params![swapped, key],
        )
        .unwrap();
    assert!(one.interrupted(&s, 90_000).is_err());
    assert_eq!(
        one.observed_status(&s, one.load(&s).unwrap().as_ref(), Ok(true))
            .unwrap(),
        "uncertain",
        "an externally exact ref cannot repair corrupt or closed intent"
    );
    assert!(
        s.atomic(|s| one.close_absent(s, &original, 90_000))
            .is_err()
    );
    assert!(two.interrupted(&s, 90_000).is_ok());
    write(&s, key, &before, 10).unwrap();
    assert_eq!(one.interrupted(&s, 90_000).unwrap(), original);
    let witness_key = format!("race.commit.v1.@origin.{}", audits(&s)[0].0);
    let witness = read(&s, &witness_key).unwrap().unwrap();
    s.atomic(|s| one.close_absent(s, &original, 90_000))
        .unwrap();
    assert_eq!(read(&s, &witness_key).unwrap().as_ref(), Some(&witness));
    // Even restoring the exact old receipt cannot reopen a closed operation.
    write(&s, key, &before, 10).unwrap();
    assert!(one.interrupted(&s, 90_000).is_err());
    assert_eq!(
        one.observed_status(&s, one.load(&s).unwrap().as_ref(), Ok(true))
            .unwrap(),
        "uncertain",
        "an externally exact ref cannot repair corrupt or closed intent"
    );
}

#[test]
fn absent_or_corrupt_origin_never_synthesizes_permission_for_legacy_intents() {
    for damage in [
        "DELETE FROM settings WHERE key LIKE 'race.commit.v1.@origin.%'",
        "UPDATE settings SET value_json='{}' WHERE key LIKE 'race.commit.v1.@origin.%'",
    ] {
        let mut s = store();
        let slot = slot();
        let old = s.atomic(|s| slot.reserve(s, 10)).unwrap();
        s.conn.execute_batch(damage).unwrap();
        assert!(slot.interrupted(&s, 95_000).is_err());
        assert_eq!(
            slot.observed_status(&s, Some(&old), Ok(true)).unwrap(),
            "uncertain"
        );
        assert!(s.atomic(|s| slot.close_absent(s, &old, 95_000)).is_err());
        assert_eq!(slot.load(&s).unwrap().as_ref(), Some(&old));
    }
}

#[test]
fn failed_absence_audit_rolls_back_deletion_with_original_assertions_intact() {
    let mut s = store();
    let slot = slot();
    let pending = s.atomic(|s| slot.reserve(s, 100)).unwrap();
    s.conn.execute_batch("CREATE TRIGGER deny_absence BEFORE INSERT ON audit_log
                          WHEN NEW.result='absenceConfirmed' BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
    assert!(
        s.atomic(|s| slot.close_absent(s, &pending, 60_100))
            .is_err()
    );
    assert_eq!(slot.interrupted(&s, 60_100).unwrap(), pending);
    assert_eq!(audits(&s).len(), 1);
}

#[test]
fn a_recovery_ticket_is_not_a_save_ticket_or_authority_for_another_interruption() {
    let mut s = store();
    let slot = slot();
    let prior = s.atomic(|s| slot.reserve(s, 100)).unwrap();
    let scope = "owner-run-ledger-scope";
    let recovery = digest(&("race.commit.v1.reconcile-absence", scope, &prior)).unwrap();
    let proof = WinnerReview::issue(recovery.clone(), 60_100).unwrap();
    assert!(proof.current(&recovery, 60_101).is_ok());
    assert!(proof.current(scope, 60_101).is_err());
    assert!(
        WinnerReview::issue(scope.into(), 60_100)
            .unwrap()
            .current(&recovery, 60_101)
            .is_err()
    );
    s.atomic(|s| slot.close_absent(s, &prior, 60_100)).unwrap();
    let next = s.atomic(|s| slot.reserve(s, 60_102)).unwrap();
    let newer = digest(&("race.commit.v1.reconcile-absence", scope, &next)).unwrap();
    assert!(proof.current(&newer, 60_103).is_err());
}

#[test]
fn recovery_wire_requires_target_and_explicit_confirmation_without_caller_defined_refs() {
    let original = json!({"generation":"g","runId":"r","command":{
        "type":"reviewWinnerRecovery","againstRunBase":"main","object":"a".repeat(40),
        "target":{"subscriptionId":"owner","raceId":"race","taskId":"t","revision":"1","dispatchId":"d","eventSeq":"3"}
    }});
    let accept = |v| {
        serde_json::from_value::<Request>(v).is_ok_and(|r| {
            matches!(
                r.command,
                Action::ReviewWinnerRecovery { .. }
                    | Action::ConfirmWinnerRecovery {
                        confirmed: true,
                        ..
                    }
            )
        })
    };
    assert!(accept(original.clone()));
    let mut confirmation = original.clone();
    confirmation["command"]["type"] = json!("confirmWinnerRecovery");
    assert!(!accept(confirmation.clone()));
    confirmation["command"]["review"] = json!(Uuid::new_v4().to_string());
    confirmation["command"]["confirmed"] = json!(false);
    assert!(!accept(confirmation.clone()));
    confirmation["command"]["confirmed"] = json!(true);
    assert!(accept(confirmation.clone()));
    for key in [
        "branch",
        "reference",
        "repository",
        "operation",
        "force",
        "merge",
        "retry",
    ] {
        for mut req in [original.clone(), confirmation.clone()] {
            req["command"][key] = json!("not-an-option");
            assert!(!accept(req), "{key}");
        }
    }
}

#[test]
fn result_check_requires_the_exact_witness_and_both_acknowledged_audit_rows() {
    let mut s = store();
    let slot = slot();
    let pending = s.atomic(|s| slot.reserve(s, 10)).unwrap();
    assert_eq!(slot.proven(&s).unwrap(), pending);
    s.atomic(|s| slot.confirm(s, pending, 11)).unwrap();
    assert_eq!(Some(slot.proven(&s).unwrap()), slot.load(&s).unwrap());
    for damage in ["UPDATE audit_log SET created_at=10 WHERE result='saved'",
                   "UPDATE audit_log SET actor='other' WHERE result='saved'",
                   "DELETE FROM audit_log WHERE result='pending'",
                   "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                    SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE result='saved'"] {
        s.conn.execute_batch("SAVEPOINT fixture").unwrap();
        s.conn.execute_batch(damage).unwrap();
        assert!(slot.proven(&s).is_err(),"{damage}");
        s.conn.execute_batch("ROLLBACK TO fixture; RELEASE fixture").unwrap();
    }
}

#[test]
fn direct_save_cannot_acknowledge_a_missing_origin_or_ambiguous_inserted_audit() {
    let mut s = store();
    let slot = slot();
    s.conn
        .execute_batch(
            "CREATE TRIGGER contradict AFTER INSERT ON audit_log
        WHEN NEW.result='pending' BEGIN
        INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        VALUES(NEW.operation_id,NEW.actor,NEW.policy,NEW.decision,'unexpected',NEW.created_at);
        END;",
        )
        .unwrap();
    assert!(s.atomic(|s| slot.reserve(s, 10)).is_err());
    assert!(slot.load(&s).unwrap().is_none());
    assert!(audits(&s).is_empty());
    s.conn.execute_batch("DROP TRIGGER contradict").unwrap();
    let pending = s.atomic(|s| slot.reserve(s, 10)).unwrap();
    let original = slot.load(&s).unwrap();
    s.conn
        .execute_batch("DELETE FROM settings WHERE key LIKE 'race.commit.v1.@origin.%'")
        .unwrap();
    assert!(s.atomic(|s| slot.confirm(s, pending, 11)).is_err());
    assert_eq!(slot.load(&s).unwrap(), original);
    assert_eq!(audits(&s).len(), 1);
}

#[test]
fn result_verification_accepts_no_mutation_or_caller_supplied_tip() {
    let msg = json!({"generation":"g","runId":"r","command":{"type":"checkWinnerBranchResult",
        "againstRunBase":"original","target":{"subscriptionId":"owner","raceId":"r","taskId":"t",
        "revision":"1","dispatchId":"d","eventSeq":"7"}}});
    let valid = |m| {
        serde_json::from_value::<Request>(m)
            .is_ok_and(|x| matches!(x.command, Action::CheckWinnerBranchResult { .. }))
    };
    assert!(valid(msg.clone()));
    for key in [
        "tip",
        "object",
        "branch",
        "reference",
        "merge",
        "confirmed",
        "review",
        "force",
        "retry",
    ] {
        let mut bad = msg.clone();
        bad["command"][key] = json!(true);
        assert!(!valid(bad), "{key}");
    }
}
