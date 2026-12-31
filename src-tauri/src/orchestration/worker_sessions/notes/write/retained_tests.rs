//! Never accept text, a stale version or a jump in the undo history.
use super::*;

fn pick(view: &Value, side: &str, index: usize) -> Value {
    let retention = &view["retention"];
    let list = if side == "undo" {
        retention
    } else {
        &retention["redo"]
    };
    timeline(envelope(json!({
        "type":"previewRetained","review":view["review"],
        "versionId":view["versionId"],"createdBy":view["createdBy"],"confirmed":true,
        "selected":{"side":side,"index":index,"entry":list["entries"][index]}
    })))
}

fn copy(f: &Fixture, head: &Value, side: &str, index: usize, expected: &str) -> Value {
    let source = open(f, head, "update");
    assert!(source.get("selected").is_none());
    let command = pick(&source, side, index);
    let result = f.call(command.clone()).unwrap();
    assert!(f.call(command.clone()).is_err());
    assert_eq!(result["selected"], command["version"]["selected"]);
    assert_eq!(result["status"], "review");
    assert_eq!(result["after"], expected);
    assert_ne!(result["review"], source["review"]);
    for name in [
        "operationId",
        "noteId",
        "versionId",
        "createdBy",
        "before",
        "title",
        "mode",
        "expiresAtMs",
        "retention",
    ] {
        assert_eq!(result[name], source[name], "{name}");
    }
    assert_eq!(f.item(id(head)).body, result["before"].as_str().unwrap());
    result
}

fn accept(view: &Value) -> Value {
    let mut op = approve(view);
    op["version"]["selected"] = view["selected"].clone();
    op
}

fn publish(f: &Fixture, view: &Value) -> Value {
    let command = accept(view);
    let result = f.call(command.clone()).unwrap();
    assert!(f.call(command).is_err());
    assert_eq!(result["status"], "updated");
    assert_eq!(result["mode"], "update");
    assert_eq!(result["previousKept"], true);
    assert_eq!(result["nextKept"], false);
    for key in [
        "selected",
        "operationId",
        "versionId",
        "createdBy",
        "retention",
        "noteId",
        "review",
    ] {
        assert_eq!(result[key], view[key], "{key}");
    }
    for key in ["before", "after", "body", "title"] {
        assert!(result.get(key).is_none());
    }
    result
}

#[tokio::test]
async fn r1421_older_utf8_body_becomes_a_new_update_with_the_current_text_as_its_inverse() {
    let mut f = setup();
    let root = f.create();
    let first = finish(&f, &revise(&f, &root, "公开计划第一版"));
    let second = finish(&f, &revise(&f, &first, "下一步讨论"));
    let current = finish(&f, &revise(&f, &second, FINAL));
    let view = copy(&f, &current, "undo", 1, "公开计划第一版");
    assert_eq!(view["selected"]["entry"]["versionId"], first["operationId"]);
    let next = publish(&f, &view);
    assert_eq!(f.item(id(&root)).body, "公开计划第一版");
    f.restart();
    let row = lookup(&f, &next);
    assert_eq!(row["kind"], "update");
    assert_eq!(row["undoDepth"], 4);
    assert_eq!(row["redoDepth"], 0);
    let undone = step(&f, &next, "undo", FINAL);
    step(&f, &undone, "redo", "公开计划第一版");
}

#[tokio::test]
async fn r1421_copying_a_distant_redo_drops_the_forward_branch_only_on_confirmed_commit() {
    let f = setup();
    let (root, _, middle) = branch(&f);
    let head = step(&f, &middle, "undo", BODY);
    let before = backup(&f, id(&root));
    let view = copy(&f, &head, "redo", 1, NEXT);
    assert_eq!(view["retention"]["redo"]["evicted"], 2);
    assert_eq!(view["retention"]["redo"]["nextCount"], 0);
    assert_eq!(before, backup(&f, id(&root)));
    let result = publish(&f, &view);
    assert_eq!(f.item(id(&root)).body, NEXT);
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(BODY));
    assert!(f.call(inspect(&result, "redo")).is_err());
    assert!(f.call(inspect(&head, "update")).is_err());
    step(&f, &result, "undo", BODY);
}

