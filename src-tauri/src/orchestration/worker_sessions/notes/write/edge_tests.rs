use super::*;

#[tokio::test]
async fn r616_all_note_content_tag_step_and_alert_changes_retire_the_exact_version_even_after_aba()
{
    for change in [
        "body", "metadata", "tag", "links", "step", "alert", "same", "delete", "replace",
    ] {
        let mut f = setup();
        let result = f.create();
        let note = f.item(id(&result));
        let key = &note.id;
        let tag = &note.tags[0].id;
        match change {
            "body" => {
                f.editor
                    .execute("UPDATE notes SET body='later' WHERE id=?1", [key])
                    .unwrap();
                f.editor
                    .execute("UPDATE notes SET body=?1 WHERE id=?2", params![BODY, key])
                    .unwrap();
            }
            "metadata" => {
                f.editor
                    .execute("UPDATE notes SET priority=7 WHERE id=?1", [key])
                    .unwrap();
                f.editor
                    .execute("UPDATE notes SET priority=0 WHERE id=?1", [key])
                    .unwrap();
            }
            "tag" => {
                f.editor
                    .execute("UPDATE note_tags SET name='private' WHERE id=?1", [tag])
                    .unwrap();
                f.editor
                    .execute(
                        "UPDATE note_tags SET name='agent-public' WHERE id=?1",
                        [tag],
                    )
                    .unwrap();
            }
            "links" => {
                db::set_note_tags(&f.editor, key, &[]).unwrap();
                db::set_note_tags(&f.editor, key, std::slice::from_ref(tag)).unwrap();
            }
            "step" => {
                f.editor
                    .execute(
                        "INSERT INTO note_steps VALUES('s',?1,'check',NULL,1,1,1)",
                        [key],
                    )
                    .unwrap();
                f.editor.execute("DELETE FROM note_steps", []).unwrap();
            }
            "alert" => {
                f.editor
                    .execute(
                        "INSERT INTO note_alert_events VALUES('a',?1,'test','pending',1,NULL,1,1)",
                        [key],
                    )
                    .unwrap();
                f.editor
                    .execute("DELETE FROM note_alert_events", [])
                    .unwrap();
            }
            "same" => {
                f.editor
                    .execute("UPDATE notes SET body=body WHERE id=?1", [key])
                    .unwrap();
            }
            "replace" => {
                f.editor
                    .execute(
                        "INSERT OR REPLACE INTO notes SELECT * FROM notes WHERE id=?1",
                        [key],
                    )
                    .unwrap();
            }
            _ => db::delete_note(&f.editor, key).unwrap(),
        }
        if !matches!(change, "delete" | "replace") {
            assert_eq!(json!(f.item(key)), json!(note), "{change}")
        }
        f.restart();
        assert_eq!(f.first(&result)["state"], "changed", "{change}");
        assert!(f.call(check(&result)).is_err(), "{change}");
    }
}

#[tokio::test]
async fn r616_an_intervening_editor_commit_even_on_another_note_and_busy_writer_require_new_reviews()
 {
    let f = setup();
    let stage = f.review();
    let key = &f.original;
    f.editor
        .execute("UPDATE notes SET title='Updated' WHERE id=?1", [key])
        .unwrap();
    f.editor
        .execute("UPDATE notes SET title='Existing' WHERE id=?1", [key])
        .unwrap();
    assert!(f.call(apply(&stage)).is_err());
    let fresh = f.review();
    f.editor.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(f.call(apply(&fresh)).is_err());
    f.editor.execute_batch("ROLLBACK").unwrap();
    assert_eq!(f.count(), 1);
    let done = f.create();
    let undo = f.archive(&done);
    f.editor
        .execute(
            "UPDATE notes SET body='Saved elsewhere' WHERE id=?1",
            [id(&done)],
        )
        .unwrap();
    assert!(f.call(apply(&undo)).is_err());
    assert_eq!(f.first(&done)["state"], "changed");
    let current = f.item(id(&done));
    assert_eq!(current.body, "Saved elsewhere");
    assert!(current.archived_at.is_none());
}

