//! The process seam is supplied in memory. The writer, effects, audit,
//! backup, startup fencing and slot transactions are production code.
use super::*;
use crate::orchestration::adapters::LivenessState;

fn proof(code: i32) -> ProcessExitProof {
    ProcessExitProof {
        pid: Some(101),
        exit_code: Some(code),
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
    }
}

fn live() -> Fixture {
    let f = Fixture::with_config(false, config("aider"), Some(20));
    let view = f.inspect();
    assert_eq!(
        f.call("main", decide(&view, "send")).unwrap()["status"],
        "written"
    );
    {
        let mut panel = f.session.panel.lock().unwrap();
        panel
            .screen
            .push("isolated output 一\n".as_bytes())
            .unwrap();
        panel.master.take();
    }
    f
}

fn ended(code: i32) -> Fixture {
    let f = live();
    assert!(exit_record::publish(&f.session, proof(code)).unwrap());
    let view = f.inspect();
    assert_eq!(view["status"], "exited");
    assert_eq!(view["exitCode"], code);
    assert!(view["text"].as_str().unwrap().contains("isolated output"));
    f
}

fn reopen(f: Fixture, generation: &str) -> (tempfile::TempDir, OrchestrationStore) {
    let Fixture {
        _root,
        owner,
        session,
        ..
    } = f;
    drop(session);
    drop(owner);
    let s = OrchestrationStore::open(&_root.path().join("orchestration.db"), generation).unwrap();
    (_root, s)
}

fn view(s: &OrchestrationStore) -> Value {
    s.build_snapshot_for_window("reopened".into(), "main", true)
        .unwrap()
        .tasks[0]
        .clone()
}

fn integer(s: &OrchestrationStore, query: &str) -> i64 {
    s.conn.query_row(query, [], |r| r.get(0)).unwrap()
}

fn unresolved(s: &OrchestrationStore) {
    let row = view(s);
    assert_eq!(row["state"], "failed");
    assert_eq!(row["dispatchState"], "fenced");
    assert_eq!(row["failureReason"], "EXIT_UNVERIFIED");
    assert_eq!(row["slotHeld"], true);
    assert!(row.get("ptyInterruptedExit").is_none());
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert_eq!(integer(s, "SELECT COUNT(*) FROM fenced_dispatch_exits"), 0);
    assert_eq!(
        integer(
            s,
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'pty.exit.v1.*' OR key GLOB 'pty.interrupted.v1.*'"
        ),
        0
    );
}

#[test]
fn r571_unreported_exit_reclaims_only_the_original_slot_and_retains_unknown_spending() {
    let f = ended(0);
    let id = f.session.dispatch.clone();
    let task = f.session.task.clone();
    let bytes = f.inspect()["bytes"].clone();
    let writes = f.memory.writes.clone();
    {
        let s = f.owner.store_guard().unwrap();
        assert_eq!(s.active_slot_count().unwrap(), 1);
        assert!(view(&s).get("ptyInterruptedExit").is_none());
        let raw: String = s
            .conn
            .query_row(
                "SELECT value_json FROM settings WHERE key GLOB 'pty.exit.v1.*'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        for text in [
            PROMPT,
            "isolated output",
            "local-session",
            "/opt/",
            "ready",
            "lease-",
        ] {
            assert!(!raw.contains(text), "{text}");
        }
    }
    let (root, mut s) = reopen(f, "g");
    let row = view(&s);
    assert_eq!(row["state"], "failed");
    assert_eq!(row["dispatchState"], "fenced");
    assert_eq!(row["slotHeld"], false);
    assert_eq!(row["retryBlocked"], true);
    assert_eq!(row["failureReason"], "PTY_REVIEW_INTERRUPTED");
    let notice = &row["ptyInterruptedExit"];
    assert_eq!(notice["report"], "pending");
    assert_eq!(notice["exitCode"], 0);
    assert_eq!(notice["bytes"], bytes);
    assert_eq!(notice["writtenCount"], 1);
    assert_eq!(notice["dispatchId"], id);
    assert_eq!(notice["taskId"], task);
    assert_eq!(s.active_slot_count().unwrap(), 0);
    assert!(s.has_fenced_exit_proof(&id).unwrap());
    assert_eq!(
        integer(&s, "SELECT COUNT(*) FROM grants WHERE revoked_at IS NULL"),
        0
    );
    assert_eq!(
        integer(
            &s,
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'pty.exit.v1.*'"
        ),
        0
    );
    assert_eq!(
        integer(
            &s,
            "SELECT COUNT(*) FROM budget_reservations WHERE state='unknown' AND reserved_nano='10'"
        ),
        1
    );
    assert_eq!(
        integer(
            &s,
            "SELECT COUNT(*) FROM effects WHERE kind='pty.input' AND state='confirmed'"
        ),
        1
    );
    assert!(s.retry_task(&task, now_ms()).is_err());
    assert_eq!(writes.lock().unwrap().as_slice(), [PROMPT]);
    drop(s);
    let second = OrchestrationStore::open(&root.path().join("orchestration.db"), "g").unwrap();
    assert_eq!(&view(&second)["ptyInterruptedExit"], notice);
    assert_eq!(
        integer(
            &second,
            "SELECT count(*) FROM events WHERE event_type='pty.exit_recovered'"
        ),
        1
    );
    assert_eq!(
        integer(
            &second,
            "SELECT count(*) FROM events WHERE event_type='dispatch.fenced_exit_confirmed'"
        ),
        1
    );
}