#[tokio::test]
async fn r1421_selection_must_identify_a_current_layer_by_direction_position_decision_time_and_length()
 {
    let f = setup();
    let (root, _, head) = branch(&f);
    let before = backup(&f, id(&root));
    for issue in 0..10 {
        let source = open(&f, &head, "update");
        let good = pick(&source, "redo", 0);
        let mut bad = good.clone();
        let cmd = &mut bad["version"];
        match issue {
            0 => cmd["confirmed"] = json!(false),
            1 => cmd["versionId"] = root["operationId"].clone(),
            2 => cmd["createdBy"] = head["operationId"].clone(),
            3 => cmd["selected"]["side"] = json!("undo"),
            4 => cmd["selected"]["index"] = json!(1),
            5 => cmd["selected"]["index"] = json!(255),
            6 => cmd["selected"]["entry"]["bytes"] = json!(1),
            7 => cmd["selected"]["entry"]["authorizedAtMs"] = json!(1),
            8 => cmd["selected"]["entry"]["versionId"] = root["operationId"].clone(),
            _ => cmd["selected"]["entry"] = source["retention"]["entries"][0].clone(),
        }
        assert!(f.call(bad).is_err(), "{issue}");
        assert!(f.call(good).is_err());
        assert_eq!(backup(&f, id(&root)), before);
    }
    assert_eq!(f.item(id(&root)).body, UPDATED);
}

#[tokio::test]
async fn r1421_commit_requires_the_selected_layer_the_whole_retention_and_each_confirmation() {
    let f = setup();
    let (root, _, head) = branch(&f);
    let before = backup(&f, id(&root));
    for issue in 0..10 {
        let view = copy(&f, &head, "redo", 0, NEXT);
        let mut bad = accept(&view);
        match issue {
            0 => bad = approve(&view),
            1 => bad["version"]["selected"]["side"] = json!("undo"),
            2 => bad["version"]["selected"]["entry"]["bytes"] = json!(99),
            3 => bad["version"]["selected"]["index"] = json!(1),
            4 => bad["version"]["acknowledgePublic"] = json!(false),
            5 => bad["version"]["acknowledgeHistory"] = json!(false),
            6 => bad["version"]["editorIdle"] = json!(false),
            7 => bad["version"]["confirmed"] = json!(false),
            8 => bad["acknowledgeRedo"] = json!(false),
            _ => bad["reviewed"]["redo"]["evicted"] = json!(0),
        }
        assert!(f.call(bad).is_err(), "{issue}");
        assert!(f.call(accept(&view)).is_err());
    }
    let ordinary = revise(&f, &head, FINAL);
    let mut forged = approve(&ordinary);
    forged["version"]["selected"] = pick(&ordinary, "undo", 0)["version"]["selected"].clone();
    assert!(f.call(forged).is_err());
    assert_eq!(f.item(id(&root)).body, UPDATED);
    assert_eq!(backup(&f, id(&root)), before);
}

#[tokio::test]
async fn r1421_legacy_wire_or_worker_text_cannot_become_a_retained_review() {
    let f = setup();
    let (root, _, head) = branch(&f);
    let source = open(&f, &head, "update");
    for issue in 0..8 {
        let mut bad = pick(&source, "undo", 0);
        match issue {
            0 => bad["version"]["body"] = json!(BODY),
            1 => bad["version"]["selected"]["entry"]["body"] = json!(BODY),
            2 => bad["version"]["selected"]["side"] = json!("hidden"),
            3 => bad["version"]["selected"]["index"] = json!(-1),
            4 => bad["version"]["selected"]["index"] = json!(256),
            5 => bad["version"]["selected"] = Value::Null,
            6 => bad["taskId"] = json!("worker"),
            _ => {
                bad = approve(&source);
                bad["version"]["selected"] = Value::Null;
            }
        }
        assert!(
            serde_json::from_value::<Request>(
                json!({"generation":"g","subscriptionId":f.subscription,"owner":bad})
            )
            .is_err(),
            "{issue}"
        );
    }
    for wire in ["version", "versionHistory"] {
        let mut bad = pick(&source, "undo", 0);
        bad["type"] = json!(wire);
        assert!(f.call(bad).is_err());
    }
    let view = copy(&f, &head, "undo", 0, BODY);
    assert!(f.call(pick(&view, "redo", 0)).is_err());
    let undo = open(&f, &head, "undo");
    assert!(f.call(pick(&undo, "redo", 0)).is_err());
    assert_eq!(f.item(id(&root)).body, UPDATED);
}

