//! Forged targets, lifecycle changes, interrupted commits and portable data.
use super::*;

#[tokio::test]
async fn r876_full_redo_projection_and_separate_consent_are_required_even_for_an_empty_other_side()
{
    let f = setup();
    let (root, original, middle) = branch(&f);
    let end = step(&f, &middle, "undo", BODY);
    let initial = backup(&f, id(&root));
    for issue in 0..18 {
        let review = open(&f, &end, "redo");
        let mut op = approve(&review);
        match issue {
            0 => {
                op.as_object_mut().unwrap().remove("acknowledgeRedo");
            }
            1 => op["acknowledgeRedo"] = json!(false),
            2 => op["version"]["acknowledgeHistory"] = json!(false),
            3 => op["version"]["acknowledgePublic"] = json!(false),
            4 => op["version"]["editorIdle"] = json!(false),
            5 => op["version"]["mode"] = json!("undo"),
            6 => op["version"]["createdBy"] = original["operationId"].clone(),
            7 => op["version"]["versionId"] = middle["operationId"].clone(),
            8 => op["reviewed"]["redo"]["entries"]
                .as_array_mut()
                .unwrap()
                .reverse(),
            9 => op["reviewed"]["redo"]["entries"][1]["versionId"] = end["operationId"].clone(),
            10 => op["reviewed"]["redo"]["entries"][1]["bytes"] = json!(1),
            11 => op["reviewed"]["redo"]["entries"][0]["authorizedAtMs"] = json!(1),
            12 => op["reviewed"]["redo"]["nextCount"] = json!(0),
            13 => op["reviewed"]["redo"]["nextBytes"] = json!(0),
            14 => op["reviewed"]["redo"]["bytes"] = json!(0),
            15 => op["reviewed"]["nextBytes"] = json!(0),
            16 => {
                op["reviewed"].as_object_mut().unwrap().remove("redo");
            }
            _ => {
                op.as_object_mut().unwrap().remove("reviewed");
            }
        }
        assert!(f.call(op).is_err(), "{issue}");
        assert!(f.call(approve(&review)).is_err());
        assert_eq!(f.item(id(&root)).body, BODY);
        assert_eq!(backup(&f, id(&root)), initial);
    }
    let review = open(&f, &end, "redo");
    assert!(f.call(timeline(pending(&review, FINAL))).is_err());
    assert!(f.call(approve(&review)).is_err());
    assert_eq!(backup(&f, id(&root)), initial);
}

#[tokio::test]
async fn r876_main_owner_envelope_accepts_no_custom_revision_worker_body_or_rollback_depth() {
    let f = setup();
    let (_, _, middle) = branch(&f);
    let main = f.entry.subscribe("main").unwrap();
    assert!(main.capabilities.iter().any(|s| s == "notes.ownerRedo"));
    let other = f.entry.subscribe("detached-notes").unwrap();
    assert!(!other.capabilities.iter().any(|s| s == "notes.ownerRedo"));
    let mut unauthorized = f.request(inspect(&middle, "redo"));
    unauthorized.subscription_id = other.subscription_id;
    assert!(unauthorized.sole_editor());
    assert!(
        unauthorized
            .apply(&f.entry, f.entry.vault_epoch(), &f.editor, || true)
            .is_err()
    );
    let view = open(&f, &middle, "redo");
    let layer = view["retention"]["redo"]["entries"][0].clone();
    for issue in 0..11 {
        let mut op = approve(&view);
        match issue {
            0 => op["version"]["targetVersionId"] = layer["versionId"].clone(),
            1 => op["version"]["depth"] = json!(1),
            2 => op["version"]["body"] = json!(FINAL),
            3 => op["version"]["noteId"] = view["noteId"].clone(),
            4 => op["taskId"] = json!("worker"),
            5 => op["type"] = json!("versionHistory"),
            6 => op["reviewed"]["redo"] = Value::Null,
            7 => op["reviewed"]["redo"]["entries"] = json!(vec![layer.clone(); 5]),
            8 => op["reviewed"]["redo"]["entries"][0]["text"] = json!(BODY),
            9 => op["reviewed"]["redo"]["entries"][0]["bytes"] = json!(16385),
            _ => op["reviewed"]["redo"]["entries"][0]["versionId"] = json!("ordinary"),
        }
        assert!(
            serde_json::from_value::<Request>(json!({
                "generation":"g","subscriptionId":f.subscription,"owner":op
            }))
            .is_err(),
            "{issue}"
        );
    }
    let mut bypass = inspect(&middle, "redo");
    bypass["acknowledgeRedo"] = json!(true);
    assert!(f.call(bypass).is_err());
}

