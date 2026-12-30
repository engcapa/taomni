//! Failure, transport and persistence boundaries of the separate owner route.
use super::*;

fn prepared(f: &Fixture) -> (Value, Value, Value) {
    let root = f.create();
    let first = update(f, &root, UPDATED);
    let next = update(f, &first, NEXT);
    (root, first, next)
}

#[tokio::test]
async fn r836_owner_checks_every_retained_slot_and_never_accepts_an_arbitrary_historical_target() {
    let f = setup();
    let (root, first, head) = prepared(&f);
    let body = backup(&f, id(&root));
    for invalid in 0..12 {
        let view = previous(&f, &head, UPDATED);
        let mut op = decision(&view);
        match invalid {
            0 => {
                op.as_object_mut().unwrap().remove("reviewed");
            }
            1 => op["reviewed"]["entries"][0]["versionId"] = root["operationId"].clone(),
            2 => op["reviewed"]["entries"][1]["versionId"] = first["operationId"].clone(),
            3 => op["reviewed"]["entries"][1]["bytes"] = json!(1),
            4 => op["reviewed"]["entries"][1]["authorizedAtMs"] = json!(1),
            5 => op["reviewed"]["entries"].as_array_mut().unwrap().reverse(),
            6 => op["reviewed"]["nextBytes"] = json!(0),
            7 => op["reviewed"]["nextCount"] = json!(0),
            8 => op["version"]["acknowledgeHistory"] = json!(false),
            9 => op["version"]["editorIdle"] = json!(false),
            10 => op["version"]["mode"] = json!("update"),
            _ => op["version"]["versionId"] = first["operationId"].clone(),
        }
        assert!(f.call(op).is_err(), "{invalid}");
        assert!(f.call(decision(&view)).is_err());
        assert_eq!(f.item(id(&root)).body, NEXT);
        assert_eq!(backup(&f, id(&root)), body);
    }
    let view = previous(&f, &head, UPDATED);
    for extra in [
        "targetVersionId",
        "noteId",
        "after",
        "body",
        "depth",
        "path",
    ] {
        let mut request = decision(&view);
        request["version"][extra] = json!("foreign");
        assert!(
            serde_json::from_value::<Request>(json!({
                "generation":"g","subscriptionId":f.subscription,"owner":request
            }))
            .is_err()
        );
    }
    assert!(f.call(confirm(&view)).is_err());
    assert!(
        f.call(series(envelope(
            json!({"type":"dismiss","review":view["review"]})
        )))
        .is_ok()
    );
    assert!(f.call(decision(&view)).is_err());
}

