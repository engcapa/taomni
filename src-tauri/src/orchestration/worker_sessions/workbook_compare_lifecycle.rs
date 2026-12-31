//! Unknown acknowledgements, rollback, source replacement, lease fencing
//! and corrupted receipt checks use the same in-process service as the UI.
use super::*;
use crate::orchestration::worker_sessions::tests::test_receipt_corruption::corrupt;

pub(super) fn replace_lease(book: &Local) {
    let lease = &book.f.lease;
    book.f
        .owner
        .leases
        .issue(
            lease.principal.clone(),
            lease.role,
            "g",
            book.f.owner.instance_id(),
            lease.run_id.clone(),
            lease.dispatch_id.clone(),
            lease.epoch,
            "cli",
            now_ms(),
        )
        .unwrap();
}

#[tokio::test]
async fn r916_owner_cancel_superseded_context_and_late_picker_cannot_publish_a_comparison() {
    let mut book = Local::new(CELL_DIFFERENCES);
    let cancelled = book
        .run(body(&book, json!({"type":"choose"})), || Ok(None))
        .unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    assert!(cancelled.get("review").is_none());
    assert!(choose(&book).is_err());
    book.context = fresh();
    let late = book.run(body(&book, json!({"type":"choose"})), || {
        let dismissed = call(&book, json!({"type":"dismiss"}))?;
        assert_eq!(dismissed["review"], Value::Null);
        Ok(Some(book.file.clone()))
    });
    assert!(late.is_err());
    assert!(choose(&book).is_err());
    book.context = fresh();
    let old = preview(&book);
    let retired = std::mem::replace(&mut book.context, fresh());
    let current = preview(&book);
    for (command, context) in [
        (consent(&old), retired.clone()),
        (consent(&old), book.context.clone()),
        (consent(&current), retired.clone()),
    ] {
        let mut stale = body(&book, command);
        stale["context"] = json!(context);
        assert!(book.run(stale, || panic!("stale")).is_err());
    }
    let mut close = body(&book, json!({"type":"dismiss","review":old["review"]}));
    close["context"] = json!(retired);
    book.run(close, || panic!("stale close")).unwrap();
    let check = json!({"type":"check","review":current["review"],"proposal":current["proposal"]});
    assert_eq!(call(&book, check.clone()).unwrap()["status"], "current");
    // An ordinary release cannot cancel or adopt a comparison.
    book.call(json!({"type":"dismiss","review":current["review"]}))
        .unwrap();
    assert_eq!(call(&book, check).unwrap()["status"], "current");
    assert!(call(&book,json!({"type":"start","review":current["review"],"proposal":current["proposal"],
        "projectionDigest":consent(&current)["projectionDigest"],"confirmed":true,"acknowledgePublicWorkbook":true})).is_err());
    assert!(call(&book, consent(&current)).is_err());
    assert_eq!(rows(&book), json!([]));
}

#[tokio::test]
async fn r916_original_owner_and_plan_are_mandatory_until_the_receipt_is_committed() {
    let book = Local::new(CELL_DIFFERENCES);
    let picked = choose(&book).unwrap();
    let foreign = book.f.owner.subscribe("other").unwrap();
    let new = book.f.owner.subscribe("main").unwrap();
    let cmd =
        json!({"type":"compare","review":picked["review"],"baseline":1,"candidate":2,"range":"A1"});
    for (key, bad) in [
        ("subscriptionId", json!(foreign.subscription_id)),
        ("subscriptionId", json!(new.subscription_id)),
        ("context", json!(fresh())),
        ("taskId", json!("other")),
        ("dispatchId", json!("other")),
        ("generation", json!("retired")),
    ] {
        let mut req = body(&book, cmd.clone());
        req[key] = bad;
        assert!(book.run(req, || panic!("foreign")).is_err());
    }
    let other = Local::new(CELL_DIFFERENCES);
    let view = preview(&other);
    assert!(other.f.owner.unsubscribe(&other.sub));
    assert!(call(&other, consent(&view)).is_err());
    let mut alternate = body(&other, consent(&view));
    alternate["subscriptionId"] = json!(other.f.owner.subscribe("main").unwrap().subscription_id);
    assert!(
        other
            .run(alternate, || panic!("replacement owner"))
            .is_err()
    );
    let missing = Local::new(CELL_DIFFERENCES);
    let view = preview(&missing);
    assert_eq!(
        missing
            .f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "DELETE FROM settings WHERE key GLOB 'worker.session.plan.*'",
                []
            )
            .unwrap(),
        1
    );
    assert!(call(&missing, consent(&view)).is_err());
    assert!(call(&missing, json!({"type":"history"})).is_err());
}