#[tokio::test]
async fn r876_stale_editor_epoch_subscription_profile_and_expired_preview_do_not_grant_redo() {
    let mut f = setup();
    let (root, _, middle) = branch(&f);
    let initial = backup(&f, id(&root));
    let epoch = f.entry.vault_epoch();
    let review = open(&f, &middle, "redo");
    let locked = f.request(approve(&review));
    assert!(locked.sole_editor());
    assert!(locked.apply(&f.entry, epoch, &f.editor, || false).is_err());
    let detached = open(&f, &middle, "redo");
    let mut request = f.request(approve(&detached));
    request.subscription_id = f.entry.subscribe("main").unwrap().subscription_id;
    assert!(request.apply(&f.entry, epoch, &f.editor, || true).is_err());
    assert!(f.entry.unsubscribe(&f.subscription));
    f.subscription = f.entry.subscribe("main").unwrap().subscription_id;
    assert!(f.call(approve(&detached)).is_err());
    let old = open(&f, &middle, "redo");
    f.entry.worker_sessions.note_owner.version.expire();
    assert!(f.call(approve(&old)).is_err());
    let active = open(&f, &middle, "redo");
    let mut wrong = f.request(approve(&active));
    wrong.generation = "other".into();
    assert!(wrong.apply(&f.entry, epoch, &f.editor, || true).is_err());
    let foreign = setup();
    assert!(foreign.call(approve(&active)).is_err());
    assert!(foreign.call(inspect(&middle, "redo")).is_err());
    f.entry.on_vault_locked(now_ms()).unwrap();
    assert!(f.call(approve(&active)).is_err());
    assert_eq!(backup(&f, id(&root)), initial);
    assert_eq!(f.item(id(&root)).body, UPDATED);
}

#[tokio::test]
async fn r876_ordinary_edit_relation_and_archive_aba_retire_both_directions_without_changing_the_editor()
 {
    for fault in ["ordinary", "link", "archive"] {
        let mut f = setup();
        let (root, _, middle) = branch(&f);
        let note = id(&root);
        let view = open(&f, &middle, "redo");
        let other = Connection::open(f.dir.join("notes.db")).unwrap();
        match fault {
            "ordinary" => {
                db::save_content(&other, note, NAME, BODY, NAME, UPDATED).unwrap();
                db::save_content(&other, note, NAME, UPDATED, NAME, BODY).unwrap();
            }
            "link" => {
                let tag = f.item(note).tags[0].id.clone();
                other
                    .execute("DELETE FROM note_tag_links WHERE note_id=?1", [note])
                    .unwrap();
                other
                    .execute(
                        "INSERT INTO note_tag_links(note_id,tag_id) VALUES(?1,?2)",
                        params![note, tag],
                    )
                    .unwrap();
            }
            _ => {
                db::archive_note(&other, note, true).unwrap().unwrap();
                db::archive_note(&other, note, false).unwrap().unwrap();
            }
        }
        assert!(f.call(approve(&view)).is_err());
        assert!(backup(&f, note).is_none());
        f.restart();
        let retired = lookup(&f, &middle);
        assert_eq!(retired["state"], "retired");
        assert_eq!(retired["undoDepth"], 0);
        assert_eq!(retired["redoDepth"], 0);
        for mode in ["undo", "redo", "update"] {
            assert!(f.call(inspect(&middle, mode)).is_err());
        }
        assert!(f.call(check(&root)).is_err());
        assert_eq!(f.item(note).body, UPDATED);
    }
}

