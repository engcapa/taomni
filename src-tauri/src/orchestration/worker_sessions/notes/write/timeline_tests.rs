//! One existing Notes row, two bounded directions and a fresh decision at each step.
use super::*;

fn timeline(mut op: Value) -> Value {
    op["type"] = json!("versionTimeline");
    op
}
fn inspect(row: &Value, mode: &str) -> Value {
    timeline(read(row, mode))
}
fn approve(view: &Value) -> Value {
    let mut op = timeline(decision(view));
    op["acknowledgeRedo"] = json!(true);
    op
}
fn list(f: &Fixture) -> Value {
    f.call(timeline(envelope(json!({"type":"history"}))))
        .unwrap()
}
fn lookup(f: &Fixture, head: &Value) -> Value {
    list(f)["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["versionId"] == head["operationId"])
        .unwrap()
        .clone()
}
fn open(f: &Fixture, head: &Value, mode: &str) -> Value {
    let view = f.call(inspect(head, mode)).unwrap();
    assert_eq!(view["mode"], mode);
    assert_eq!(
        view["status"],
        if mode == "update" { "source" } else { "review" }
    );
    assert_eq!(view["versionId"], head["operationId"]);
    assert_eq!(view["createdBy"], head["createdBy"]);
    assert_eq!(
        view["before"],
        f.item(view["noteId"].as_str().unwrap()).body
    );
    let before = &view["retention"];
    assert_eq!(before["maxBytes"], 16_384);
    assert_eq!(before["maxCount"], 4);
    assert_eq!(
        view["hasPrevious"],
        !before["entries"].as_array().unwrap().is_empty()
    );
    assert_eq!(
        view["hasNext"],
        !before["redo"]["entries"].as_array().unwrap().is_empty()
    );
    view
}
fn revise(f: &Fixture, head: &Value, body: &str) -> Value {
    let source = open(f, head, "update");
    let view = f.call(timeline(pending(&source, body))).unwrap();
    assert_eq!(view["retention"], source["retention"]);
    assert_eq!(view["operationId"], source["operationId"]);
    assert_ne!(view["review"], source["review"]);
    assert_eq!(view["expiresAtMs"], source["expiresAtMs"]);
    assert_eq!(view["after"], body);
    view
}
fn finish(f: &Fixture, view: &Value) -> Value {
    let op = approve(view);
    let result = f.call(op.clone()).unwrap();
    let mode = view["mode"].as_str().unwrap();
    assert_eq!(
        result["status"],
        match mode {
            "update" => "updated",
            "redo" => "redone",
            _ => "restored",
        }
    );
    for key in [
        "mode",
        "review",
        "versionId",
        "operationId",
        "createdBy",
        "noteId",
        "retention",
    ] {
        assert_eq!(result[key], view[key], "{key}");
    }
    assert_eq!(result["localOnly"], true);
    assert_eq!(result["deleted"], false);
    assert_eq!(result["titleChanged"], false);
    assert_eq!(result["previousKept"], mode != "undo");
    assert_eq!(result["nextKept"], mode == "undo");
    assert!(result.get("after").is_none());
    assert!(result.get("before").is_none());
    assert!(f.call(op).is_err());
    let note = view["noteId"].as_str().unwrap();
    assert_eq!(f.item(note).body, view["after"].as_str().unwrap());
    let written = backup(f, note).unwrap();
    let retained = &view["retention"];
    assert_eq!(
        written.len() as u64,
        retained["nextBytes"].as_u64().unwrap() + retained["redo"]["nextBytes"].as_u64().unwrap()
    );
    assert!(written.len() <= 16_384);
    result
}
fn step(f: &Fixture, head: &Value, mode: &str, expected: &str) -> Value {
    let view = open(f, head, mode);
    assert_eq!(view["after"], expected);
    finish(f, &view)
}
fn branch(f: &Fixture) -> (Value, Value, Value) {
    let root = f.create();
    let first = update(f, &root, UPDATED);
    let second = finish(f, &revise(f, &first, NEXT));
    let middle = step(f, &second, "undo", UPDATED);
    (root, second, middle)
}

#[tokio::test]
async fn r876_redo_only_receipt_and_mixed_layers_reopen_at_the_same_single_available_step() {
    let mut f = setup();
    let root = f.create();
    let note = id(&root);
    let ordinary = f.item(note);
    let first = finish(&f, &revise(&f, &root, UPDATED));
    let second = finish(&f, &revise(&f, &first, NEXT));
    let third = finish(&f, &revise(&f, &second, FINAL));
    assert!(f.call(inspect(&third, "redo")).is_err());
    let mut head = third;
    for (mode, target, expected, undo, redo) in [
        ("undo", NEXT, format!("{UPDATED}{BODY}{FINAL}"), 2, 1),
        ("undo", UPDATED, format!("{BODY}{NEXT}{FINAL}"), 1, 2),
        ("undo", BODY, format!("{UPDATED}{NEXT}{FINAL}"), 0, 3),
        ("redo", UPDATED, format!("{BODY}{NEXT}{FINAL}"), 1, 2),
        ("redo", NEXT, format!("{UPDATED}{BODY}{FINAL}"), 2, 1),
        ("redo", FINAL, format!("{NEXT}{UPDATED}{BODY}"), 3, 0),
    ] {
        let prior = head;
        let view = open(&f, &prior, mode);
        assert_eq!(view["after"], target);
        assert_eq!(view["retention"]["nextCount"], undo);
        assert_eq!(view["retention"]["redo"]["nextCount"], redo);
        head = finish(&f, &view);
        assert_ne!(head["operationId"], prior["operationId"]);
        assert_eq!(backup(&f, note), Some(expected));
        for _ in 0..2 {
            db::init_db(&f.editor).unwrap();
        }
        f.restart();
        let row = lookup(&f, &head);
        assert_eq!(row["kind"], mode);
        assert_eq!(row["state"], "reviewable");
        assert_eq!(row["undoDepth"], undo);
        assert_eq!(row["redoDepth"], redo);
        assert!(f.call(approve(&view)).is_err());
        assert!(f.call(inspect(&prior, mode)).is_err());
        assert!(f.call(check(&root)).is_err());
        if undo == 0 {
            assert!(f.call(inspect(&head, "undo")).is_err());
        }
    }
    assert!(f.call(inspect(&head, "redo")).is_err());
    let found = f.item(note);
    let mut unchanged = ordinary;
    unchanged.body = FINAL.into();
    unchanged.updated_at = found.updated_at;
    assert_eq!(json!(found), json!(unchanged));
    assert_eq!(f.count(), 2);
}

#[tokio::test]
async fn r876_v1_and_v2_import_only_their_actual_remaining_bodies_and_cannot_replay_a_v3_effect() {
    for single in [true, false] {
        let f = setup();
        let root = f.create();
        let first = change(&f, &root, UPDATED);
        let last = if single {
            change(&f, &first, NEXT)
        } else {
            update(&f, &first, NEXT)
        };
        assert!(f.call(inspect(&last, "redo")).is_err());
        let view = open(&f, &last, "undo");
        assert_eq!(view["retention"]["redo"]["bytes"], 0);
        assert_eq!(view["retention"]["nextCount"], usize::from(!single));
        assert!(f.call(decision(&view)).is_err());
        assert!(f.call(confirm(&view)).is_err());
        let restored = finish(&f, &view);
        let current = step(&f, &restored, "redo", NEXT);
        for mode in ["undo", "update", "redo"] {
            assert!(f.call(read(&current, mode)).is_err());
            assert!(f.call(selection(&current, mode)).is_err());
        }
        for page in [history(&f), versions(&f)] {
            assert_eq!(page["items"].as_array().unwrap().len(), 3);
            assert!(
                page["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|item| item["state"] != "reviewable" && item.get("redoDepth").is_none())
            );
        }
        let cursor = json!({"type":"history","after":current["operationId"]});
        assert!(f.call(series(envelope(cursor.clone()))).is_err());
        assert!(f.call(envelope(cursor)).is_err());
        assert_eq!(
            lookup(&f, &current)["undoDepth"],
            if single { 1 } else { 2 }
        );
    }
    let f = setup();
    let root = f.create();
    let edit = update(&f, &root, UPDATED);
    let exhausted = consent(&f, &previous(&f, &edit, BODY));
    assert!(f.call(inspect(&exhausted, "redo")).is_err());
    assert_eq!(lookup(&f, &exhausted)["redoDepth"], 0);
    assert!(backup(&f, id(&root)).is_none());
}

#[tokio::test]
async fn r876_editing_an_earlier_version_must_acknowledge_discarding_the_whole_forward_branch() {
    let f = setup();
    let (root, second, middle) = branch(&f);
    let start = step(&f, &middle, "undo", BODY);
    let review = revise(&f, &start, FINAL);
    let projected = &review["retention"]["redo"];
    assert_eq!(projected["entries"][0]["versionId"], middle["operationId"]);
    assert_eq!(projected["entries"][1]["versionId"], second["operationId"]);
    assert_eq!(projected["evicted"], 2);
    assert_eq!(projected["nextCount"], 0);
    assert_eq!(projected["nextBytes"], 0);
    let mut forged = approve(&review);
    forged["reviewed"]["redo"]["evicted"] = json!(1);
    assert!(f.call(forged).is_err());
    assert!(f.call(approve(&review)).is_err());
    let cancel = revise(&f, &start, FINAL);
    f.call(timeline(envelope(
        json!({"type":"dismiss","review":cancel["review"]}),
    )))
    .unwrap();
    assert!(f.call(approve(&cancel)).is_err());
    assert_eq!(backup(&f, id(&root)).unwrap(), format!("{UPDATED}{NEXT}"));
    let new = finish(&f, &revise(&f, &start, FINAL));
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(BODY));
    assert!(f.call(inspect(&new, "redo")).is_err());
    assert!(f.call(inspect(&start, "redo")).is_err());
    assert!(f.call(inspect(&second, "update")).is_err());
    let back = step(&f, &new, "undo", BODY);
    let forward = step(&f, &back, "redo", FINAL);
    assert!(f.call(inspect(&forward, "redo")).is_err());
}

#[tokio::test]
async fn r876_each_direction_competes_for_one_utf8_budget_and_never_splits_the_inverse_body() {
    let f = setup();
    let root = f.create();
    let first = update(&f, &root, UPDATED);
    let second = update(&f, &first, NEXT);
    let large = "文 ".repeat(4095) + "文a";
    let third = finish(&f, &revise(&f, &second, &large));
    assert_eq!(large.len(), 16_384);
    let review = open(&f, &third, "undo");
    assert_eq!(review["retention"]["nextBytes"], 0);
    assert_eq!(review["retention"]["evicted"], 2);
    assert_eq!(review["retention"]["redo"]["nextBytes"], 16_384);
    let back = finish(&f, &review);
    assert_eq!(backup(&f, id(&root)).unwrap(), large);
    assert!(f.call(inspect(&back, "undo")).is_err());
    let forward = step(&f, &back, "redo", &large);
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(NEXT));
    assert!(f.call(inspect(&forward, "redo")).is_err());
    let repeat = step(&f, &forward, "undo", NEXT);
    assert_eq!(lookup(&f, &repeat)["redoDepth"], 1);
}