#[test]
fn r571_an_interrupted_owner_report_is_distinct_from_successful_task_settlement() {
    for (code, action, reported) in [
        (0, "accept", "accepted"),
        (0, "fail", "failed"),
        (15, "fail", "failed"),
    ] {
        let f = ended(code);
        let done = f.inspect();
        assert_eq!(
            f.call("main", decide(&done, action)).unwrap()["status"],
            "reportAccepted"
        );
        let (_root, s) = reopen(f, "g");
        let row = view(&s);
        assert_eq!(row["ptyInterruptedExit"]["report"], reported);
        assert_eq!(row["ptyInterruptedExit"]["exitCode"], code);
        assert_eq!(row["state"], "failed");
        assert_eq!(row["dispatchState"], "fenced");
        assert_eq!(s.active_slot_count().unwrap(), 0);
        assert_eq!(
            integer(
                &s,
                "SELECT COUNT(*) FROM events WHERE event_type='dispatch.settled'"
            ),
            0
        );
        assert_eq!(
            integer(
                &s,
                "SELECT COUNT(*) FROM budget_reservations WHERE state='unknown'"
            ),
            1
        );
    }
}

#[test]
fn r571_process_owner_and_final_drain_are_mandatory_before_recording_an_exit() {
    let f = Fixture::new(false);
    assert!(exit_record::publish(&f.session, proof(0)).is_err());
    f.session.panel.lock().unwrap().master.take();
    for n in 0..6 {
        let mut p = proof(0);
        match n {
            0 => p.pid = None,
            1 => p.pid = Some(0),
            2 => p.confirmed_exited = false,
            3 => p.liveness = LivenessState::Unverifiable,
            4 => p.exit_code = None,
            _ => p.exit_code = Some(-1),
        }
        assert!(exit_record::publish(&f.session, p).is_err());
    }
    f.session.panel.lock().unwrap().delivery = Delivery::Sending;
    assert!(!exit_record::publish(&f.session, proof(0)).unwrap());
    assert!(f.session.panel.lock().unwrap().exit.is_none());
    f.session.panel.lock().unwrap().delivery = Delivery::Waiting;
    assert!(exit_record::publish(&f.session, proof(9)).unwrap());
    assert!(exit_record::publish(&f.session, proof(0)).is_err());
    let (_root, s) = reopen(f, "g");
    let row = view(&s);
    assert_eq!(row["ptyInterruptedExit"]["exitCode"], 9);
    assert_eq!(row["ptyInterruptedExit"]["writtenCount"], 0);
    assert_eq!(row["ptyInterruptedExit"]["report"], "pending");
}

