//! Exercise the real local endpoint with disposable Notes and Agent stores.
use super::*;
const UPDATED: &str = "Updated public paragraphs\nA second paragraph";
const NEXT: &str = "Revised public paragraphs";

fn envelope(version: Value) -> Value {
    json!({"type":"version","version":version})
}
fn read(row: &Value, mode: &str) -> Value {
    envelope(
        json!({"type":"read","versionId":row["operationId"],"createdBy":row["createdBy"],"mode":mode,"confirmed":true}),
    )
}
fn pending(view: &Value, body: &str) -> Value {
    envelope(
        json!({"type":"preview","versionId":view["versionId"],"review":view["review"],"body":body}),
    )
}
fn confirm(view: &Value) -> Value {
    envelope(
        json!({"type":"commit","versionId":view["versionId"],"createdBy":view["createdBy"],
       "review":view["review"],"operationId":view["operationId"],"mode":view["mode"],
       "confirmed":true,"acknowledgePublic":true,"acknowledgeHistory":true,"editorIdle":true}),
    )
}
fn versions(f: &Fixture) -> Value {
    f.call(envelope(json!({"type":"history"}))).unwrap()
}
fn status(f: &Fixture, row: &Value) -> String {
    versions(f)["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["versionId"] == row["operationId"])
        .unwrap()["state"]
        .as_str()
        .unwrap()
        .to_owned()
}
fn edit(f: &Fixture, row: &Value, text: &str) -> Value {
    let opening = f.call(read(row, "update")).unwrap();
    assert_eq!(opening["status"], "source");
    assert!(opening["after"].is_null());
    let final_view = f.call(pending(&opening, text)).unwrap();
    assert_ne!(final_view["review"], opening["review"]);
    assert_eq!(final_view["operationId"], opening["operationId"]);
    assert_eq!(final_view["expiresAtMs"], opening["expiresAtMs"]);
    assert_eq!(final_view["before"], opening["before"]);
    assert_eq!(final_view["after"], text);
    final_view
}
fn change(f: &Fixture, row: &Value, text: &str) -> Value {
    let preview = edit(f, row, text);
    f.call(confirm(&preview)).unwrap()
}
fn backup(f: &Fixture, id: &str) -> Option<String> {
    f.editor
        .query_row(
            "SELECT revision_body FROM note_owner_copies WHERE note_id=?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn r661_repeated_updates_keep_only_the_latest_predecessor_and_exact_undo_survives_restart() {
    let mut f = setup();
    let root = f.create();
    let existing = json!(f.item(&f.original));
    let original = f.item(id(&root));
    assert_eq!(status(&f, &root), "reviewable");
    assert!(f.call(read(&root, "undo")).is_err());
    let approved = edit(&f, &root, UPDATED);
    assert!(backup(&f, id(&root)).is_none());
    let changed = f.call(confirm(&approved)).unwrap();
    assert_eq!(changed["status"], "updated");
    assert_eq!(changed["noteId"], root["noteId"]);
    assert_eq!(changed["createdBy"], root["operationId"]);
    assert_eq!(changed["titleChanged"], false);
    assert_eq!(changed["previousKept"], true);
    assert_eq!(f.item(id(&root)).body, UPDATED);
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(BODY));
    assert!(f.call(confirm(&approved)).is_err());
    assert!(f.call(check(&root)).is_err());
    assert_eq!(f.first(&root)["state"], "changed");
    f.restart();
    assert_eq!(status(&f, &changed), "reviewable");
    let latest = change(&f, &changed, NEXT);
    assert_eq!(backup(&f, id(&root)).as_deref(), Some(UPDATED));
    assert!(f.call(read(&changed, "undo")).is_err());
    let reverse = f.call(read(&latest, "undo")).unwrap();
    assert_eq!(reverse["before"], NEXT);
    assert_eq!(reverse["after"], UPDATED);
    assert_eq!(reverse["hasPrevious"], true);
    assert_eq!(f.item(id(&root)).body, NEXT);
    let restored = f.call(confirm(&reverse)).unwrap();
    assert_eq!(restored["status"], "restored");
    assert_eq!(restored["previousKept"], false);
    assert!(backup(&f, id(&root)).is_none());
    assert!(f.call(read(&restored, "undo")).is_err());
    assert!(f.call(read(&root, "update")).is_err());
    assert!(f.call(read(&latest, "undo")).is_err());
    assert!(f.call(confirm(&reverse)).is_err());
    assert!(f.call(check(&root)).is_err());
    let retained = f.item(id(&root));
    let mut expected = original;
    expected.body = UPDATED.into();
    expected.updated_at = retained.updated_at;
    assert_eq!(json!(expected), json!(retained));
    assert_eq!(json!(f.item(&f.original)), existing);
    let fresh = change(&f, &restored, "One more independent decision");
    assert_eq!(status(&f, &fresh), "reviewable");
    assert_eq!(f.count(), 2);
}

#[tokio::test]
async fn r661_private_plaintext_controls_arbitrary_ids_and_old_session_modes_cannot_rewrite_notes()
{
    let f = setup();
    let root = f.create();
    for body in [
        "",
        BODY,
        "  ",
        "# heading",
        "mailto:a@example.org",
        "https://example.invalid",
        "\u{202e}test",
        &"n".repeat(16385),
    ] {
        let view = f.call(read(&root, "update")).unwrap();
        assert!(f.call(pending(&view, body)).is_err());
        assert!(f.call(pending(&view, UPDATED)).is_err());
    }
    let mut ordinary = read(&root, "update");
    ordinary["version"]["versionId"] = json!(f.original);
    assert!(f.call(ordinary).is_err());
    for key in [
        "title", "noteId", "tagId", "taskId", "worker", "grant", "path", "project", "sql", "body",
    ] {
        let mut forged = read(&root, "update");
        forged["version"][key] = json!("arbitrary");
        assert!(serde_json::from_value::<Command>(forged).is_err());
    }
    let request = read(&root, "update");
    assert!(
        serde_json::from_value::<crate::orchestration::worker_sessions::Request>(
            json!({"generation":"g","subscriptionId":f.subscription,"owner":request})
        )
        .is_err()
    );
    let old = f.archive(&root);
    let view = f.call(read(&root, "update")).unwrap();
    assert!(f.call(apply(&old)).is_err());
    assert!(f.call(confirm(&view)).is_err());
    let version = edit(&f, &root, UPDATED);
    assert!(f.call(apply(&version)).is_err());
    let archive = f.archive(&root);
    assert!(f.call(confirm(&version)).is_err());
    assert_eq!(f.call(apply(&archive)).unwrap()["status"], "archived");
    assert!(f.call(read(&root, "update")).is_err());
    assert_eq!(f.item(id(&root)).body, BODY);
}

#[tokio::test]
async fn r661_approval_is_bound_to_the_source_role_owner_and_independent_disclosures() {
    let f = setup();
    let root = f.create();
    let mut rejected = read(&root, "update");
    rejected["version"]["confirmed"] = json!(false);
    assert!(f.call(rejected).is_err());
    for key in [
        "review",
        "createdBy",
        "versionId",
        "operationId",
        "mode",
        "editorIdle",
        "confirmed",
        "acknowledgePublic",
        "acknowledgeHistory",
    ] {
        let view = edit(&f, &root, UPDATED);
        let mut command = confirm(&view);
        command["version"][key] = match key {
            "createdBy" | "versionId" | "operationId" | "review" => {
                json!(Uuid::new_v4().to_string())
            }
            "mode" => json!("undo"),
            _ => json!(false),
        };
        assert!(f.call(command).is_err());
        if key != "review" {
            assert!(f.call(confirm(&view)).is_err());
        }
        assert_eq!(f.item(id(&root)).body, BODY);
    }
    let view = edit(&f, &root, UPDATED);
    f.call(envelope(json!({"type":"dismiss","review":view["review"]})))
        .unwrap();
    assert!(f.call(confirm(&view)).is_err());
    let later = edit(&f, &root, UPDATED);
    assert!(
        f.call(envelope(json!({"type":"dismiss","review":view["review"]})))
            .is_err()
    );
    assert_eq!(f.call(confirm(&later)).unwrap()["status"], "updated");
}

#[tokio::test]
async fn r661_vault_epoch_subscription_restart_secondary_window_and_generation_discard_pending_version()
 {
    let mut f = setup();
    let root = f.create();
    let other = f.entry.subscribe("detached-notes").unwrap();
    assert!(!other.capabilities.iter().any(|c| c == "notes.ownerVersion"));
    let mut request = f.request(read(&root, "update"));
    assert!(request.sole_editor());
    request.subscription_id = other.subscription_id;
    assert!(
        request
            .apply(&f.entry, f.entry.vault_epoch(), &f.editor, || true)
            .is_err()
    );
    let mut stale = f.request(read(&root, "update"));
    stale.generation = "older".into();
    assert!(
        stale
            .apply(&f.entry, f.entry.vault_epoch(), &f.editor, || true)
            .is_err()
    );
    assert!(
        f.request(read(&root, "update"))
            .apply(&f.entry, f.entry.vault_epoch(), &f.editor, || false)
            .is_err()
    );
    let preview = edit(&f, &root, UPDATED);
    let prior = f.entry.vault_epoch();
    f.entry.on_vault_locked(now_ms()).unwrap();
    f.entry.on_vault_unlocked();
    assert!(
        f.request(confirm(&preview))
            .apply(&f.entry, prior, &f.editor, || true)
            .is_err()
    );
    f.restart();
    assert!(f.call(confirm(&preview)).is_err());
    let pending = edit(&f, &root, UPDATED);
    assert!(f.entry.unsubscribe_window(&f.subscription, "main"));
    assert!(f.call(confirm(&pending)).is_err());
    f.restart();
    let older = edit(&f, &root, UPDATED);
    f.restart();
    assert!(f.call(confirm(&older)).is_err());
    assert_eq!(f.item(id(&root)).body, BODY);
}

#[tokio::test]
async fn r661_content_and_relation_changes_clear_the_only_predecessor_even_after_same_second_aba() {
    for mode in [
        "body", "same", "tag", "relation", "metadata", "delete", "steps", "alerts",
    ] {
        let f = setup();
        let root = f.create();
        let updated = change(&f, &root, UPDATED);
        let view = f.call(read(&updated, "undo")).unwrap();
        let key = id(&root);
        let tag = f.item(key).tags[0].id.clone();
        let other = Connection::open(f.dir.join("notes.db")).unwrap();
        let p = [key];
        match mode {
            "same" => {
                other
                    .execute("UPDATE notes SET body=body WHERE id=?1", p)
                    .unwrap();
            }
            "body" => {
                db::save_content(&other, key, NAME, NEXT, NAME, UPDATED).unwrap();
                db::save_content(&other, key, NAME, UPDATED, NAME, NEXT).unwrap();
            }
            "metadata" => {
                other
                    .execute("UPDATE notes SET pinned=1 WHERE id=?1", p)
                    .unwrap();
                other
                    .execute("UPDATE notes SET pinned=0 WHERE id=?1", p)
                    .unwrap();
            }
            "delete" => {
                db::delete_note(&other, key).unwrap();
            }
            "tag" => {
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
            "relation" => {
                other
                    .execute("DELETE FROM note_tag_links WHERE note_id=?1", p)
                    .unwrap();
                other
                    .execute(
                        "INSERT INTO note_tag_links(note_id,tag_id) VALUES(?1,?2)",
                        params![key, tag],
                    )
                    .unwrap();
            }
            "steps" => {
                other.execute("INSERT INTO note_steps(id,note_id,title,created_at,updated_at) VALUES('s',?1,'test',1,1)",p).unwrap();
                other
                    .execute("DELETE FROM note_steps WHERE note_id=?1", p)
                    .unwrap();
            }
            "alerts" => {
                other.execute("INSERT INTO note_alert_events(id,note_id,kind,state,fire_at,created_at,updated_at)
                 VALUES('a',?1,'due_soon','pending',1,1,1)",p).unwrap();
                other
                    .execute("DELETE FROM note_alert_events WHERE note_id=?1", p)
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(backup(&f, key).is_none(), "{mode}");
        assert!(f.call(confirm(&view)).is_err());
        assert!(f.call(read(&updated, "undo")).is_err());
        assert!(f.call(read(&updated, "update")).is_err());
        assert!(f.call(check(&root)).is_err());
        assert_eq!(status(&f, &updated), "retired");
    }
}

#[path = "version_edges.rs"]
mod edges;

#[path = "history_tests.rs"]
mod history_tests;