#[tokio::test]
async fn r876_alternating_equal_text_keeps_unique_decision_ids_and_one_shared_four_slot_limit() {
    let mut f = setup();
    let root = f.create();
    let mut head = root.clone();
    for n in 1usize..=5 {
        let view = revise(&f, &head, if n % 2 == 1 { UPDATED } else { BODY });
        assert_eq!(view["retention"]["evicted"], usize::from(n == 5));
        head = finish(&f, &view);
    }
    let mut seen = std::collections::BTreeSet::new();
    for n in 1..=4 {
        let expected = if n % 2 == 1 { BODY } else { UPDATED };
        let view = open(&f, &head, "undo");
        assert_eq!(view["after"], expected);
        assert_eq!(view["retention"]["nextCount"], 4 - n);
        assert_eq!(view["retention"]["redo"]["nextCount"], n);
        assert!(seen.insert(view["operationId"].as_str().unwrap().to_owned()));
        head = finish(&f, &view);
    }
    f.restart();
    assert!(f.call(inspect(&head, "undo")).is_err());
    for n in 1..=4 {
        let expected = if n % 2 == 1 { BODY } else { UPDATED };
        let view = open(&f, &head, "redo");
        assert_eq!(view["after"], expected);
        assert_eq!(view["retention"]["nextCount"], n);
        assert_eq!(view["retention"]["redo"]["nextCount"], 4 - n);
        assert!(seen.insert(view["operationId"].as_str().unwrap().to_owned()));
        head = finish(&f, &view);
    }
    assert!(f.call(inspect(&head, "redo")).is_err());
    assert_eq!(f.item(id(&root)).body, UPDATED);
    assert!(f.call(check(&root)).is_err());
}