#[tokio::test]
async fn r916_changed_or_replaced_source_discards_both_grids_before_and_after_approval() {
    for stage in 0..5 {
        let book = Local::new(CELL_DIFFERENCES);
        let (view, id) = if stage < 2 {
            (preview(&book), String::new())
        } else {
            ready(&book).await
        };
        match stage {
            0 | 2 => sample(&book.file, SAMPLE),
            1 | 3 => sample(
                &book.file,
                &mutate("xl/sharedStrings.xml", "<t>Region</t>", "<t>Current</t>"),
            ),
            _ => {
                fs::write(&book.file, b"changed").unwrap();
                fs::write(&book.file, SAMPLE).unwrap();
            }
        }
        if stage < 2 {
            if stage == 1 {
                assert!(
                    call(
                        &book,
                        json!({"type":"check","review":view["review"],"proposal":view["proposal"]})
                    )
                    .is_err()
                );
            }
            assert!(call(&book, consent(&view)).is_err());
            assert_eq!(rows(&book), json!([]));
        } else {
            assert!(!status(&book, &id).ok);
            assert!(!claim(&book, &id).ok);
            assert_ne!(rows(&book)[0]["state"], "consumed");
        }
    }
}

#[tokio::test]
async fn r916_other_dispatch_reissued_lease_and_revoked_grant_cannot_claim_or_withdraw() {
    let book = Local::new(CELL_DIFFERENCES);
    let (_, id) = ready(&book).await;
    let other = Local::new(CELL_DIFFERENCES);
    assert!(!claim(&other, &id).ok);
    assert!(call(&other, json!({"type":"cancel","operationId":id})).is_err());
    let (_, other_id) = ready(&other).await;
    assert!(!claim(&book, &other_id).ok);
    assert!(call(&book, json!({"type":"cancel","operationId":other_id})).is_err());
    assert_eq!(rows(&book)[0]["state"], "ready");
    assert_eq!(
        book.f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                params![now_ms(), book.f.dispatch()]
            )
            .unwrap(),
        1
    );
    assert!(!claim(&book, &id).ok);
    replace_lease(&other);
    assert!(!claim(&other, &other_id).ok);
    assert_ne!(rows(&other)[0]["state"], "consumed");
}

#[tokio::test]
async fn r916_comparison_refuses_missing_duplicated_reclassified_or_changed_receipts() {
    for statement in [
        "DELETE FROM audit_log WHERE operation_id=?1",
        "UPDATE audit_log SET policy='worker.workbook.cells.v1' WHERE operation_id=?1",
        "UPDATE audit_log SET actor='desktop:other' WHERE operation_id=?1",
        "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
        "UPDATE audit_log SET result='consumed' WHERE operation_id=?1",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
        "INSERT OR REPLACE INTO worker_session_receipts
         SELECT operation_id,generation,task_id,dispatch_id,epoch,action,lower(hex(zeroblob(32))),state,started_at,updated_at,expires_at
         FROM worker_session_receipts WHERE operation_id=?1",
        "INSERT OR REPLACE INTO worker_session_receipts
         SELECT operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,state,started_at,updated_at,expires_at+1
         FROM worker_session_receipts WHERE operation_id=?1",
        "DELETE FROM worker_session_receipts WHERE operation_id=?1",
    ]{
        let book=Local::new(CELL_DIFFERENCES);
        let (_,id)=ready(&book).await;
        let op=book.f.owner.worker_sessions.find(book.f.dispatch()).unwrap().unwrap();
        // Direct updates are rejected by the schema. A replaced row still
        // requires the original in-memory identity and unique receipt.
        let db=book.f.owner.store_guard().unwrap();
        assert!(db.conn.execute("UPDATE worker_session_receipts SET expires_at=expires_at+1 WHERE operation_id=?1",[&id]).is_err());
        assert_eq!(corrupt(&db.conn, statement, [&id]).unwrap(),1);
        drop(db);
        assert!(op.ensure_current().is_err());
        assert!(!claim(&book,&id).ok);
    }
}

