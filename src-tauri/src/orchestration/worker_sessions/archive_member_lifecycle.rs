//! A completed review must not become authority for a later chooser,
//! reader, reopened task, grant, session or lease.
use super::*;

pub(super) fn invalidate(doc: &Local, mode: &str) {
    match mode {
        "replacement" => sample(&doc.file, &fs::read(&doc.file).unwrap()),
        "unselected" => sample(&doc.file, &fixture(b"other-note")),
        "aba" => {
            let original = fs::read(&doc.file).unwrap();
            fs::write(&doc.file, b"changed").unwrap();
            fs::write(&doc.file, original).unwrap();
        }
        "new-lease" => {
            let old = &doc.f.lease;
            doc.f
                .owner
                .leases
                .issue(
                    old.principal.clone(),
                    old.role,
                    "g",
                    doc.f.owner.instance_id(),
                    old.run_id.clone(),
                    old.dispatch_id.clone(),
                    old.epoch,
                    "cli",
                    now_ms(),
                )
                .unwrap();
        }
        "unsubscribed" => {
            assert!(doc.f.owner.unsubscribe(&doc.sub));
            let next = doc.f.owner.subscribe("main").unwrap();
            assert_ne!(doc.sub, next.subscription_id);
        }
        "grant" => assert_eq!(
            doc.f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .execute(
                    "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                    params![now_ms(), doc.f.dispatch()]
                )
                .unwrap(),
            1
        ),
        _ => panic!("unknown case"),
    }
}
pub(super) fn state(doc: &Local, id: &str) -> String {
    doc.f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT state FROM worker_session_receipts WHERE operation_id=?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn r1166_archive_dismiss_late_chooser_and_prior_owner_actions_do_not_replace_current_review()
{
    let mut doc = local();
    let cancelled = doc
        .run(body(&doc, json!({"type":"choose"})), || Ok(None))
        .unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    assert!(cancelled.get("file").is_none());
    assert!(choose(&doc).is_err());
    doc.context = fresh();
    let late = doc.run(body(&doc, json!({"type":"choose"})), || {
        let dismissed = call(&doc, json!({"type":"dismiss"}))?;
        assert_eq!(dismissed["review"], Value::Null);
        Ok(Some(doc.file.clone()))
    });
    assert!(late.is_err());
    doc.context = fresh();
    let old = preview(&doc);
    let close = body(&doc, json!({"type":"dismiss","review":old["review"]}));
    doc.context = fresh();
    let target = preview(&doc);
    doc.run(close, || panic!("late close")).unwrap();
    assert!(call(&doc, consent(&old)).is_err());
    assert_eq!(
        call(
            &doc,
            json!({"type":"check","review":target["review"],"proposal":target["proposal"]})
        )
        .unwrap()["status"],
        "current"
    );
    call(&doc, json!({"type":"dismiss","review":target["review"]})).unwrap();
    assert!(call(&doc, consent(&target)).is_err());
    assert_eq!(rows(&doc), json!([]));
}

#[tokio::test]
async fn r1166_archive_identical_replacement_and_changes_to_unselected_members_block_every_stage() {
    for mode in ["replacement", "unselected", "aba"] {
        let doc = local();
        let chosen = choose(&doc).unwrap();
        invalidate(&doc, mode);
        assert!(review(&doc, &chosen, json!([1, 3])).is_err());
        let doc = local();
        let v = preview(&doc);
        invalidate(&doc, mode);
        assert!(call(&doc, consent(&v)).is_err(), "{mode}");
        assert_eq!(rows(&doc), json!([]));
        let doc = local();
        let v = preview(&doc);
        invalidate(&doc, mode);
        assert!(
            call(
                &doc,
                json!({"type":"check","review":v["review"],"proposal":v["proposal"]})
            )
            .is_err()
        );
    }
}

#[tokio::test]
async fn r1166_archive_lost_subscription_lease_grant_or_identity_blocks_status_and_claim() {
    let other = local();
    let (_, elsewhere) = ready(&other).await;
    for mode in [
        "replacement",
        "unselected",
        "aba",
        "unsubscribed",
        "new-lease",
        "grant",
    ] {
        let doc = local();
        let (_, id) = ready(&doc).await;
        assert!(!claim(&doc, &elsewhere).ok);
        assert!(call(&doc, json!({"type":"cancel","operationId":elsewhere})).is_err());
        audit(&doc, &id, "ready");
        invalidate(&doc, mode);
        assert!(
            !doc.f
                .invoke(json!({"action":"session.get","operationId":id}))
                .ok,
            "{mode}"
        );
        assert!(!claim(&doc, &id).ok, "{mode}");
        assert_ne!(state(&doc, &id), "consumed");
    }
}

#[tokio::test]
async fn r1166_archive_unconfirmed_publication_can_be_withdrawn_but_not_reissued() {
    let mut doc = local();
    let (view, id) = ready(&doc).await;
    doc.context = fresh();
    assert_eq!(rows(&doc)[0]["operationId"], id);
    assert!(call(&doc, consent(&view)).is_err());
    assert!(call(&doc, json!({"type":"cancel","operationId":fresh()})).is_err());
    let result = call(&doc, json!({"type":"cancel","operationId":id})).unwrap();
    assert_eq!(result["status"], "revoked");
    assert_eq!(result["operationId"], id);
    audit(&doc, &id, "revoked");
    assert!(!claim(&doc, &id).ok);
    assert!(call(&doc, consent(&view)).is_err());
}

#[tokio::test]
async fn r1166_archive_tampered_receipts_and_audits_never_validate_as_approvals() {
    let doc = local();
    let (_, id) = ready(&doc).await;
    let op = doc
        .f
        .owner
        .worker_sessions
        .find(doc.f.dispatch())
        .unwrap()
        .unwrap();
    let rejection = doc.f.owner.store_guard().unwrap().conn.execute(
        "UPDATE worker_session_receipts SET target_digest=lower(hex(zeroblob(32))) WHERE operation_id=?1",
        [&id],
    ).unwrap_err();
    assert!(rejection.to_string().contains("stale worker session"));
    op.ensure_current().unwrap();
    // Model a previously damaged row only after proving the live update failed.
    // The fixture restores the original guards before either read is attempted.
    doc.f.damage_ready_target(&op);
    assert!(op.ensure_current().is_err());
    assert!(!claim(&doc, &id).ok);

    for sql in [
        "UPDATE audit_log SET policy='worker.word-table.cells.v1' WHERE operation_id=?1",
        "UPDATE audit_log SET actor='desktop:other' WHERE operation_id=?1",
        "DELETE FROM audit_log WHERE operation_id=?1",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
    ] {
        let doc = local();
        let (_, id) = ready(&doc).await;
        let op = doc.f.owner.worker_sessions.find(doc.f.dispatch()).unwrap().unwrap();
        {
            let db = doc.f.owner.store_guard().unwrap();
            assert_eq!(corrupt(&db.conn, sql, [&id]).unwrap(), 1);
        }
        assert!(op.ensure_current().is_err(), "{sql}");
        assert!(!claim(&doc, &id).ok, "{sql}");
    }
}

#[tokio::test]
async fn r1166_archive_vault_lock_discards_preview_and_pending_owner_delivery() {
    for published in [false, true] {
        let doc = local();
        let (v, id) = if published {
            ready(&doc).await
        } else {
            (preview(&doc), fresh())
        };
        let live = doc.f.owner.worker_sessions.find(doc.f.dispatch()).unwrap();
        doc.f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(call(&doc, consent(&v)).is_err());
        assert!(call(&doc, json!({"type":"history"})).is_err());
        assert!(!claim(&doc, &id).ok);
        if let Some(op) = live {
            assert!(op.stop.is_cancelled());
            assert!(op.data.lock().unwrap().is_none());
        } else {
            assert!(!published);
        }
    }
}

#[tokio::test]
async fn r1166_archive_recovery_revokes_unclaimed_projection_and_backup_excludes_disclosure() {
    let doc = local();
    let (v, id) = ready(&doc).await;
    let file = doc.f.temp.path().join("inventory-backup.db");
    let db = doc.f.owner.store_guard().unwrap();
    db.backup_to_path(&file).unwrap();
    let bytes = fs::read(&file).unwrap();
    let approval = consent(&v);
    for text in [
        "plan.zip",
        "README.md",
        "catalog.csv",
        "docs/status.json",
        "Member body",
        v["review"].as_str().unwrap(),
        v["proposal"].as_str().unwrap(),
        v["file"]["digest"].as_str().unwrap(),
        approval["projectionDigest"].as_str().unwrap(),
    ] {
        assert!(
            !bytes.windows(text.len()).any(|w| w == text.as_bytes()),
            "archive metadata present in backup"
        );
    }
    let copy = Connection::open(&file).unwrap();
    recover(&db.conn, now_ms()).unwrap();
    for conn in [&db.conn, &copy] {
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1 AND r.state='revoked' AND a.result=r.state AND a.policy=?2",
            [&id,POLICY],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
    drop(db);
    assert!(!claim(&doc, &id).ok);
    audit(&doc, &id, "revoked");
}
