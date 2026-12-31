use super::*;

fn read(s: &OrchestrationStore, window: &str, unlocked: bool) -> Value {
    s.build_snapshot_for_window("view".into(), window, unlocked)
        .unwrap()
        .tasks[0]
        .clone()
}

fn lost() -> (OrchestrationStore, Binding) {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = holder(&mut s, true);
    b.transition(&s, true, 104).unwrap();
    b.transition(&s, false, 106).unwrap();
    assert_eq!(projection(&s), "reconnected");
    s.abandon_dispatch(&b.claim.dispatch_id, 108).unwrap();
    (s, b)
}

fn confined(s: &OrchestrationStore, b: &Binding) {
    let row = read(s, "main", true);
    assert_eq!(row["state"], "failed");
    assert_eq!(row["failureReason"], "EXIT_UNVERIFIED");
    assert_eq!(row["dispatchState"], "fenced");
    assert_eq!(row["retryBlocked"], true);
    assert_eq!(row["slotHeld"], true);
    assert_eq!(s.active_slot_count().unwrap(), 1);
    assert!(row["acpBackground"].is_null());
    assert!(row["acpRecoveredTree"].is_null());
    assert!(row["acpRecoveredHistory"].is_null());
    assert_ne!(row["acpInterruption"], "available");
    let c = &b.claim;
    assert!(
        !s.interrupt_permitted(&c.task_id, &c.dispatch_id, c.epoch, None)
            .unwrap()
    );
    assert!(b.revision(s, false, 110).is_err());
    assert!(
        s.record_acp_activity(&c.dispatch_id, c.epoch, &b.session, None, 110)
            .is_err()
    );
}

#[test]
fn r1281_fence_overrides_success_without_releasing_or_restoring_controls() {
    let (s, b) = lost();
    let c = &b.claim;
    confined(&s, &b);
    assert_eq!(projection(&s), "unverified");
    assert_eq!(
        s.acp_recovery_status(&c.task_id).unwrap(),
        Some(("unverified", None))
    );
    let row = read(&s, "main", true);
    assert_eq!(
        row["acpLastBackground"],
        json!({
            "taskId":c.task_id,"dispatchId":c.dispatch_id,"runId":c.run_id,"attempt":c.attempt_seq,
            "revision":row["revision"],"generation":"g","observedAtMs":102,"disconnectedAtMs":108,"root":progress()
        })
    );
    assert!(s.list_tasks_json(None).unwrap()[0]["acpLastBackground"].is_null());
    for (label, allow) in [("main", false), ("detached", true)] {
        let public = read(&s, label, allow);
        assert!(public["acpLastBackground"].is_null());
        assert!(public["acpRecovery"].is_null());
    }
    let receipt: String = s
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key GLOB 'acp.background.fence.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for raw in [receipt, row.to_string()] {
        assert!(!raw.contains(&b.session));
        assert!(!raw.contains("acp-3"));
    }
}

#[test]
fn r1281_reopen_records_only_a_same_generation_observation_and_never_relaunches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orchestration.db");
    let b = {
        let mut s = OrchestrationStore::open(&dir.path().join("live.db"), "g").unwrap();
        let b = holder(&mut s, false);
        let mut last = progress();
        last.terminals = 5;
        s.record_acp_activity(
            &b.claim.dispatch_id,
            b.claim.epoch,
            &b.session,
            Some(last),
            103,
        )
        .unwrap();
        s.backup_to_path(&path).unwrap();
        assert_eq!(read(&s, "main", true)["dispatchState"], "active");
        b
    };
    let s = OrchestrationStore::open(&path, "g").unwrap();
    confined(&s, &b);
    let first = read(&s, "main", true);
    assert_eq!(first["acpRecovery"], "unverified");
    assert_eq!(first["acpLastBackground"]["root"]["terminals"], 5);
    assert_eq!(first["acpLastBackground"]["observedAtMs"], 103);
    assert_eq!(
        first["acpLastBackground"]["disconnectedAtMs"],
        first["updatedAtMs"]
    );
    drop(s);
    let next = OrchestrationStore::open(&path, "g").unwrap();
    confined(&next, &b);
    assert_eq!(
        read(&next, "main", true)["acpLastBackground"],
        first["acpLastBackground"]
    );
    drop(next);
    let restored = OrchestrationStore::open(&path, "restored").unwrap();
    assert!(read(&restored, "main", true)["acpLastBackground"].is_null());
    assert_eq!(restored.active_slot_count().unwrap(), 1);
}

