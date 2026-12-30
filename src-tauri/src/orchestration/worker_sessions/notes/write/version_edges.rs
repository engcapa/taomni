use super::*;

#[tokio::test]
async fn r661_interruption_after_agent_approval_does_not_write_or_replay_the_body() {
    let mut f = setup();
    let root = f.create();
    let view = edit(&f, &root, UPDATED);
    let count = std::cell::Cell::new(0);
    let result =
        f.request(confirm(&view))
            .apply(&f.entry, f.entry.vault_epoch(), &f.editor, || {
                count.set(count.get() + 1);
                count.get() < 4
            });
    assert!(result.is_err());
    assert_eq!(count.get(), 4);
    assert_eq!(f.item(id(&root)).body, BODY);
    assert!(backup(&f, id(&root)).is_none());
    f.restart();
    assert_eq!(status(&f, &view), "unverified");
    assert_eq!(status(&f, &root), "reviewable");
    assert!(f.call(confirm(&view)).is_err());
    assert!(f.call(read(&view, "update")).is_err());
    let successful = change(&f, &root, UPDATED);
    assert_eq!(status(&f, &successful), "reviewable");
    assert_eq!(status(&f, &view), "unverified");
}

#[tokio::test]
async fn r661_approval_failure_rolls_back_the_body_and_restores_the_unconsumed_backup() {
    let f = setup();
    let root = f.create();
    let latest = change(&f, &root, UPDATED);
    let undo = f.call(read(&latest, "undo")).unwrap();
    f.agent_sql(
        "CREATE TRIGGER refuse BEFORE INSERT ON audit_log
        WHEN NEW.policy='notes.owner.version.v1' BEGIN SELECT RAISE(ABORT,'unavailable'); END;",
    );
    assert!(f.call(confirm(&undo)).is_err());
    assert_eq!(f.item(id(&root)).body, UPDATED);
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(BODY));
    f.agent_sql("DROP TRIGGER refuse");
    assert!(f.call(confirm(&undo)).is_err());
    let retry = f.call(read(&latest, "undo")).unwrap();
    assert_eq!(f.call(confirm(&retry)).unwrap()["status"], "restored");
}

#[tokio::test]
async fn r661_unrelated_sqlite_commit_changed_back_busy_writer_or_replaced_db_rejects_old_decisions()
 {
    for mode in ["busy", "other", "replacement", "guard", "metadata"] {
        let f = setup();
        let root = f.create();
        let view = edit(&f, &root, UPDATED);
        let path = f.dir.join("notes.db");
        let db = Connection::open(&path).unwrap();
        match mode {
            "busy" => db.execute_batch("BEGIN IMMEDIATE").unwrap(),
            "other" => db
                .execute_batch(
                    "INSERT INTO note_prefs VALUES('unrelated','1',1); DELETE FROM note_prefs;",
                )
                .unwrap(),
            "replacement" => {
                let old = f.dir.join("old.db");
                std::fs::rename(&path, &old).unwrap();
                std::fs::copy(old, &path).unwrap();
            }
            "guard" => db
                .execute_batch("DROP TRIGGER note_owner_watch_notes_update")
                .unwrap(),
            _ => {
                db.execute("UPDATE notes SET priority=4 WHERE id=?1", [id(&root)])
                    .unwrap();
            }
        }
        assert!(f.call(confirm(&view)).is_err(), "{mode}");
        if mode == "busy" {
            db.execute_batch("ROLLBACK").unwrap();
        }
        assert_eq!(f.item(id(&root)).body, BODY);
        assert!(f.call(confirm(&view)).is_err());
        if matches!(mode, "replacement" | "guard" | "metadata") {
            assert!(f.call(read(&root, "update")).is_err());
        }
    }
}

