//! Real disposable Notes and Agent SQLite stores. No user content,
//! external account, renderer or real desktop operation is required.
use super::*;
const FINAL: &str = "Final public version";
const POLICY: &str = "notes.owner.version.v2";

fn series(mut op: Value) -> Value {
    op["type"] = json!("versionHistory");
    op
}
fn selection(row: &Value, mode: &str) -> Value {
    series(read(row, mode))
}
fn decision(view: &Value) -> Value {
    let mut command = series(confirm(view));
    command["reviewed"] = view["retention"].clone();
    command
}
fn history(f: &Fixture) -> Value {
    f.call(series(envelope(json!({"type":"history"})))).unwrap()
}
fn row(f: &Fixture, receipt: &Value) -> Value {
    history(f)["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["versionId"] == receipt["operationId"])
        .unwrap()
        .clone()
}
fn preview(f: &Fixture, current: &Value, body: &str) -> Value {
    let source = f.call(selection(current, "update")).unwrap();
    assert_eq!(source["status"], "source");
    assert_eq!(source["retention"]["maxCount"], 4);
    assert_eq!(source["retention"]["maxBytes"], 16_384);
    assert_eq!(
        source["hasPrevious"],
        !source["retention"]["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let view = f.call(series(pending(&source, body))).unwrap();
    assert_eq!(view["status"], "review");
    assert_eq!(view["retention"], source["retention"]);
    assert_eq!(view["operationId"], source["operationId"]);
    assert_eq!(view["expiresAtMs"], source["expiresAtMs"]);
    assert_eq!(view["before"], source["before"]);
    assert_eq!(view["after"], body);
    assert_ne!(view["review"], source["review"]);
    view
}
fn consent(f: &Fixture, view: &Value) -> Value {
    let command = decision(view);
    let result = f.call(command.clone()).unwrap();
    assert_eq!(result["operationId"], view["operationId"]);
    assert_eq!(result["review"], view["review"]);
    assert_eq!(result["retention"], view["retention"]);
    assert_eq!(result["previousKept"], view["mode"] == "update");
    assert_eq!(result["localOnly"], true);
    assert_eq!(result["deleted"], false);
    assert_eq!(result["titleChanged"], false);
    assert!(f.call(command).is_err());
    result
}
fn update(f: &Fixture, current: &Value, body: &str) -> Value {
    consent(f, &preview(f, current, body))
}
fn previous(f: &Fixture, current: &Value, expected: &str) -> Value {
    let view = f.call(selection(current, "undo")).unwrap();
    assert_eq!(view["mode"], "undo");
    assert_eq!(view["status"], "review");
    assert_eq!(view["after"], expected);
    assert_eq!(view["retention"]["evicted"], 0);
    view
}

#[tokio::test]
async fn r836_each_step_restores_only_its_immediate_predecessor_under_a_fresh_owner_decision() {
    let mut f = setup();
    let root = f.create();
    let note = id(&root);
    let before = f.item(note);
    assert_eq!(row(&f, &root)["undoDepth"], 0);
    let a = update(&f, &root, UPDATED);
    let b = update(&f, &a, NEXT);
    let c = update(&f, &b, FINAL);
    let original_chain = format!("{NEXT}{UPDATED}{BODY}");
    assert_eq!(backup(&f, note).unwrap(), original_chain);
    assert_eq!(row(&f, &c)["undoDepth"], 3);
    assert_eq!(status(&f, &c), "unverified");
    assert!(f.call(read(&c, "undo")).is_err());
    assert!(f.call(read(&c, "update")).is_err());
    assert!(f.call(check(&root)).is_err());
    f.restart();
    let mut latest = c.clone();
    for (index, (record, target)) in [(&b, NEXT), (&a, UPDATED), (&root, BODY)]
        .into_iter()
        .enumerate()
    {
        let view = previous(&f, &latest, target);
        let layout = &view["retention"];
        let list = layout["entries"].as_array().unwrap();
        assert_eq!(list.len(), 3 - index);
        assert_eq!(list[0]["versionId"], record["operationId"]);
        assert_eq!(list[0]["authorizedAtMs"], record["authorizedAtMs"]);
        assert_eq!(list[0]["bytes"], target.len());
        assert_eq!(layout["nextCount"], 2 - index);
        assert_eq!(
            layout["bytes"].as_u64().unwrap() - target.len() as u64,
            layout["nextBytes"]
        );
        assert_eq!(view["before"], f.item(note).body);
        let restored = consent(&f, &view);
        assert_eq!(restored["status"], "restored");
        assert_ne!(restored["operationId"], record["operationId"]);
        assert_ne!(restored["operationId"], latest["operationId"]);
        assert!(f.call(selection(&latest, "undo")).is_err());
        assert!(f.call(selection(record, "update")).is_err());
        assert!(f.call(check(&root)).is_err());
        assert_eq!(f.item(note).body, target);
        assert_eq!(row(&f, &restored)["undoDepth"], 2 - index);
        assert_eq!(row(&f, &restored)["state"], "reviewable");
        latest = restored;
        f.restart();
    }
    assert!(backup(&f, note).is_none());
    assert!(f.call(selection(&latest, "undo")).is_err());
    assert!(f.call(read(&latest, "update")).is_err());
    let now = f.item(note);
    let mut expected = before;
    expected.updated_at = now.updated_at;
    assert_eq!(json!(now), json!(expected));
    let again = update(&f, &latest, FINAL);
    assert_eq!(row(&f, &again)["undoDepth"], 1);
    assert_eq!(f.count(), 2);
}

#[tokio::test]
async fn r836_exact_legacy_undo_is_imported_once_without_inventing_a_discarded_revision() {
    let mut f = setup();
    let root = f.create();
    let v1 = change(&f, &root, UPDATED);
    let v2 = change(&f, &v1, NEXT);
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(UPDATED));
    let view = preview(&f, &v2, FINAL);
    assert_eq!(view["retention"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(
        view["retention"]["entries"][0]["versionId"],
        v1["operationId"]
    );
    assert_eq!(view["retention"]["nextCount"], 2);
    let v3 = consent(&f, &view);
    assert_eq!(backup(&f, id(&root)).unwrap(), format!("{NEXT}{UPDATED}"));
    for _ in 0..2 {
        db::init_db(&f.editor).unwrap();
        f.restart();
    }
    let back = consent(&f, &previous(&f, &v3, NEXT));
    let end = consent(&f, &previous(&f, &back, UPDATED));
    assert!(backup(&f, id(&root)).is_none());
    assert!(f.call(selection(&end, "undo")).is_err());
    assert!(f.call(read(&v1, "undo")).is_err());
    assert!(f.call(selection(&root, "update")).is_err());
    assert_eq!(f.item(id(&root)).body, UPDATED);
    assert_eq!(row(&f, &end)["undoDepth"], 0);
    assert_eq!(history(&f)["items"].as_array().unwrap().len(), 6);
}

#[tokio::test]
async fn r836_capacity_discards_only_reviewed_oldest_whole_bodies_without_splitting_utf8() {
    let f = setup();
    let root = f.create();
    let mut head = root.clone();
    for n in 1usize..=5 {
        let value = format!("Public item {n}");
        let view = preview(&f, &head, &value);
        assert_eq!(
            view["retention"]["entries"].as_array().unwrap().len(),
            n - 1
        );
        assert_eq!(view["retention"]["nextCount"], n.min(4));
        assert_eq!(view["retention"]["evicted"], usize::from(n == 5));
        head = consent(&f, &view);
    }
    let kept = backup(&f, id(&root)).unwrap();
    assert_eq!(kept, "Public item 4Public item 3Public item 2Public item 1");
    let large = "文 ".repeat(4095) + "文a";
    assert_eq!(large.len(), 16_384);
    let max = update(&f, &head, &large);
    let next = preview(&f, &max, "新的公开内容");
    assert_eq!(next["retention"]["evicted"], 4);
    assert_eq!(next["retention"]["nextBytes"], 16_384);
    assert_eq!(next["retention"]["nextCount"], 1);
    let mut lied = decision(&next);
    lied["reviewed"]["evicted"] = json!(0);
    assert!(f.call(lied).is_err());
    assert!(f.call(decision(&next)).is_err());
    assert_eq!(f.item(id(&root)).body, large);
    let accepted = update(&f, &max, "新的公开内容");
    assert_eq!(backup(&f, id(&root)).unwrap(), large);
    let latest = consent(&f, &previous(&f, &accepted, &large));
    assert!(f.call(selection(&latest, "undo")).is_err());
    assert!(backup(&f, id(&root)).is_none());
    let source = f.call(selection(&latest, "update")).unwrap();
    assert!(f.call(series(pending(&source, &(large + "x")))).is_err());
}

#[tokio::test]
async fn r836_undo_then_edit_preserves_only_the_current_chain_including_authorized_aba() {
    let f = setup();
    let root = f.create();
    let a = update(&f, &root, UPDATED);
    let b = update(&f, &a, BODY);
    let c = consent(&f, &previous(&f, &b, UPDATED));
    let d = update(&f, &c, NEXT);
    let review = previous(&f, &d, UPDATED);
    let entries = review["retention"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["versionId"], c["operationId"]);
    assert_eq!(entries[1]["versionId"], root["operationId"]);
    assert_eq!(backup(&f, id(&root)).unwrap(), format!("{UPDATED}{BODY}"));
    assert!(
        f.call(series(pending(&review, "arbitrary substitute")))
            .is_err()
    );
    assert!(f.call(decision(&review)).is_err());
    for earlier in [&root, &a, &b, &c] {
        assert!(f.call(selection(earlier, "update")).is_err());
        assert!(f.call(selection(earlier, "undo")).is_err());
    }
    let fresh = consent(&f, &previous(&f, &d, UPDATED));
    let final_record = consent(&f, &previous(&f, &fresh, BODY));
    assert!(f.call(check(&root)).is_err());
    assert_eq!(row(&f, &final_record)["undoDepth"], 0);
}

#[tokio::test]
async fn r836_history_metadata_and_audit_match_each_distinct_decision_without_exposing_note_text() {
    let f = setup();
    let root = f.create();
    let mut head = root.clone();
    for n in 1..=12 {
        head = update(&f, &head, &format!("Public change {n}"));
    }
    let first = history(&f);
    assert_eq!(first["more"], true);
    let page = first["items"].as_array().unwrap();
    assert_eq!(page.len(), 10);
    let second = f
        .call(series(envelope(
            json!({"type":"history","after":page[9]["versionId"]}),
        )))
        .unwrap();
    assert_eq!(second["more"], false);
    let all = page
        .iter()
        .chain(second["items"].as_array().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(all.len(), 13);
    assert_eq!(all.iter().filter(|e| e["state"] == "reviewable").count(), 1);
    for entry in &all {
        assert_eq!(entry.as_object().unwrap().len(), 6);
        let expected = if entry["versionId"] == head["operationId"] {
            4
        } else {
            0
        };
        assert_eq!(entry["undoDepth"], expected);
    }
    let store = f.entry.store_guard().unwrap();
    let (settings, ledger, n): (String, String, i64) = store
        .conn
        .query_row(
            "SELECT (SELECT group_concat(value_json) FROM settings
                     WHERE key GLOB 'notes.owner.version.v1.*'),
                    group_concat(result),COUNT(*) FROM audit_log WHERE policy=?1",
            [POLICY],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(n, 12);
    // Only the outer IPC envelope should echo the owner's subscription.
    assert_eq!(first["subscriptionId"], f.subscription);
    assert_eq!(second["subscriptionId"], f.subscription);
    for value in [
        settings,
        ledger,
        first["items"].to_string(),
        second["items"].to_string(),
    ] {
        for secret in [
            "Public change",
            BODY,
            id(&root),
            NAME,
            "revision_body",
            f.subscription.as_str(),
        ] {
            assert!(!value.contains(secret));
        }
    }
}

#[path = "history_edges.rs"]
mod edges;

#[path = "timeline_tests.rs"]
mod timeline;