#[tokio::test]
async fn r836_conflict_or_ordinary_aba_retires_the_entire_chain_and_never_restores_archive_permission()
 {
    for issue in [
        "aba", "relation", "archive", "metadata", "pinned", "steps", "reminder", "delete",
    ] {
        let mut f = setup();
        let (root, _, head) = prepared(&f);
        let id = id(&root);
        let old = previous(&f, &head, UPDATED);
        let other = Connection::open(f.dir.join("notes.db")).unwrap();
        let tag = f.item(id).tags[0].id.clone();
        match issue {
            "aba" => {
                db::save_content(&other, id, NAME, BODY, NAME, NEXT).unwrap();
                db::save_content(&other, id, NAME, NEXT, NAME, BODY).unwrap();
            }
            "relation" => {
                other
                    .execute("DELETE FROM note_tag_links WHERE note_id=?1", [id])
                    .unwrap();
                other
                    .execute(
                        "INSERT INTO note_tag_links(note_id,tag_id) VALUES(?1,?2)",
                        params![id, tag],
                    )
                    .unwrap();
            }
            "archive" => {
                db::archive_note(&other, id, true).unwrap().unwrap();
                db::archive_note(&other, id, false).unwrap().unwrap();
            }
            "metadata" => {
                other
                    .execute("UPDATE note_tags SET name='private' WHERE id=?1", [&tag])
                    .unwrap();
                other
                    .execute(
                        "UPDATE note_tags SET name='agent-public' WHERE id=?1",
                        [&tag],
                    )
                    .unwrap();
            }
            "pinned" => {
                other
                    .execute("UPDATE notes SET pinned=1 WHERE id=?1", [id])
                    .unwrap();
                other
                    .execute("UPDATE notes SET pinned=0 WHERE id=?1", [id])
                    .unwrap();
            }
            "reminder" => {
                other.execute("INSERT INTO note_alert_events(id,note_id,kind,state,fire_at,created_at,updated_at)
                  VALUES('a',?1,'due_soon','pending',1,1,1)",[id]).unwrap();
                other
                    .execute("DELETE FROM note_alert_events WHERE note_id=?1", [id])
                    .unwrap();
            }
            "steps" => {
                other
                    .execute(
                        "INSERT INTO note_steps(id,note_id,title,created_at,updated_at)
                         VALUES('s',?1,'public',1,1)",
                        [id],
                    )
                    .unwrap();
                other
                    .execute("DELETE FROM note_steps WHERE note_id=?1", [id])
                    .unwrap();
            }
            _ => db::delete_note(&other, id).unwrap(),
        }
        assert!(backup(&f, id).is_none());
        assert!(f.call(decision(&old)).is_err());
        f.restart();
        assert_eq!(row(&f, &head)["state"], "retired");
        assert_eq!(row(&f, &head)["undoDepth"], 0);
        assert!(f.call(selection(&head, "update")).is_err());
        assert!(f.call(selection(&head, "undo")).is_err());
        assert!(f.call(check(&root)).is_err());
    }
}

#[tokio::test]
async fn r836_reopening_rechecks_each_original_audit_raw_segment_and_parent_even_if_the_last_body_matches()
 {
    for issue in [
        "tail",
        "aggregate",
        "audit",
        "second",
        "identity",
        "policy",
        "tag",
        "gate",
    ] {
        let mut f = setup();
        let (root, first, head) = prepared(&f);
        let key = id(&root);
        match issue {
            "tail" => {
                let substitute = format!("{UPDATED}{}", "X".repeat(BODY.len()));
                f.editor
                    .execute(
                        "UPDATE note_owner_copies SET revision_body=?1",
                        [substitute],
                    )
                    .unwrap();
            }
            "aggregate" => f
                .editor
                .execute_batch("UPDATE note_owner_copies SET revision_body=revision_body||'extra'")
                .unwrap(),
            "audit" => f.agent_sql(&format!(
                "DELETE FROM audit_log WHERE operation_id='{}'",
                first["operationId"].as_str().unwrap()
            )),
            "second" => f.agent_sql(
                "UPDATE settings SET value_json=json_set(value_json,'$.history.entries[0].bytes',1)
                 WHERE key GLOB 'notes.owner.version.v1.*'",
            ),
            "identity" => f
                .editor
                .execute_batch("UPDATE note_owner_copies SET revision_binding='other'")
                .unwrap(),
            "policy" => f.agent_sql(
                "UPDATE audit_log SET policy='notes.owner.version.v1'
                 WHERE policy='notes.owner.version.v2'",
            ),
            "tag" => f
                .editor
                .execute_batch("INSERT INTO note_tags VALUES('another','Agent-Public',NULL,1,1)")
                .unwrap(),
            _ => f
                .editor
                .execute_batch("DROP TRIGGER note_owner_watch_notes_update")
                .unwrap(),
        }
        f.restart();
        assert!(f.call(selection(&head, "undo")).is_err(), "{issue}");
        assert!(f.call(selection(&head, "update")).is_err());
        assert!(f.call(read(&head, "update")).is_err());
        assert_eq!(f.item(key).body, NEXT);
    }
}

#[tokio::test]
async fn r836_interrupted_authorization_is_distinct_from_an_applied_step_and_cannot_retry_after_reopen()
 {
    let mut f = setup();
    let (root, _, head) = prepared(&f);
    let before = backup(&f, id(&root));
    let view = previous(&f, &head, UPDATED);
    let n = std::cell::Cell::new(0);
    let request = f.request(decision(&view));
    assert!(request.sole_editor());
    let result = request.apply(&f.entry, f.entry.vault_epoch(), &f.editor, || {
        n.set(n.get() + 1);
        n.get() < 4
    });
    assert!(result.is_err());
    assert_eq!(n.get(), 4);
    assert_eq!(backup(&f, id(&root)), before);
    assert_eq!(f.item(id(&root)).body, NEXT);
    f.restart();
    assert_eq!(row(&f, &view)["state"], "unverified");
    assert_eq!(row(&f, &view)["undoDepth"], 0);
    assert_eq!(row(&f, &head)["undoDepth"], 2);
    assert!(f.call(decision(&view)).is_err());
    assert!(f.call(selection(&view, "undo")).is_err());
    let next = previous(&f, &head, UPDATED);
    assert_ne!(next["operationId"], view["operationId"]);
    f.agent_sql(
        "CREATE TRIGGER reject_history AFTER INSERT ON audit_log
        WHEN NEW.policy='notes.owner.version.v2' BEGIN SELECT RAISE(ABORT,'stop'); END;",
    );
    assert!(f.call(decision(&next)).is_err());
    assert_eq!(backup(&f, id(&root)), before);
    assert_eq!(f.item(id(&root)).body, NEXT);
    f.agent_sql("DROP TRIGGER reject_history");
    let restored = consent(&f, &previous(&f, &head, UPDATED));
    assert_eq!(row(&f, &restored)["undoDepth"], 1);
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(BODY));
}