#[tokio::test]
async fn r1421_preview_and_commit_recheck_entire_backup_including_the_unchosen_end() {
    for before in [true, false] {
        let f = setup();
        let (root, _, head) = branch(&f);
        let command = if before {
            pick(&open(&f, &head, "update"), "undo", 0)
        } else {
            accept(&copy(&f, &head, "undo", 0, BODY))
        };
        f.editor
            .execute(
                "UPDATE note_owner_copies SET revision_body=?1",
                [format!("{BODY}{}", "X".repeat(NEXT.len()))],
            )
            .unwrap();
        assert!(f.call(command).is_err());
        assert!(f.call(inspect(&head, "update")).is_err());
        assert_eq!(f.item(id(&root)).body, UPDATED);
    }
}

#[tokio::test]
async fn r1421_main_owner_capability_and_live_editor_epoch_are_required_across_both_reviews() {
    let mut f = setup();
    let (root, _, head) = branch(&f);
    let main = f.entry.subscribe("main").unwrap();
    let other = f.entry.subscribe("detached-notes").unwrap();
    assert!(main.capabilities.iter().any(|s| s == "notes.ownerRetained"));
    assert!(
        !other
            .capabilities
            .iter()
            .any(|s| s == "notes.ownerRetained")
    );
    let epoch = f.entry.vault_epoch();
    let op = pick(&open(&f, &head, "update"), "redo", 0);
    assert!(
        f.request(op)
            .apply(&f.entry, epoch, &f.editor, || false)
            .is_err()
    );
    let view = copy(&f, &head, "redo", 0, NEXT);
    let mut op = f.request(accept(&view));
    op.subscription_id = other.subscription_id;
    assert!(op.apply(&f.entry, epoch, &f.editor, || true).is_err());
    let expired = copy(&f, &head, "redo", 0, NEXT);
    f.entry.worker_sessions.note_owner.version.expire();
    assert!(f.call(accept(&expired)).is_err());
    let view = copy(&f, &head, "redo", 0, NEXT);
    assert!(f.entry.unsubscribe(&f.subscription));
    f.subscription = f.entry.subscribe("main").unwrap().subscription_id;
    assert!(f.call(accept(&view)).is_err());
    let active = copy(&f, &head, "redo", 0, NEXT);
    f.entry.on_vault_locked(now_ms()).unwrap();
    assert!(f.call(accept(&active)).is_err());
    assert_eq!(f.item(id(&root)).body, UPDATED);
}

#[tokio::test]
async fn r1421_evicted_or_equal_content_cannot_reopen_and_dismissal_never_changes_either_stack() {
    let f = setup();
    let root = f.create();
    let first = finish(&f, &revise(&f, &root, UPDATED));
    let head = finish(&f, &revise(&f, &first, BODY));
    let source = open(&f, &head, "update");
    assert!(f.call(pick(&source, "undo", 1)).is_err());
    let view = copy(&f, &head, "undo", 0, UPDATED);
    let dismiss = timeline(envelope(json!({"type":"dismiss","review":view["review"]})));
    assert_eq!(f.call(dismiss).unwrap()["status"], "dismissed");
    assert!(f.call(accept(&view)).is_err());
    let mut current = head;
    for body in [FINAL, NEXT, "Last paragraph"] {
        current = finish(&f, &revise(&f, &current, body));
    }
    let source = open(&f, &current, "update");
    let mut invalid = pick(&source, "undo", 3);
    invalid["version"]["selected"]["entry"]["versionId"] = root["operationId"].clone();
    assert!(f.call(invalid).is_err());
    assert_eq!(f.item(id(&root)).body, "Last paragraph");
}

#[tokio::test]
#[ignore = "Requires hosted Linux QA with an ordinary second reader, WAL and restart"]
async fn orchestration_native_note_retained_restart_keeps_a_new_update_and_one_inverse() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let mut f = setup();
    f.editor.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    let other = Connection::open(f.dir.join("notes.db")).unwrap();
    db::init_db(&other).unwrap();
    let (root, _, middle) = branch(&f);
    let head = step(&f, &middle, "undo", BODY);
    let lost = copy(&f, &head, "redo", 1, NEXT);
    let stale = accept(&lost);
    drop(f.call(stale.clone()).unwrap());
    f.restart();
    assert!(f.call(stale).is_err());
    assert_eq!(db::get_note(&other, id(&root)).unwrap().unwrap().body, NEXT);
    let row = lookup(&f, &lost);
    assert_eq!(row["kind"], "update");
    assert_eq!(row["state"], "reviewable");
    assert_eq!(row["undoDepth"], 1);
    assert_eq!(row["redoDepth"], 0);
    step(&f, &lost, "undo", BODY);
    assert_eq!(db::get_note(&other, id(&root)).unwrap().unwrap().body, BODY);
}