#[tokio::test]
async fn r876_paginated_timeline_is_metadata_only_and_preserves_single_and_multi_level_cursors() {
    let f = setup();
    let root = f.create();
    let mut head = root.clone();
    for n in 1..=10 {
        head = update(&f, &head, &format!("Public update {n}"));
    }
    let v2 = head.clone();
    let first = step(&f, &v2, "undo", "Public update 9");
    let second = step(&f, &first, "undo", "Public update 8");
    let last = step(&f, &second, "redo", "Public update 9");
    let page = list(&f);
    assert_eq!(page["more"], true);
    let older = f
        .call(timeline(envelope(
            json!({"type":"history","after":page["items"][9]["versionId"]}),
        )))
        .unwrap();
    assert_eq!(older["more"], false);
    let mut seen = std::collections::BTreeSet::new();
    for item in page["items"]
        .as_array()
        .unwrap()
        .iter()
        .chain(older["items"].as_array().unwrap())
    {
        assert!(seen.insert(item["versionId"].as_str().unwrap().to_owned()));
        assert_eq!(item.as_object().unwrap().len(), 7);
        let current = item["versionId"] == last["operationId"];
        assert_eq!(item["state"] == "reviewable", current);
        assert_eq!(item["undoDepth"], if current { 3 } else { 0 });
        assert_eq!(item["redoDepth"], usize::from(current));
    }
    assert_eq!(seen.len(), 14);
    for op in [
        series(envelope(json!({"type":"history"}))),
        envelope(json!({"type":"history"})),
    ] {
        let head = f.call(op.clone()).unwrap();
        let mut next = op;
        next["version"]["after"] = head["items"][9]["versionId"].clone();
        let tail = f.call(next).unwrap();
        assert_eq!(tail["items"].as_array().unwrap().len(), 1);
        for item in head["items"]
            .as_array()
            .unwrap()
            .iter()
            .chain(tail["items"].as_array().unwrap())
        {
            for excluded in [&first, &second, &last] {
                assert_ne!(item["versionId"], excluded["operationId"]);
            }
            assert!(item.get("redoDepth").is_none());
        }
    }
    let store = f.entry.store_guard().unwrap();
    let (settings,ledger,count):(String,String,i64)=store.conn.query_row(
        "SELECT (SELECT group_concat(value_json) FROM settings WHERE key GLOB 'notes.owner.version.v1.*'),
                group_concat(result),count(*) FROM audit_log WHERE policy='notes.owner.version.v3'",
        [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(count, 3);
    for value in [
        settings,
        ledger,
        page["items"].to_string(),
        older["items"].to_string(),
    ] {
        for forbidden in [
            "Public update",
            BODY,
            NAME,
            id(&root),
            "revision_body",
            f.subscription.as_str(),
        ] {
            assert!(!value.contains(forbidden));
        }
    }
}

#[path = "timeline_edges.rs"]
mod refusals;
#[path = "retained_tests.rs"]
mod retained;
