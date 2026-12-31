//! Proof continuity across chooser races, revocation and interrupted delivery.
use super::*;
use crate::orchestration::worker_sessions::tests::test_receipt_corruption::corrupt;

pub(super) fn replace_lease(doc: &Local) {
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

pub(super) fn revoke(doc: &Local) {
    assert_eq!(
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
    );
}

pub(super) fn change(doc: &Local, changes: &[(&str, &str)]) {
    let mut source = zip::ZipArchive::new(Cursor::new(DOC)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut seen = false;
    for n in 0..source.len() {
        let mut member = source.by_index(n).unwrap();
        let name = member.name().unwrap().into_owned();
        out.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        if name == "word/document.xml" {
            let mut content = String::new();
            member.read_to_string(&mut content).unwrap();
            for (from, to) in changes {
                assert!(content.contains(*from));
                content = content.replacen(*from, to, 1);
            }
            out.write_all(content.as_bytes()).unwrap();
            seen = true;
        } else {
            std::io::copy(&mut member, &mut out).unwrap();
        }
    }
    assert!(seen);
    sample(&doc.file, &out.finish().unwrap().into_inner());
}

#[tokio::test]
async fn r1036_docx_hidden_or_merged_grids_bad_packages_and_sensitive_text_never_enter_a_review() {
    let mut doc = local();
    for changes in [
        vec![("<w:tcPr>", "<w:tcPr><w:gridSpan w:val=\"2\"/>")],
        vec![("<w:t>Ready", "<w:rPr><w:vanish/></w:rPr><w:t>Ready")],
        vec![(">Status<", ">=A1<")],
        vec![(">Status<", ">password<")],
        vec![(">Task<", ">pass<"), (">Pilot<", ">word<")],
        vec![(">Status<", ">口<"), (">Ready<", ">令<")],
        vec![(">Ready<", ">person@example.invalid<")],
        vec![(">Ready<", ">https://example.invalid<")],
        vec![(">Ready<", ">abc\u{202e}123<")],
    ] {
        change(&doc, &changes);
        let attempt = choose(&doc).and_then(|selected| review(&doc, &selected, 1, "A1:B2"));
        assert!(attempt.is_err());
        doc.context = fresh();
    }
    sample(&doc.file, SAMPLE);
    assert!(choose(&doc).is_err());
    doc.context = fresh();
    sample(&doc.file, b"not Office");
    assert!(choose(&doc).is_err());
    assert_eq!(rows(&doc), json!([]));
}

#[tokio::test]
async fn r1036_docx_cancelled_picker_and_late_dismissals_cannot_retire_a_new_session() {
    let mut doc = local();
    let cancelled = doc
        .run(body(&doc, json!({"type":"choose"})), || Ok(None))
        .unwrap();
    assert_eq!(cancelled["status"], "cancelled");
    assert!(cancelled.get("file").is_none());
    assert!(choose(&doc).is_err());
    doc.context = fresh();
    let late = doc.run(body(&doc, json!({"type":"choose"})), || {
        let closed = call(&doc, json!({"type":"dismiss"}))?;
        assert_eq!(closed["review"], Value::Null);
        Ok(Some(doc.file.clone()))
    });
    assert!(late.is_err());
    assert!(choose(&doc).is_err());
    doc.context = fresh();
    let first = preview(&doc);
    let retired = std::mem::replace(&mut doc.context, fresh());
    let current = preview(&doc);
    let mut late = body(&doc, json!({"type":"dismiss","review":first["review"]}));
    late["context"] = json!(retired);
    doc.run(late, || panic!("late close")).unwrap();
    assert!(call(&doc, consent(&first)).is_err());
    assert_eq!(
        call(
            &doc,
            json!({"type":"check","review":current["review"],"proposal":current["proposal"]})
        )
        .unwrap()["status"],
        "current"
    );
    call(&doc, json!({"type":"dismiss","review":current["review"]})).unwrap();
    assert!(call(&doc, consent(&current)).is_err());
    assert_eq!(rows(&doc), json!([]));
}

#[tokio::test]
async fn r1036_docx_window_task_subscription_and_dispatch_must_match_before_review() {
    let doc = local();
    let picked = choose(&doc).unwrap();
    let other = doc.f.owner.subscribe("other").unwrap();
    let fresh_sub = doc.f.owner.subscribe("main").unwrap();
    for (field, value) in [
        ("subscriptionId", json!(other.subscription_id)),
        ("subscriptionId", json!(fresh_sub.subscription_id)),
        ("generation", json!("other")),
        ("context", json!(fresh())),
        ("taskId", json!("different")),
        ("dispatchId", json!("late")),
    ] {
        let mut req = body(
            &doc,
            json!({"type":"reviewPublicTable","review":picked["review"],"table":1,"range":"A2"}),
        );
        req[field] = value;
        assert!(doc.run(req, || panic!("wrong owner")).is_err());
    }
    assert!(doc.f.owner.unsubscribe(&doc.sub));
    assert!(review(&doc, &picked, 1, "A2").is_err());
}

#[tokio::test]
async fn r1036_docx_rejects_replacement_and_aba_even_when_selected_cells_are_identical() {
    for stage in 0..6 {
        let doc = local();
        let (view, id) = if stage < 2 {
            (preview(&doc), fresh())
        } else {
            ready(&doc).await
        };
        match stage {
            0 | 2 => sample(&doc.file, DOC),
            1 | 3 => change(&doc, &[(">Pilot<", ">Changed<")]),
            4 => change(&doc, &[(">Ready<", ">Other<")]),
            _ => {
                fs::write(&doc.file, b"replaced").unwrap();
                fs::write(&doc.file, DOC).unwrap();
            }
        }
        if stage < 2 {
            assert!(
                call(
                    &doc,
                    json!({"type":"check","review":view["review"],"proposal":view["proposal"]})
                )
                .is_err()
            );
            assert!(call(&doc, consent(&view)).is_err());
            assert_eq!(rows(&doc), json!([]));
        } else {
            assert!(
                !doc.f
                    .invoke(json!({"action":"session.get","operationId":id}))
                    .ok
            );
            assert!(!claim(&doc, &id).ok);
            assert_ne!(rows(&doc)[0]["state"], "consumed");
        }
    }
}

#[tokio::test]
async fn r1036_docx_status_and_claim_fail_on_foreign_identity_new_lease_or_revocation() {
    let other = local();
    let (_, other_id) = ready(&other).await;
    for i in 0..3 {
        let mut doc = local();
        let (_, id) = ready(&doc).await;
        assert!(!claim(&doc, &other_id).ok);
        assert!(call(&doc, json!({"type":"cancel","operationId":other_id})).is_err());
        assert_eq!(rows(&doc)[0]["state"], "ready");
        match i {
            0 => replace_lease(&doc),
            1 => revoke(&doc),
            _ => {
                assert!(doc.f.owner.unsubscribe(&doc.sub));
                doc.sub = doc.f.owner.subscribe("main").unwrap().subscription_id;
                doc.context = fresh();
            }
        }
        assert!(
            !doc.f
                .invoke(json!({"action":"session.get","operationId":id}))
                .ok
        );
        assert!(!claim(&doc, &id).ok);
        assert_ne!(rows(&doc)[0]["state"], "consumed");
    }
}

#[tokio::test]
async fn r1036_docx_unacknowledged_start_allows_exact_withdrawal_without_receipt_replay() {
    let mut doc = local();
    let (view, id) = ready(&doc).await;
    doc.context = fresh();
    let receipt = rows(&doc);
    redacted(&receipt);
    assert_eq!(receipt[0]["operationId"], id);
    assert!(call(&doc, consent(&view)).is_err());
    assert!(call(&doc, json!({"type":"cancel","operationId":fresh()})).is_err());
    let result = call(&doc, json!({"type":"cancel","operationId":id})).unwrap();
    assert_eq!(result["operationId"], id);
    assert_eq!(result["status"], "revoked");
    assert_eq!(rows(&doc)[0]["state"], "revoked");
    assert!(!claim(&doc, &id).ok);
}

#[tokio::test]
async fn r1036_docx_stale_duplicated_or_reclassified_receipts_cannot_authorize_consumption() {
    for statement in [
        "UPDATE audit_log SET policy='worker.workbook.cells.v1' WHERE operation_id=?1",
        "UPDATE audit_log SET actor='desktop:other' WHERE operation_id=?1",
        "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
        "DELETE FROM audit_log WHERE operation_id=?1",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
        "INSERT OR REPLACE INTO worker_session_receipts
         SELECT operation_id,generation,task_id,dispatch_id,epoch,action,lower(hex(zeroblob(32))),state,started_at,updated_at,expires_at
         FROM worker_session_receipts WHERE operation_id=?1",
        "INSERT OR REPLACE INTO worker_session_receipts
         SELECT operation_id,generation,task_id,dispatch_id,epoch,action,target_digest,state,started_at,updated_at,expires_at+1
         FROM worker_session_receipts WHERE operation_id=?1"
    ]{
        let doc=local();
        let (_,id)=ready(&doc).await;
        let op=doc.f.owner.worker_sessions.find(doc.f.dispatch()).unwrap().unwrap();
        assert_eq!(corrupt(&doc.f.owner.store_guard().unwrap().conn, statement, [&id]).unwrap(),1);
        assert!(op.ensure_current().is_err());
        assert!(!claim(&doc,&id).ok);
    }
}

#[tokio::test]
async fn r1036_docx_vault_lock_revokes_pending_and_unclaimed_disclosures() {
    for started in [false, true] {
        let doc = local();
        let (v, id) = if started {
            ready(&doc).await
        } else {
            (preview(&doc), fresh())
        };
        let op = doc.f.owner.worker_sessions.find(doc.f.dispatch()).unwrap();
        doc.f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(call(&doc, consent(&v)).is_err());
        assert!(call(&doc, json!({"type":"history"})).is_err());
        assert!(!claim(&doc, &id).ok);
        if let Some(active) = op {
            assert!(active.stop.is_cancelled());
            assert!(active.data.lock().unwrap().is_none());
        } else {
            assert!(!started);
        }
    }
}
#[tokio::test]
async fn r1036_docx_backup_and_recovery_keep_metadata_only_and_close_unread_operations() {
    let doc = local();
    let (v, id) = ready(&doc).await;
    let path = doc.f.temp.path().join("word-read-backup.db");
    let db = doc.f.owner.store_guard().unwrap();
    db.backup_to_path(&path).unwrap();
    let bytes = fs::read(&path).unwrap();
    let proof = consent(&v);
    for text in [
        "planning-notes.docx",
        SOURCE,
        "Pilot",
        "B1:B2",
        "Keep the next page",
        v["review"].as_str().unwrap(),
        v["proposal"].as_str().unwrap(),
        proof["projectionDigest"].as_str().unwrap(),
    ] {
        assert!(
            !bytes.windows(text.len()).any(|w| w == text.as_bytes()),
            "source evidence leaked into backup"
        );
    }
    let copy = Connection::open(&path).unwrap();
    assert_eq!(
        copy.query_row(
            "SELECT count(*) FROM settings WHERE key GLOB 'worker.session.*'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    recover(&db.conn, now_ms()).unwrap();
    for conn in [&db.conn, &copy] {
        assert_eq!(conn.query_row("SELECT count(*) FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1 AND r.state='revoked' AND a.result=r.state AND a.policy=?2",
            [&id, POLICY],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
    drop(db);
    assert!(!claim(&doc, &id).ok);
    assert_eq!(rows(&doc)[0]["state"], "revoked");
}

#[tokio::test]
async fn r1036_docx_second_table_matches_its_own_review_and_ignores_other_cells() {
    let doc = local();
    let mut archive = zip::ZipArchive::new(Cursor::new(DOC)).unwrap();
    let mut text = String::new();
    archive
        .by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    let table = &text[text.find("<w:tbl>").unwrap()..text.find("</w:tbl>").unwrap()];
    let second = format!("</w:tbl>{}</w:tbl>", table.replace(">Ready<", ">Approved<"));
    change(&doc, &[("</w:tbl>", &second)]);
    let selected = choose(&doc).unwrap();
    assert_eq!(selected["file"]["tables"].as_array().unwrap().len(), 2);
    let view = review(&doc, &selected, 2, "B2").unwrap();
    let cells = json!([{"address":"B2","kind":"text","value":"Approved"}]);
    assert_eq!(view["cells"], cells);
    assert_eq!(view["table"]["index"], 2);
    let started = call(&doc, consent(&view)).unwrap();
    let id = started["operationId"].as_str().unwrap();
    tokio::time::timeout(Duration::from_secs(8), async {
        while rows(&doc)[0]["state"] == "reading" {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        claim(&doc, id).result.unwrap(),
        json!({"action":WORD_TABLE,
        "operationId":id,"range":"B2","cells":cells})
    );
}