#[tokio::test]
async fn r836_stale_window_profile_subscription_and_vault_decisions_cannot_move_a_history_cursor() {
    let mut f = setup();
    let (root, _, head) = prepared(&f);
    let before = backup(&f, id(&root));
    let view = previous(&f, &head, UPDATED);
    let epoch = f.entry.vault_epoch();
    let denied = f.request(decision(&view));
    assert!(denied.sole_editor());
    assert!(denied.apply(&f.entry, epoch, &f.editor, || false).is_err());
    let old = previous(&f, &head, UPDATED);
    let other = f.entry.subscribe("main").unwrap().subscription_id;
    let mut req = f.request(decision(&old));
    req.subscription_id = other;
    assert!(req.apply(&f.entry, epoch, &f.editor, || true).is_err());
    assert!(f.entry.unsubscribe(&f.subscription));
    f.subscription = f.entry.subscribe("main").unwrap().subscription_id;
    assert!(f.call(decision(&old)).is_err());
    let expiring = previous(&f, &head, UPDATED);
    f.entry.worker_sessions.note_owner.version.expire();
    assert!(f.call(decision(&expiring)).is_err());
    let next = previous(&f, &head, UPDATED);
    let approved = decision(&next);
    let mut wrong = f.request(approved.clone());
    wrong.generation = "untrusted".into();
    assert!(wrong.apply(&f.entry, epoch, &f.editor, || true).is_err());
    let unrelated = setup();
    assert!(unrelated.call(approved.clone()).is_err());
    assert!(unrelated.call(selection(&head, "undo")).is_err());
    f.entry.on_vault_locked(now_ms()).unwrap();
    assert!(f.call(approved).is_err());
    assert_eq!(backup(&f, id(&root)), before);
    assert_eq!(f.item(id(&root)).body, NEXT);
}

#[tokio::test]
async fn r836_portable_agent_backup_contains_no_reusable_history_grants_body_or_pending_decision() {
    let f = setup();
    let (root, _, head) = prepared(&f);
    let view = previous(&f, &head, UPDATED);
    let copy = f._root.path().join("backup.db");
    f.entry
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let db = Connection::open(copy).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'notes.owner.*'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    let results: String = db
        .query_row("SELECT group_concat(result) FROM audit_log", [], |r| {
            r.get(0)
        })
        .unwrap();
    for forbidden in [
        view["operationId"].as_str().unwrap(),
        view["review"].as_str().unwrap(),
        id(&root),
        BODY,
        UPDATED,
        NEXT,
        "revision_body",
        "inheritedBytes",
        "retention",
    ] {
        assert!(!results.contains(forbidden));
    }
    assert_eq!(f.item(id(&root)).body, NEXT);
    assert_eq!(backup(&f, id(&root)).unwrap(), format!("{UPDATED}{BODY}"));
}