#[test]
fn r1281_damaged_evidence_never_falls_back_to_an_older_background_snapshot() {
    let (s, b) = lost();
    for sql in [
        "UPDATE sessions SET native_session_ref='crossed'",
        "UPDATE sessions SET context_generation=context_generation+1",
        "UPDATE sessions SET liveness='live'",
        "UPDATE sessions SET foreground_state='running'",
        "UPDATE tasks SET revision=revision+1",
        "UPDATE dispatches SET epoch=epoch+1",
        "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.fenced'",
        "UPDATE events SET created_at=7 WHERE event_type='dispatch.fenced'",
        "DELETE FROM events WHERE event_type='dispatch.acp_foreground'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.other',1) WHERE event_type='dispatch.acp_background'",
        "UPDATE events SET projection_json='null' WHERE event_type='dispatch.acp_background'",
        "UPDATE events SET created_at=109 WHERE event_type='dispatch.acp_background'",
        "DELETE FROM settings WHERE key GLOB 'acp.background.fence.v1.*'",
        "UPDATE settings SET value_json='{}' WHERE key GLOB 'acp.background.fence.v1.*'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
             SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at
             FROM events WHERE event_type='dispatch.fenced'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
             SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at
             FROM events WHERE event_type='dispatch.acp_background'",
    ] {
        s.conn.execute_batch("SAVEPOINT damage").unwrap();
        assert_eq!(s.conn.execute(sql,[]).unwrap(),1,"{sql}");
        let view=read(&s,"main",true);
        assert!(view["acpLastBackground"].is_null(),"{sql}");
        assert_eq!(view["acpRecovery"],"unverified","{sql}");
        s.conn.execute_batch("ROLLBACK TO damage; RELEASE damage").unwrap();
    }
    confined(&s, &b);
    assert_eq!(
        read(&s, "main", true)["acpLastBackground"]["root"],
        json!(progress())
    );
}

#[test]
fn r1281_clear_or_pending_replay_does_not_archive_a_previous_hold() {
    for reason in [
        "clear",
        "pending",
        "unreported",
        "missing",
        "future",
        "oversize",
        "mixed",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = holder(&mut s, true);
        let c = &b.claim;
        match reason {
            "pending" => b.transition(&s, true, 104).unwrap(),
            "clear" | "unreported" => s
                .record_acp_activity(
                    &c.dispatch_id,
                    c.epoch,
                    &b.session,
                    (reason == "unreported").then(AcpActivity::default),
                    104,
                )
                .unwrap(),
            "missing" => {
                s.conn
                    .execute(
                        "DELETE FROM events WHERE event_type='dispatch.acp_foreground'",
                        [],
                    )
                    .unwrap();
            }
            "future" => {
                s.conn.execute("UPDATE events SET created_at=111 WHERE event_type='dispatch.acp_background'",[]).unwrap();
            }
            "oversize" | "mixed" => {
                let field = if reason == "oversize" {
                    "$.terminals"
                } else {
                    "$.nested"
                };
                s.conn
                    .execute(
                        "UPDATE events SET projection_json=json_set(projection_json,?1,1024)
                   WHERE event_type='dispatch.acp_background'",
                        [field],
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }
        s.abandon_dispatch(&c.dispatch_id, 108).unwrap();
        confined(&s, &b);
        assert!(
            read(&s, "main", true)["acpLastBackground"].is_null(),
            "{reason}"
        );
    }
}

#[test]
fn r1281_missing_optional_receipt_cannot_keep_a_lost_actor_live() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = holder(&mut s, true);
    s.conn.execute_batch("CREATE TRIGGER reject_history BEFORE INSERT ON settings
        WHEN new.key GLOB 'acp.background.fence.v1.*' BEGIN SELECT RAISE(ABORT,'unavailable'); END;").unwrap();
    s.abandon_dispatch(&b.claim.dispatch_id, 108).unwrap();
    confined(&s, &b);
    let task = read(&s, "main", true);
    assert!(task["acpLastBackground"].is_null());
    assert_eq!(task["acpRecovery"], "unverified");
}

#[test]
fn r1281_aborted_fence_does_not_publish_an_observation_or_switch_roles() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = holder(&mut s, true);
    let c = &b.claim;
    s.conn
        .execute_batch(
            "CREATE TRIGGER reject_fence BEFORE INSERT ON events
        WHEN new.event_type='dispatch.fenced' BEGIN SELECT RAISE(ABORT,'unavailable'); END;",
        )
        .unwrap();
    assert!(s.abandon_dispatch(&c.dispatch_id, 108).is_err());
    let view = read(&s, "main", true);
    assert!(view["acpLastBackground"].is_null());
    assert_eq!(view["acpBackground"], json!(progress()));
    assert_eq!(view["dispatchState"], "active");
    s.conn.execute_batch("DROP TRIGGER reject_fence").unwrap();
    s.abandon_dispatch(&c.dispatch_id, 109).unwrap();
    assert_eq!(
        read(&s, "main", true)["acpLastBackground"]["disconnectedAtMs"],
        109
    );
}