#[tokio::test]
async fn r616_detached_editor_and_interrupted_after_authorization_never_replay_archive() {
    let mut f = setup();
    let result = f.create();
    let mut view = check(&result);
    view["confirmed"] = json!(false);
    assert!(f.call(view).is_err());
    let epoch = f.entry.vault_epoch();
    assert!(
        f.request(check(&result))
            .apply(&f.entry, epoch, &f.editor, || false)
            .is_err()
    );
    let first = f.archive(&result);
    let invoked = std::cell::Cell::new(0);
    let reply = f
        .request(apply(&first))
        .apply(&f.entry, epoch, &f.editor, || {
            invoked.set(invoked.get() + 1);
            invoked.get() == 1
        });
    assert!(reply.is_err());
    assert_eq!(invoked.get(), 2);
    assert!(f.item(id(&result)).archived_at.is_none());
    f.restart();
    assert_eq!(f.first(&result)["state"], "created");
    assert_eq!(f.first(&first)["state"], "unverified");
    assert!(f.call(apply(&first)).is_err());
    let fresh = f.archive(&result);
    let receipt = f.call(apply(&fresh)).unwrap();
    assert_eq!(f.first(&first)["state"], "unverified");
    assert_eq!(f.first(&receipt)["state"], "archived");
    assert_eq!(f.first(&result)["state"], "archived");
}