#[tokio::test]
#[ignore = "Requires disposable Linux desktop, real Notes WAL and a second ordinary SQLite editor"]
async fn orchestration_native_note_history_recovers_only_verified_steps_across_wal_reopen_and_editor_aba()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    use crate::orchestration::worker_sessions::Scope;
    let mut f = setup();
    f.editor.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    let other = Connection::open(f.dir.join("notes.db")).unwrap();
    db::init_db(&other).unwrap();
    let (root, _, head) = prepared(&f);
    let view = preview(&f, &head, FINAL);
    let command = decision(&view);
    drop(f.call(command.clone()).unwrap());
    f.restart();
    assert!(f.call(command).is_err());
    assert_eq!(row(&f, &view)["undoDepth"], 3);
    let mut current = view;
    for (position, expected) in [NEXT, UPDATED].into_iter().enumerate() {
        let history = previous(&f, &current, expected);
        current = consent(&f, &history);
        assert_eq!(
            db::get_note(&other, id(&root)).unwrap().unwrap().body,
            expected
        );
        assert_eq!(
            source::select(&other, Scope::NoteRead, NAME, f.entry.vault_epoch())
                .unwrap()
                .output(),
            json!({"title":NAME,"body":expected})
        );
        f.restart();
        assert_eq!(row(&f, &current)["undoDepth"], 2 - position);
        assert!(f.call(decision(&history)).is_err());
    }
    let stale = previous(&f, &current, BODY);
    db::save_content(&other, id(&root), NAME, FINAL, NAME, UPDATED).unwrap();
    db::save_content(&other, id(&root), NAME, UPDATED, NAME, FINAL).unwrap();
    assert!(f.call(decision(&stale)).is_err());
    f.restart();
    assert!(backup(&f, id(&root)).is_none());
    assert_eq!(row(&f, &current)["state"], "retired");
    assert_eq!(
        db::get_note(&other, id(&root)).unwrap().unwrap().body,
        UPDATED
    );
}

#[tokio::test]
async fn r836_only_the_main_owner_may_supply_a_bounded_per_step_confirmation() {
    let f = setup();
    let (root, _, head) = prepared(&f);
    let main = f.entry.subscribe("main").unwrap();
    assert!(main.capabilities.iter().any(|s| s == "notes.ownerHistory"));
    let other = f.entry.subscribe("detached-notes").unwrap();
    assert!(!other.capabilities.iter().any(|s| s == "notes.ownerHistory"));
    let mut read = f.request(selection(&head, "undo"));
    read.subscription_id = other.subscription_id;
    assert!(read.sole_editor());
    assert!(
        read.apply(&f.entry, f.entry.vault_epoch(), &f.editor, || true)
            .is_err()
    );
    let view = previous(&f, &head, UPDATED);
    let item = view["retention"]["entries"][0].clone();
    for fault in 0..7 {
        let mut request = decision(&view);
        match fault {
            0 => request["reviewed"]["entries"] = json!(vec![item.clone(); 5]),
            1 => request["reviewed"]["entries"][0]["bytes"] = json!(16_385),
            2 => request["reviewed"]["entries"][0]["versionId"] = json!("not-a-decision"),
            3 => request["reviewed"]["entries"][0]["body"] = json!("arbitrary"),
            4 => request["reviewed"]["targetVersionId"] = item["versionId"].clone(),
            5 => request["taskId"] = json!("worker"),
            _ => request["type"] = json!("version"),
        };
        assert!(
            serde_json::from_value::<Request>(json!({
                "generation":"g", "subscriptionId":f.subscription, "owner":request,
            }))
            .is_err(),
            "{fault}"
        );
    }
    assert_eq!(f.item(id(&root)).body, NEXT);
    assert_eq!(backup(&f, id(&root)), Some(format!("{UPDATED}{BODY}")));
    let mut dangerous = decision(&view);
    dangerous["reviewed"]["entries"][0]["bytes"] = json!(1);
    assert!(f.call(dangerous).is_err());
    assert!(f.call(decision(&view)).is_err());
    assert_eq!(f.item(id(&root)).body, NEXT);
}