#[tokio::test]
async fn r876_redo_rechecks_the_farthest_future_segment_and_every_original_grant_before_writing() {
    for fault in [
        "tail", "extra", "length", "closed", "binding", "audit", "policy", "past", "label",
    ] {
        let mut f = setup();
        let (root, second, middle) = branch(&f);
        let head = step(&f, &middle, "undo", BODY);
        let view = open(&f, &head, "redo");
        match fault {
            "tail"=>{
                f.editor.execute("UPDATE note_owner_copies SET revision_body=?1",[format!("{UPDATED}{}","X".repeat(NEXT.len()))]).unwrap();
            },
            "extra"=>f.editor.execute_batch("UPDATE note_owner_copies SET revision_body=revision_body||'extra'").unwrap(),
            "length"=>f.agent_sql(&format!(
                "UPDATE settings SET value_json=json_set(value_json,'$.history.future[1].bytes',1) WHERE key='notes.owner.version.v1.{}'",
                head["operationId"].as_str().unwrap())),
            "closed"=>f.editor.execute_batch("UPDATE note_owner_copies SET revision_open=0,revision_body=NULL").unwrap(),
            "binding"=>f.editor.execute_batch("UPDATE note_owner_copies SET revision_binding='foreign'").unwrap(),
            "audit"=>f.agent_sql(&format!("DELETE FROM audit_log WHERE operation_id='{}'",second["operationId"].as_str().unwrap())),
            "policy"=>f.agent_sql("UPDATE audit_log SET policy='notes.owner.version.v2' WHERE policy='notes.owner.version.v3'"),
            "past"=>f.agent_sql("DELETE FROM settings WHERE key GLOB 'notes.owner.v1.*'"),
            _=>f.editor.execute_batch("INSERT INTO note_tags VALUES('duplicate','Agent-Public',NULL,1,1)").unwrap(),
        }
        assert!(f.call(approve(&view)).is_err(), "{fault}");
        f.restart();
        for mode in ["undo", "redo", "update"] {
            assert!(f.call(inspect(&head, mode)).is_err(), "{fault}");
        }
        assert_eq!(f.item(id(&root)).body, BODY);
    }
}

#[tokio::test]
async fn r876_unpaired_agent_decision_never_consumes_a_redo_or_becomes_an_applied_effect() {
    let mut f = setup();
    let (root, _, middle) = branch(&f);
    let original = backup(&f, id(&root));
    let view = open(&f, &middle, "redo");
    let n = std::cell::Cell::new(0);
    let request = f.request(approve(&view));
    let result = request.apply(&f.entry, f.entry.vault_epoch(), &f.editor, || {
        n.set(n.get() + 1);
        n.get() < 4
    });
    assert!(result.is_err());
    assert_eq!(n.get(), 4);
    assert_eq!(backup(&f, id(&root)), original);
    f.restart();
    let unpaired = lookup(&f, &view);
    assert_eq!(unpaired["kind"], "redo");
    assert_eq!(unpaired["state"], "unverified");
    assert_eq!(unpaired["undoDepth"], 0);
    assert_eq!(unpaired["redoDepth"], 0);
    assert_eq!(lookup(&f, &middle)["redoDepth"], 1);
    assert!(f.call(approve(&view)).is_err());
    assert!(f.call(inspect(&view, "redo")).is_err());
    let retry = open(&f, &middle, "redo");
    assert_ne!(retry["operationId"], view["operationId"]);
    f.agent_sql("CREATE TRIGGER reject_redo AFTER INSERT ON audit_log WHEN NEW.policy='notes.owner.version.v3' BEGIN SELECT RAISE(ABORT,'stop'); END;");
    assert!(f.call(approve(&retry)).is_err());
    assert_eq!(backup(&f, id(&root)), original);
    assert_eq!(f.item(id(&root)).body, UPDATED);
    f.agent_sql("DROP TRIGGER reject_redo");
    let accepted = step(&f, &middle, "redo", NEXT);
    assert_eq!(lookup(&f, &accepted)["undoDepth"], 2);
    assert_eq!(lookup(&f, &accepted)["redoDepth"], 0);
}