#[test]
fn r571_an_unknown_or_unverified_write_cannot_later_become_a_restart_receipt() {
    let f = Fixture::new(true);
    let view = f.inspect();
    assert_eq!(
        f.call("main", decide(&view, "send")).unwrap()["status"],
        "unknown"
    );
    f.session.panel.lock().unwrap().master.take();
    assert!(exit_record::publish(&f.session, proof(0)).unwrap());
    assert_eq!(f.inspect()["canAccept"], false);
    let (_root, s) = reopen(f, "g");
    unresolved(&s);
    let f = live();
    f.owner.leases.revoke_for_dispatch(&f.session.dispatch);
    assert!(exit_record::publish(&f.session, proof(0)).is_err());
    let (_root, s) = reopen(f, "g");
    unresolved(&s);
    let f = live();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(exit_record::publish(&f.session, proof(0)).is_err());
}

#[test]
fn r571_replaced_scope_input_audit_actor_or_event_uses_the_original_unverified_fence() {
    for mutation in [
        "UPDATE settings SET value_json='broken' WHERE key GLOB 'pty.exit.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.proof.pid',222) WHERE key GLOB 'pty.exit.v1.*'",
        "UPDATE settings SET updated_at=0 WHERE key GLOB 'pty.exit.v1.*'",
        "UPDATE settings SET value_json='null' WHERE key GLOB 'pty.plan.v1.*'",
        "UPDATE events SET projection_json='{}' WHERE event_type='pty.exit_observed'",
        "DELETE FROM events WHERE event_type='pty.exit_observed'",
        "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.claimed'",
        "UPDATE dispatches SET epoch=epoch+1",
        "UPDATE tasks SET revision=revision+1",
        "UPDATE tasks SET requested_scope_json='[]'",
        "UPDATE grants SET destinations_json='[]'",
        "UPDATE audit_log SET result='lost' WHERE policy='pty.input.once.v2'",
        "UPDATE effects SET request_id='other' WHERE kind='pty.input'",
    ] {
        let f = ended(0);
        assert_eq!(
            f.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(mutation, [])
                .unwrap(),
            1,
            "{mutation}"
        );
        let (_root, s) = reopen(f, "g");
        unresolved(&s);
    }
}

#[test]
fn r571_a_corrupt_or_partial_human_decision_cannot_turn_into_a_recorded_report() {
    for mutation in [
        "UPDATE dispatches SET outcome='failed'",
        "UPDATE dispatches SET evidence_refs_json='[]'",
        "DELETE FROM events WHERE event_type='dispatch.stopping'",
        "UPDATE events SET projection_json='{}' WHERE event_type='pty.reviewed'",
        "UPDATE events SET revision=revision+1 WHERE event_type='pty.reviewed'",
        "UPDATE events SET created_at=0 WHERE event_type='dispatch.stopping'",
    ] {
        let f = ended(0);
        f.call("main", decide(&f.inspect(), "accept")).unwrap();
        assert_eq!(
            f.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(mutation, [])
                .unwrap(),
            1
        );
        let (_root, s) = reopen(f, "g");
        unresolved(&s);
    }
}

#[test]
fn r571_a_failed_recovery_write_keeps_the_slot_held_without_a_partial_success_record() {
    let f = ended(0);
    f.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER interrupt_exit BEFORE INSERT ON events WHEN NEW.event_type='pty.exit_recovered'
         BEGIN SELECT RAISE(ABORT,'interrupted'); END;").unwrap();
    let (_root, s) = reopen(f, "g");
    unresolved(&s);
    assert_eq!(
        integer(
            &s,
            "SELECT COUNT(*) FROM events WHERE event_type='dispatch.fenced_exit_confirmed'"
        ),
        0
    );
    assert_eq!(
        integer(
            &s,
            "SELECT COUNT(*) FROM events WHERE event_type='dispatch.fenced'"
        ),
        1
    );
}

#[test]
fn r571_failed_observation_commit_cannot_publish_a_final_panel_or_a_restart_proof() {
    let f = live();
    f.owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER stop_exit BEFORE INSERT ON events WHEN NEW.event_type='pty.exit_observed'
         BEGIN SELECT RAISE(ABORT,'interrupted'); END;").unwrap();
    assert!(exit_record::publish(&f.session, proof(0)).is_err());
    assert!(f.session.panel.lock().unwrap().exit.is_none());
    let (_root, s) = reopen(f, "g");
    unresolved(&s);
}

