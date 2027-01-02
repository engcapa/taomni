//! Exact positive terminal evidence for the second dispatch; no worker or
//! account is involved. Use the same SQL progress path as the retained
//! direct-child read and historical closed-child review.
use super::*;

fn completed(active: bool, tied: bool) -> History {
    let mut f = History::new();
    f.db.execute_batch(
        "UPDATE tasks SET state='completed';
        UPDATE dispatches SET outcome='succeeded' WHERE id='current';",
    )
    .unwrap();
    f.child.state = "completed".into();
    let finished = if tied { 105 } else { 110 };
    if tied {
        f.db.execute_batch(
            "UPDATE dispatches SET settled_at=105 WHERE id='current';
             UPDATE tasks SET updated_at=105;",
        )
        .unwrap();
    }
    if active {
        f.event(
            "current",
            "dispatch.active",
            1,
            if tied { 105 } else { 106 },
            json!({"dispatchId":"current","taskId":"child"}),
        );
    }
    f.event("current","dispatch.stopping",6,if tied{105}else{109},
        json!({"status":"reportAccepted","taskId":"child","dispatchId":"current","outcome":"succeeded"}));
    f.event(
        "current",
        "dispatch.settled",
        2,
        finished,
        json!({"dispatchId":"current","taskId":"child","taskState":"completed","promotedTasks":[]}),
    );
    f
}

#[test]
fn r2921_only_exact_claim_report_and_settlement_prove_success_even_without_activation() {
    for active in [false, true] {
        for tied in [false, true] {
            let f = completed(active, tied);
            assert_eq!(f.result(), Some(("finished", "succeeded")));
            // Two different dispatch IDs exist, with the old settlement
            // and retry left intact. Read repeatedly without adding rows.
            let count = || {
                f.db.query_row("SELECT count(*) FROM events", [], |r| r.get::<_, i64>(0))
                    .unwrap()
            };
            let before = count();
            assert_eq!(f.result(), Some(("finished", "succeeded")));
            assert_eq!(count(), before);
        }
    }
    let f = completed(false, false);
    f.db.execute("DELETE FROM events WHERE entity_id='current' AND event_type IN ('dispatch.stopping','dispatch.claimed')",[]).unwrap();
    assert_eq!(
        f.result(),
        None,
        "isolated settlement must not prove success"
    );
}

#[test]
fn r2922_missing_foreign_duplicate_reordered_or_noncanonical_completion_evidence_is_closed() {
    for damage in [
        "DELETE FROM events WHERE entity_id='current' AND event_type='dispatch.claimed'",
        "DELETE FROM events WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "DELETE FROM events WHERE entity_id='current' AND event_type='dispatch.settled'",
        "UPDATE events SET run_id='other' WHERE entity_id='current' AND event_type='dispatch.claimed'",
        "UPDATE events SET generation='other' WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET run_id='other' WHERE entity_id='current' AND event_type='dispatch.settled'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.attemptSeq',1) WHERE entity_id='current' AND event_type='dispatch.claimed'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.slotHeld',json('false')) WHERE entity_id='current' AND event_type='dispatch.claimed'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.branch','other') WHERE entity_id='current' AND event_type='dispatch.claimed'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.outcome','failed') WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.dispatchId','first') WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','other') WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.status','unconfirmed') WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.extra',1) WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET projection_json=substr(projection_json,1,length(projection_json)-1)||',\"outcome\":\"succeeded\"}' WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET revision=5 WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET seq=100 WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET created_at=111 WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.promotedTasks',json('[\"x\",\"x\"]')) WHERE entity_id='current' AND event_type='dispatch.settled'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.promotedTasks',json('[\"child\"]')) WHERE entity_id='current' AND event_type='dispatch.settled'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.taskState','failed') WHERE entity_id='current' AND event_type='dispatch.settled'",
        "INSERT INTO events SELECT NULL,generation,'other',entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='current' AND event_type='dispatch.settled'",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='current' AND event_type='dispatch.stopping'",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE entity_id='current' AND event_type='dispatch.active'",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,1,'dispatch.failed',projection_json,created_at FROM events WHERE entity_id='current' AND event_type='dispatch.settled'",
        "INSERT INTO events SELECT NULL,generation,run_id,entity_id,1,'dispatch.lease_lost',projection_json,created_at FROM events WHERE entity_id='current' AND event_type='dispatch.settled'",
        "INSERT INTO events SELECT NULL,generation,NULL,entity_id,1,'dispatch.disconnected_unverifiable',projection_json,created_at FROM events WHERE entity_id='current' AND event_type='dispatch.settled'",
        "UPDATE events SET projection_json='{}' WHERE entity_id='current' AND event_type='dispatch.active'",
    ] {
        let f = completed(true, false);
        assert_eq!(f.result(), Some(("finished", "succeeded")));
        f.db.execute_batch(damage).unwrap();
        assert_eq!(f.result(), None, "{damage}");
    }
}