#[tokio::test]
async fn r616_notes_and_receipt_are_rolled_back_when_either_agent_approval_fails() {
    let f = setup();
    let abort = "CREATE TRIGGER stop_decision BEFORE INSERT ON audit_log
        WHEN NEW.policy='notes.owner.write.v1' BEGIN SELECT RAISE(ABORT,'refused');END;";
    f.agent_sql(abort);
    let first = f.review();
    assert!(f.call(apply(&first)).is_err());
    assert_eq!(f.count(), 1);
    assert!(f.history()["items"].as_array().unwrap().is_empty());
    assert_eq!(
        f.editor
            .query_row("SELECT count(*) FROM note_owner_copies", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    f.agent_sql("DROP TRIGGER stop_decision");
    let result = f.create();
    f.agent_sql(abort);
    let second = f.archive(&result);
    assert!(f.call(apply(&second)).is_err());
    assert_eq!(f.first(&result)["state"], "created");
    assert!(f.item(id(&result)).archived_at.is_none());
    assert_eq!(f.history()["items"].as_array().unwrap().len(), 1);
    f.agent_sql("DROP TRIGGER stop_decision");
    assert!(f.call(apply(&second)).is_err());
}

#[tokio::test]
async fn r616_corrupt_approval_or_receipt_and_duplicate_or_missing_audit_cannot_grant_undo() {
    for flaw in [
        "missing", "receipt", "audit", "pair", "many", "time", "result",
    ] {
        let f = setup();
        let result = f.create();
        match flaw{
            "missing"=>{f.editor.execute("DELETE FROM note_owner_copies",[]).unwrap();}
            "receipt"=>{f.editor.execute("UPDATE note_owner_copies SET binding='wrong'",[]).unwrap();}
            "audit"=>f.agent_sql("DELETE FROM audit_log WHERE policy='notes.owner.write.v1'"),
            "pair"=>f.agent_sql("DELETE FROM settings WHERE key GLOB 'notes.owner.v1.*'"),
            "many"=>f.agent_sql("INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='notes.owner.write.v1'"),
            "time"=>f.agent_sql("UPDATE settings SET updated_at=3 WHERE key GLOB 'notes.owner.v1.*'"),
            _=>f.agent_sql("UPDATE audit_log SET result='{}' WHERE policy='notes.owner.write.v1'")
        }
        assert!(f.call(check(&result)).is_err(), "{flaw}");
        assert!(f.item(id(&result)).archived_at.is_none());
        if matches!(flaw, "missing" | "receipt") {
            assert_eq!(f.first(&result)["state"], "unverified")
        }
    }
}

#[tokio::test]
async fn r616_only_the_verified_guard_schema_and_original_editor_handle_can_stage_writes() {
    for injected in [
        "DROP TRIGGER note_owner_watch_notes_update",
        "DROP TRIGGER note_owner_watch_note_tag_links_delete",
        "CREATE TRIGGER rewrite AFTER INSERT ON notes BEGIN UPDATE notes SET body='different';END;",
        "CREATE VIEW shadow AS SELECT * FROM notes",
    ] {
        let f = setup();
        f.editor.execute_batch(injected).unwrap();
        db::init_db(&f.editor).unwrap();
        assert!(f.call(draft(NAME)).is_err());
        assert_eq!(f.count(), 1);
    }
    let f = setup();
    let foreign = Connection::open(f.dir.join("other.db")).unwrap();
    db::init_db(&foreign).unwrap();
    tag(&foreign);
    assert!(
        f.request(draft(NAME))
            .apply(&f.entry, 1, &foreign, || true)
            .is_err()
    );
    let preview = f.review();
    let path = f.dir.join("notes.db");
    std::fs::rename(&path, f.dir.join("kept.db")).unwrap();
    std::fs::copy(f.dir.join("kept.db"), &path).unwrap();
    assert!(f.call(apply(&preview)).is_err());
    assert!(f.call(draft(NAME)).is_err());
    assert_eq!(f.count(), 1);
}

#[tokio::test]
async fn r616_backup_strips_per_instance_permissions_and_an_unpaired_restore_cannot_reuse_receipts()
{
    let f = setup();
    let result = f.create();
    let target = f._root.path().join("export.db");
    f.entry
        .store_guard()
        .unwrap()
        .backup_to_path(&target)
        .unwrap();
    let export = Connection::open(&target).unwrap();
    let count: i64 = export
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'notes.owner.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    let restored = f._root.path().canonicalize().unwrap().join("restore");
    crate::orchestration::store::snapshot::Directory::create(&restored).unwrap();
    drop(export);
    std::fs::copy(target, restored.join("orchestration.db")).unwrap();
    std::fs::copy(f.dir.join("notes.db"), restored.join("notes.db")).unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(&restored, "restored").unwrap());
    let editor = Connection::open(restored.join("notes.db")).unwrap();
    let subscription = owner.subscribe("main").unwrap().subscription_id;
    let mut fresh = f.request(check(&result));
    fresh.generation = "restored".into();
    fresh.subscription_id = subscription;
    assert!(
        fresh
            .apply(&owner, owner.vault_epoch(), &editor, || true)
            .is_err()
    );
    assert_eq!(
        db::get_note(&editor, id(&result)).unwrap().unwrap().body,
        BODY
    );
    assert_eq!(f.first(&result)["state"], "created");
}

#[tokio::test]
async fn r616_owner_history_paginates_over_exact_original_permissions_without_content_or_duplicates()
 {
    let f = setup();
    let mut expected = std::collections::BTreeSet::new();
    for i in 0..12 {
        let preview = f.call(draft(&format!("Atlas {i}"))).unwrap();
        let result = f.call(apply(&preview)).unwrap();
        expected.insert(result["operationId"].as_str().unwrap().to_owned());
    }
    let first = f.history();
    let items = first["items"].as_array().unwrap();
    assert_eq!(first["more"], true);
    assert_eq!(items.len(), 10);
    let rest = f
        .call(json!({"type":"history","after":items.last().unwrap()["operationId"]}))
        .unwrap();
    assert_eq!(rest["more"], false);
    assert_eq!(rest["items"].as_array().unwrap().len(), 2);
    for row in items.iter().chain(rest["items"].as_array().unwrap()) {
        assert!(expected.remove(row["operationId"].as_str().unwrap()));
        assert_eq!(row["state"], "created");
        assert!(!row.to_string().contains("Atlas"));
    }
    assert!(expected.is_empty());
}

#[tokio::test]
async fn r616_an_interrupted_creation_has_no_note_even_when_the_separate_authorization_survived() {
    let mut f = setup();
    let epoch = f.entry.vault_epoch();
    assert!(
        f.request(draft(NAME))
            .apply(&f.entry, epoch, &f.editor, || false)
            .is_err()
    );
    let opening = f.review();
    let checks = std::cell::Cell::new(0);
    assert!(
        f.request(apply(&opening))
            .apply(&f.entry, epoch, &f.editor, || {
                checks.set(checks.get() + 1);
                checks.get() == 1
            })
            .is_err()
    );
    assert_eq!(checks.get(), 2);
    assert_eq!(f.count(), 1);
    f.restart();
    assert_eq!(f.first(&opening)["state"], "unverified");
    assert!(f.call(apply(&opening)).is_err());
    assert!(f.call(check(&opening)).is_err());
    let fresh = f.create();
    assert_ne!(fresh["operationId"], opening["operationId"]);
    assert_eq!(f.first(&opening)["state"], "unverified");
    assert_eq!(f.first(&fresh)["state"], "created");
    assert_eq!(f.count(), 2);
}