#[tokio::test]
async fn r916_unknown_start_ack_can_be_recovered_only_as_metadata_and_explicitly_withdrawn() {
    let mut book = Local::new(CELL_DIFFERENCES);
    let (view, id) = ready(&book).await;
    book.sub = book.f.owner.subscribe("main").unwrap().subscription_id;
    book.context = fresh();
    let receipt = rows(&book);
    assert_eq!(receipt[0]["operationId"], id);
    assert_eq!(receipt[0]["state"], "ready");
    redacted(&receipt);
    assert!(call(&book, consent(&view)).is_err());
    assert!(call(&book, json!({"type":"cancel","operationId":fresh()})).is_err());
    let closed = call(&book, json!({"type":"cancel","operationId":id})).unwrap();
    assert_eq!(closed["operationId"], id);
    assert_eq!(closed["status"], "revoked");
    assert_eq!(rows(&book)[0]["state"], "revoked");
    assert!(!claim(&book, &id).ok);
}

#[tokio::test]
async fn r916_no_source_projection_or_admission_proof_survives_backup_or_restart() {
    let book = Local::new(CELL_DIFFERENCES);
    let (view, id) = ready(&book).await;
    let path = book.f.temp.path().join("comparison-backup.db");
    let db = book.f.owner.store_guard().unwrap();
    db.backup_to_path(&path).unwrap();
    let raw = fs::read(&path).unwrap();
    let approval = consent(&view);
    for text in [
        "quarterly.xlsx",
        HASH,
        "Inventory",
        "A1:B4",
        "Available",
        "上海",
        "valueChanged",
        "typeChanged",
        view["review"].as_str().unwrap(),
        view["proposal"].as_str().unwrap(),
        approval["projectionDigest"].as_str().unwrap(),
    ] {
        assert!(
            !raw.windows(text.len()).any(|w| w == text.as_bytes()),
            "raw workbook content in backup"
        );
    }
    let copy = Connection::open(&path).unwrap();
    assert_eq!(
        copy.query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'worker.session.*'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    recover(&db.conn, now_ms()).unwrap();
    for conn in [&db.conn, &copy] {
        assert_eq!(conn.query_row(
            "SELECT count(*) FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1 AND r.state='revoked' AND a.result=r.state AND a.policy='worker.workbook.differences.v1'",
            [&id],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
    drop(db);
    assert!(!claim(&book, &id).ok);
    assert_eq!(rows(&book)[0]["state"], "revoked");
}

#[tokio::test]
async fn r916_lock_invalidates_comparison_proposals_and_unread_results() {
    for live in [false, true] {
        let book = Local::new(CELL_DIFFERENCES);
        let (view, id) = if live {
            ready(&book).await
        } else {
            (preview(&book), fresh())
        };
        let op = book
            .f
            .owner
            .worker_sessions
            .find(book.f.dispatch())
            .unwrap();
        book.f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(call(&book, consent(&view)).is_err());
        assert!(call(&book, json!({"type":"history"})).is_err());
        assert!(!claim(&book, &id).ok);
        if let Some(old) = op {
            assert!(old.stop.is_cancelled());
            assert!(old.data.lock().unwrap().is_none());
        } else {
            assert!(!live);
        }
    }
}

#[test]
fn r916_project_pair_requires_two_actual_distinct_visible_names_and_a_live_source() {
    use crate::viewer::workbook_projection::{Area, Sheet, project_pair};
    let base = Sheet {
        index: 1,
        name: "Totals".into(),
    };
    let other = Sheet {
        index: 2,
        name: "Inventory".into(),
    };
    let area = Area::parse("A1:B4").unwrap();
    for invalid in [
        base.clone(),
        Sheet {
            index: 2,
            name: "Totals".into(),
        },
        Sheet {
            index: 2,
            name: "TOTALS".into(),
        },
        Sheet {
            index: 2,
            name: "Unselected".into(),
        },
        Sheet {
            index: 3,
            name: "Internal".into(),
        },
    ] {
        assert!(project_pair(SAMPLE, &base, &invalid, area, &|| true).is_err());
    }
    assert!(project_pair(SAMPLE, &base, &other, area, &|| false).is_err());
    let (left, right) = project_pair(SAMPLE, &base, &other, area, &|| true).unwrap();
    assert_eq!(left.len(), 8);
    assert_eq!(right.len(), 8);
    for (a, b) in left.iter().zip(&right) {
        assert_eq!(a.address, b.address);
    }
}