#[test]
fn r2923_previous_attempt_and_valid_resume_or_late_stop_are_not_earlier_failure() {
    for tied in [false, true] {
        let f = completed(true, tied);
        // Existing fixture sequence: old claim=1, old settle=2, old retry=3,
        // latest claim=4, active=5, report=6, settle=7. Insert a real valid
        // resume before report without changing the original claim receipt.
        f.db.execute("UPDATE events SET seq=seq+10 WHERE seq>=6", [])
            .unwrap();
        f.db.execute("UPDATE dispatches SET epoch=2 WHERE id='current'", [])
            .unwrap();
        f.db.execute(
            "INSERT INTO events VALUES(6,'gen','r','current',2,'dispatch.resumed',
            ?1,?2)",
            params![
                json!({"dispatchId":"current","taskId":"child","epoch":2}).to_string(),
                if tied { 105 } else { 108 }
            ],
        )
        .unwrap();
        assert_eq!(f.result(), Some(("finished", "succeeded")));
        // Put the late request between accepted report and actual settlement.
        f.db.execute("UPDATE events SET seq=20 WHERE seq=17", [])
            .unwrap();
        f.db.execute(
            "INSERT INTO events VALUES(17,'gen','r','child',1,'task.cancel_requested',
            ?1,?2)",
            params![
                json!({"taskId":"child","activeDispatchId":"current"}).to_string(),
                if tied { 105 } else { 109 }
            ],
        )
        .unwrap();
        assert_eq!(f.result(), Some(("finished", "succeeded")));
        f.db.execute("UPDATE events SET seq=8 WHERE seq=17", [])
            .unwrap();
        assert_eq!(f.result(), None);
    }
    let f = completed(false, false);
    f.event(
        "current",
        "dispatch.resumed",
        2,
        111,
        json!({"dispatchId":"current","taskId":"child","epoch":2}),
    );
    assert_eq!(f.result(), None);
    let f = completed(false, false);
    f.event(
        "child",
        "task.retried",
        1,
        111,
        json!({"taskId":"child","state":"ready"}),
    );
    assert_eq!(f.result(), None);
}

#[test]
fn r2924_current_epoch_requires_its_exact_consecutive_resume_receipts() {
    for damage in [
        "DELETE FROM events WHERE event_type='dispatch.resumed'",
        "DELETE FROM events WHERE entity_id='current' AND event_type='dispatch.active'",
        "UPDATE events SET run_id='other' WHERE event_type='dispatch.resumed'",
        "UPDATE events SET revision=3 WHERE event_type='dispatch.resumed'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.epoch',3) WHERE event_type='dispatch.resumed'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.dispatchId','first') WHERE event_type='dispatch.resumed'",
        "UPDATE events SET seq=30 WHERE event_type='dispatch.resumed'",
        "UPDATE dispatches SET epoch=1 WHERE id='current'",
        "UPDATE dispatches SET epoch=3 WHERE id='current'",
    ] {
        let f = completed(true, false);
        f.db.execute_batch("UPDATE dispatches SET epoch=2 WHERE id='current'; UPDATE events SET seq=seq+10 WHERE seq>=6;").unwrap();
        f.db.execute(
            "INSERT INTO events VALUES(6,'gen','r','current',2,'dispatch.resumed',?1,108)",
            [json!({"dispatchId":"current","taskId":"child","epoch":2}).to_string()],
        )
        .unwrap();
        assert_eq!(f.result(), Some(("finished", "succeeded")));
        f.db.execute_batch(damage).unwrap();
        assert_eq!(f.result(), None, "{damage}");
    }
    let f = completed(false, false);
    f.db.execute("UPDATE dispatches SET epoch=2 WHERE id='current'", [])
        .unwrap();
    assert_eq!(f.result(), None);
}