#[test]
fn r571_backup_restore_and_generation_changes_never_inherit_exit_authority() {
    let f = ended(0);
    let copy = f._root.path().join("sanitized.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let backup = OrchestrationStore::open(&copy, "g").unwrap();
    assert!(view(&backup).get("ptyInterruptedExit").is_none());
    assert_eq!(
        integer(
            &backup,
            "SELECT count(*) FROM settings WHERE key GLOB 'pty.*'"
        ),
        0
    );
    assert_eq!(
        integer(&backup, "SELECT count(*) FROM fenced_dispatch_exits"),
        0
    );
    drop(backup);
    let (_root, s) = reopen(f, "other-profile");
    unresolved(&s);
}

#[test]
fn r571_only_the_same_main_writer_can_project_an_intact_interruption() {
    let (root, s) = reopen(ended(0), "g");
    let notice = view(&s)["ptyInterruptedExit"].clone();
    assert_eq!(notice.as_object().unwrap().len(), 12);
    for needle in [
        PROMPT,
        "isolated output",
        "pid",
        "review:",
        "/opt/",
        "lease-",
        "local-session",
    ] {
        assert!(!notice.to_string().contains(needle));
    }
    for (window, allowed) in [("main", false), ("other", true), ("other", false)] {
        let rows = s
            .build_snapshot_for_window("s".into(), window, allowed)
            .unwrap()
            .tasks;
        assert!(rows[0].get("ptyInterruptedExit").is_none());
    }
    let backup = root.path().join("after.db");
    s.backup_to_path(&backup).unwrap();
    let copy = OrchestrationStore::open(&backup, "g").unwrap();
    assert!(view(&copy).get("ptyInterruptedExit").is_none());
    s.conn.execute("UPDATE settings SET value_json=json_set(value_json,'$.report','accepted') WHERE key GLOB 'pty.interrupted.v1.*'",[]).unwrap();
    assert!(view(&s).get("ptyInterruptedExit").is_none());
}

#[test]
fn r571_normal_settlement_consumes_the_private_receipt_and_does_not_publish_an_interruption() {
    let f = ended(0);
    f.call("main", decide(&f.inspect(), "accept")).unwrap();
    let id = f.session.dispatch.clone();
    f.owner.commit(|s| s.confirm_stop(&id, now_ms())).unwrap();
    let (_root, s) = reopen(f, "g");
    let row = view(&s);
    assert_eq!(row["state"], "completed");
    assert!(row.get("ptyInterruptedExit").is_none());
    assert_eq!(
        integer(
            &s,
            "SELECT count(*) FROM settings WHERE key GLOB 'pty.exit.v1.*'"
        ),
        0
    );
    assert_eq!(
        integer(
            &s,
            "SELECT count(*) FROM events WHERE event_type='pty.exit_recovered'"
        ),
        0
    );
}

#[test]
fn r571_every_explicit_pty_preset_keeps_its_own_original_attempt_after_restart() {
    let mut count = 0;
    for entry in crate::orchestration::adapters::agent_catalog()
        .into_iter()
        .filter(|entry| entry.transport == "pty")
    {
        let selector = format!("pty:{}", entry.id);
        let f = Fixture::program(&selector, false, config(entry.id), None);
        let initial = f.inspect();
        assert_eq!(initial["agentId"], selector);
        f.call("main", decide(&initial, "send")).unwrap();
        f.session.panel.lock().unwrap().master.take();
        assert!(exit_record::publish(&f.session, proof(0)).unwrap());
        let (_root, s) = reopen(f, "g");
        let notice = &view(&s)["ptyInterruptedExit"];
        assert_eq!(notice["agentId"], selector);
        assert_eq!(notice["writtenCount"], 1);
        assert_eq!(notice["report"], "pending");
        assert_eq!(s.active_slot_count().unwrap(), 0);
        count += 1;
    }
    assert_eq!(count, 37);
}