#[tokio::test]
async fn r876_portable_backup_omits_local_redo_grants_pending_decisions_and_both_private_bodies() {
    let f = setup();
    let (root, _, middle) = branch(&f);
    let view = open(&f, &middle, "redo");
    let path = f._root.path().join("copy.db");
    f.entry
        .store_guard()
        .unwrap()
        .backup_to_path(&path)
        .unwrap();
    let copy = Connection::open(path).unwrap();
    let count: i64 = copy
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'notes.owner.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    let audit: String = copy
        .query_row("SELECT group_concat(result) FROM audit_log", [], |r| {
            r.get(0)
        })
        .unwrap();
    for secret in [
        view["review"].as_str().unwrap(),
        view["operationId"].as_str().unwrap(),
        id(&root),
        BODY,
        UPDATED,
        NEXT,
        "revision_body",
        "retention",
        "future",
        "entries",
    ] {
        assert!(!audit.contains(secret));
    }
    assert_eq!(backup(&f, id(&root)), Some(format!("{BODY}{NEXT}")));
    assert_eq!(f.item(id(&root)).body, UPDATED);
}

#[tokio::test]
#[ignore = "Requires hosted Linux QA with disposable Notes WAL, a second ordinary reader and restart"]
async fn orchestration_native_note_timeline_reopens_lost_redo_receipts_and_retires_both_directions()
{
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    use crate::orchestration::worker_sessions::Scope;
    let mut f = setup();
    f.editor.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    let other = Connection::open(f.dir.join("notes.db")).unwrap();
    db::init_db(&other).unwrap();
    let (root, _, middle) = branch(&f);
    let note = id(&root);
    let mut current = step(&f, &middle, "undo", BODY);
    for (expected, depth) in [(UPDATED, 1), (NEXT, 0)] {
        f.restart();
        let view = open(&f, &current, "redo");
        let command = approve(&view);
        drop(f.call(command.clone()).unwrap());
        f.restart();
        assert!(f.call(command).is_err());
        let row = lookup(&f, &view);
        assert_eq!(row["kind"], "redo");
        assert_eq!(row["state"], "reviewable");
        assert_eq!(row["redoDepth"], depth);
        assert_eq!(db::get_note(&other, note).unwrap().unwrap().body, expected);
        assert_eq!(
            source::select(&other, Scope::NoteRead, NAME, f.entry.vault_epoch())
                .unwrap()
                .output(),
            json!({"title":NAME,"body":expected})
        );
        current = view;
    }
    let back = step(&f, &current, "undo", UPDATED);
    let branch = finish(&f, &revise(&f, &back, FINAL));
    assert!(f.call(inspect(&branch, "redo")).is_err());
    assert!(f.call(inspect(&back, "redo")).is_err());
    let fresh = step(&f, &branch, "undo", UPDATED);
    let stale = open(&f, &fresh, "redo");
    assert_eq!(stale["after"], FINAL);
    db::save_content(&other, note, NAME, NEXT, NAME, UPDATED).unwrap();
    db::save_content(&other, note, NAME, UPDATED, NAME, NEXT).unwrap();
    assert!(f.call(approve(&stale)).is_err());
    f.restart();
    assert_eq!(lookup(&f, &fresh)["state"], "retired");
    assert!(backup(&f, note).is_none());
    assert_eq!(db::get_note(&other, note).unwrap().unwrap().body, UPDATED);
}