#[test]
fn r2927_promoted_dependents_require_exact_original_settlement_receipts() {
    let f = completed(true, false);
    f.db.execute_batch(
        "UPDATE events SET seq=10 WHERE entity_id='current' AND event_type='dispatch.settled';",
    )
    .unwrap();
    let body = json!({"taskId":"dependent","unlockedBy":"child"}).to_string();
    f.db.execute(
        "INSERT INTO events VALUES(8,'gen','r','dependent',1,'task.ready',?1,110)",
        [body],
    )
    .unwrap();
    assert_eq!(f.result(), None, "missing promoted task");
    let settle=json!({"dispatchId":"current","taskId":"child","taskState":"completed","promotedTasks":["dependent"]}).to_string();
    f.db.execute("UPDATE events SET projection_json=?1 WHERE entity_id='current' AND event_type='dispatch.settled'",[settle]).unwrap();
    assert_eq!(f.result(), Some(("finished", "succeeded")));
    f.db.execute(
        "UPDATE events SET run_id='wrong' WHERE entity_id='dependent'",
        [],
    )
    .unwrap();
    assert_eq!(f.result(), None);
    f.db.execute("DELETE FROM events WHERE entity_id='dependent'", [])
        .unwrap();
    assert_eq!(f.result(), None);
}

#[test]
fn r2928_valid_lifecycle_fingerprint_is_stable_and_binds_original_sequence() {
    let f = completed(true, false);
    let binding = super::super::success::Binding {
        task: "child",
        dispatch: "current",
        branch: "topic",
        attempt: 2,
        epoch: 1,
        created: 105,
        settled: 110,
    };
    let proof = |now| super::super::success::attest(&f.db, "gen", "r", &binding, now).unwrap();
    let original = proof(120);
    assert_eq!(original.len(), 64);
    assert_eq!(
        proof(130),
        original,
        "read time does not change receipt identity"
    );
    // An altered but internally ordered sequence cannot be substituted into
    // an already-approved fingerprint. Earlier attempts remain untouched.
    f.db.execute("UPDATE events SET seq=seq+20 WHERE entity_id='current'", [])
        .unwrap();
    assert_eq!(f.result(), Some(("finished", "succeeded")));
    assert_ne!(proof(130), original);
}

#[test]
fn r2928_fenced_exit_event_or_persisted_witness_each_deny_restored_success() {
    let f = completed(true, false);
    assert_eq!(f.result(), Some(("finished", "succeeded")));
    f.db.execute("INSERT INTO events VALUES(NULL,'gen',NULL,'current',1,'dispatch.fenced_exit_confirmed',?1,111)",
        [json!({"dispatchId":"current","confirmedAtMs":111}).to_string()]).unwrap();
    assert_eq!(f.result(), None);
    f.db.execute(
        "DELETE FROM events WHERE event_type='dispatch.fenced_exit_confirmed'",
        [],
    )
    .unwrap();
    assert_eq!(f.result(), Some(("finished", "succeeded")));
    f.db.execute(
        "INSERT INTO fenced_dispatch_exits VALUES('current',111,42)",
        [],
    )
    .unwrap();
    assert_eq!(f.result(), None);
    f.db.execute(
        "DELETE FROM fenced_dispatch_exits WHERE dispatch_id='current'",
        [],
    )
    .unwrap();
    f.db.execute(
        "INSERT INTO fenced_dispatch_exits VALUES('first',105,NULL)",
        [],
    )
    .unwrap();
    assert_eq!(
        f.result(),
        Some(("finished", "succeeded")),
        "previous dispatch exit cannot substitute current receipt"
    );
}