#[tokio::test]
async fn r661_missing_ancestor_evidence_cross_profile_changed_backup_or_title_ambiguity_cannot_authorize_undo()
 {
    for mode in [
        "first",
        "second",
        "duplicate",
        "backup",
        "root",
        "identity",
        "title",
        "label",
        "scope",
    ] {
        let f = setup();
        let root = f.create();
        let first = change(&f, &root, UPDATED);
        let second = change(&f, &first, NEXT);
        let third = change(&f, &second, "Third public draft");
        let target = id(&root);
        match mode{
            "first"|"second"=>{
                let old=if mode=="first"{&first}else{&second};
                f.entry.store_guard().unwrap().conn.execute(
                    "DELETE FROM audit_log WHERE operation_id=?1",[old["operationId"].as_str().unwrap()]).unwrap();
            }
            "duplicate"=>f.agent_sql("INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
              SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='notes.owner.version.v1'"),
            "root"=>f.agent_sql("DELETE FROM settings WHERE key GLOB 'notes.owner.v1.*'"),
            "scope"=>f.agent_sql("UPDATE settings SET value_json=json_set(value_json,'$.scope','other')
                WHERE key GLOB 'notes.owner.version.v1.*'"),
            "identity"=>f.editor.execute_batch("UPDATE note_owner_copies SET revision_binding='other'").unwrap(),
            "title"=>f.editor.execute_batch("INSERT INTO notes(id,title,body,created_at,updated_at)
                VALUES('other','ATLAS SUMMARY','duplicate',1,1)").unwrap(),
            "label"=>f.editor.execute_batch("INSERT INTO note_tags VALUES('another','Agent-Public',NULL,1,1)").unwrap(),
            _=>f.editor.execute_batch("UPDATE note_owner_copies SET revision_body='Different previous text'").unwrap()
        }
        assert!(f.call(read(&third, "undo")).is_err(), "{mode}");
        assert!(f.call(read(&third, "update")).is_err(), "{mode}");
        assert_eq!(f.item(target).body, "Third public draft");
    }
}

#[tokio::test]
async fn r661_ledger_history_and_portable_agent_backup_exclude_titles_ids_plaintext_and_reusable_versions()
 {
    let f = setup();
    let root = f.create();
    let latest = change(&f, &root, UPDATED);
    let history = versions(&f).to_string();
    let (settings,events):(String,String)=f.entry.store_guard().unwrap().conn.query_row(
        "SELECT (SELECT group_concat(value_json) FROM settings WHERE key GLOB 'notes.owner.version.v1.*'),
           (SELECT group_concat(result) FROM audit_log WHERE policy='notes.owner.version.v1')",
        [],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    for sensitive in [
        NAME,
        "Draft for review",
        "Updated public paragraphs",
        id(&root),
        latest["review"].as_str().unwrap(),
    ] {
        assert!(!history.contains(sensitive));
        assert!(!settings.contains(sensitive));
        assert!(!events.contains(sensitive));
    }
    let path = f._root.path().join("agent-backup.db");
    f.entry
        .store_guard()
        .unwrap()
        .backup_to_path(&path)
        .unwrap();
    let backup = Connection::open(path).unwrap();
    assert_eq!(
        backup
            .query_row(
                "SELECT count(*) FROM settings WHERE key GLOB 'notes.owner.*'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    let other = setup();
    assert!(other.call(read(&latest, "undo")).is_err());
    assert!(other.call(read(&root, "update")).is_err());
}

#[tokio::test]
async fn r661_history_pages_every_authorization_once_without_rearming_archived_or_superseded_text()
{
    let f = setup();
    let mut root = f.create();
    for i in 1..=11 {
        root = change(&f, &root, &format!("Change number {i}"));
    }
    let first = versions(&f);
    assert_eq!(first["more"], true);
    let rows = first["items"].as_array().unwrap();
    assert_eq!(rows.len(), 10);
    let cursor = &rows[9]["versionId"];
    let second = f
        .call(envelope(json!({"type":"history","after":cursor})))
        .unwrap();
    assert_eq!(second["more"], false);
    let tail = second["items"].as_array().unwrap();
    assert_eq!(tail.len(), 2);
    let mut seen = std::collections::BTreeSet::new();
    let mut latest = Vec::new();
    for row in rows.iter().chain(tail) {
        assert!(seen.insert(row["versionId"].as_str().unwrap()));
        if row["state"] == "reviewable" {
            latest.push(&row["versionId"]);
        }
    }
    assert_eq!(latest, [&root["operationId"]]);
    assert!(
        f.call(envelope(
            json!({"type":"history","after":Uuid::new_v4().to_string()})
        ))
        .is_err()
    );
}

#[tokio::test]
#[ignore = "requires a hosted Linux desktop profile with separate real SQLite connections"]
async fn orchestration_native_note_versions_require_an_idle_original_editor_and_keep_exact_one_level_undo()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    use crate::orchestration::worker_sessions::Scope;
    let mut f = setup();
    f.editor.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    let second = Connection::open(f.dir.join("notes.db")).unwrap();
    db::init_db(&second).unwrap();
    let root = f.create();
    let target = id(&root);
    let draft = edit(&f, &root, UPDATED);
    let request = confirm(&draft);
    // Drop the reply and reopen. Only the read-back pair can prove the
    // changed text. Reusing the old approval is never permitted.
    drop(f.call(request.clone()).unwrap());
    f.restart();
    assert!(f.call(request).is_err());
    assert_eq!(status(&f, &draft), "reviewable");
    assert_eq!(
        source::select(&second, Scope::NoteRead, NAME, f.entry.vault_epoch())
            .unwrap()
            .output(),
        json!({"title":NAME,"body":UPDATED})
    );
    let undo = f.call(read(&draft, "undo")).unwrap();
    assert!(
        f.request(confirm(&undo))
            .apply(&f.entry, f.entry.vault_epoch(), &f.editor, || false)
            .is_err()
    );
    assert_eq!(
        db::get_note(&second, target).unwrap().unwrap().body,
        UPDATED
    );
    let undo = f.call(read(&draft, "undo")).unwrap();
    let restored = f.call(confirm(&undo)).unwrap();
    assert_eq!(db::get_note(&second, target).unwrap().unwrap().body, BODY);
    assert!(backup(&f, target).is_none());
    let latest = change(&f, &restored, NEXT);
    let undo = f.call(read(&latest, "undo")).unwrap();
    db::save_content(&second, target, NAME, UPDATED, NAME, NEXT).unwrap();
    db::save_content(&second, target, NAME, NEXT, NAME, UPDATED).unwrap();
    assert!(f.call(confirm(&undo)).is_err());
    f.restart();
    assert_eq!(status(&f, &latest), "retired");
    assert!(backup(&f, target).is_none());
    assert!(f.call(read(&latest, "undo")).is_err());
    assert_eq!(f.item(&f.original).body, "Another draft");
}

#[tokio::test]
async fn r661_monotonic_deadline_rejects_both_source_and_final_review_without_moving_the_ordinary_body()
 {
    let f = setup();
    let root = f.create();
    let source = f.call(read(&root, "update")).unwrap();
    f.entry.worker_sessions.note_owner.version.expire();
    assert!(f.call(pending(&source, UPDATED)).is_err());
    let final_view = edit(&f, &root, UPDATED);
    f.entry.worker_sessions.note_owner.version.expire();
    assert!(f.call(confirm(&final_view)).is_err());
    assert_eq!(f.item(id(&root)).body, BODY);
    assert!(backup(&f, id(&root)).is_none());
    assert_eq!(status(&f, &root), "reviewable");
}
