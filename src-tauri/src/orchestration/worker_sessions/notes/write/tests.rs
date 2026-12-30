//! Disposable SQLite stores only. No user data, CLI, network or WebView.
use super::*;
use crate::notes::db::{self, CreateNoteInput, TagInput};
use rusqlite::params;
use std::path::PathBuf;

const NAME: &str = "Atlas summary";
const BODY: &str = "Draft for review\nSecond line";
const TAG: &str = "agent-public";

struct Fixture {
    entry: Arc<OrchestrationService>,
    editor: Connection,
    subscription: String,
    original: String,
    dir: PathBuf,
    _root: tempfile::TempDir,
}

fn tag(editor: &Connection) -> String {
    db::upsert_tags(
        editor,
        &[TagInput {
            id: None,
            name: TAG.into(),
            color: None,
        }],
    )
    .unwrap()
    .remove(0)
    .id
}

fn setup() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&dir).unwrap();
    let editor = Connection::open(dir.join("notes.db")).unwrap();
    db::init_db(&editor).unwrap();
    let original = db::create_note(
        &editor,
        &CreateNoteInput {
            title: Some("Existing".into()),
            body: Some("Another draft".into()),
            ..Default::default()
        },
    )
    .unwrap()
    .id;
    tag(&editor);
    let entry = Arc::new(OrchestrationService::open_persistent(&dir, "g").unwrap());
    let subscription = entry.subscribe("main").unwrap().subscription_id;
    Fixture {
        entry,
        editor,
        subscription,
        original,
        dir,
        _root: tmp,
    }
}

impl Fixture {
    fn restart(&mut self) {
        self.entry = Arc::new(OrchestrationService::open_in_memory("reopening").unwrap());
        self.entry = Arc::new(OrchestrationService::open_persistent(&self.dir, "g").unwrap());
        self.subscription = self.entry.subscribe("main").unwrap().subscription_id;
    }
    fn request(&self, op: Value) -> Request {
        serde_json::from_value(
            json!({"generation":"g","subscriptionId":self.subscription,"owner":op}),
        )
        .unwrap()
    }
    fn call(&self, op: Value) -> Result<Value> {
        let epoch = capture(&self.entry, "main")?;
        self.request(op)
            .apply(&self.entry, epoch, &self.editor, || true)
    }
    fn review(&self) -> Value {
        self.call(draft(NAME)).unwrap()
    }
    fn create(&self) -> Value {
        let first = self.review();
        self.call(apply(&first)).unwrap()
    }
    fn archive(&self, op: &Value) -> Value {
        self.call(check(op)).unwrap()
    }
    fn item(&self, id: &str) -> db::NoteItem {
        db::get_note(&self.editor, id).unwrap().unwrap()
    }
    fn count(&self) -> i64 {
        self.editor
            .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
            .unwrap()
    }
    fn history(&self) -> Value {
        self.call(json!({"type":"history"})).unwrap()
    }
    fn first(&self, op: &Value) -> Value {
        self.history()["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["operationId"] == op["operationId"])
            .unwrap()
            .clone()
    }
    fn agent_sql(&self, sql: &str) {
        self.entry
            .store_guard()
            .unwrap()
            .conn
            .execute_batch(sql)
            .unwrap()
    }
}

fn draft(title: &str) -> Value {
    json!({"type":"draft","title":title,"body":BODY})
}
fn apply(view: &Value) -> Value {
    json!({"type":"apply","review":view["review"],"operationId":view["operationId"],
        "createdBy":view["createdBy"],"confirmed":true,"acknowledgePublic":true})
}
fn check(op: &Value) -> Value {
    json!({"type":"reviewArchive","createdBy":op["operationId"],"confirmed":true})
}
fn id(value: &Value) -> &str {
    value["noteId"].as_str().unwrap()
}

#[test]
fn r616_existing_notes_upgrade_once_without_adopting_an_ordinary_record() {
    let db = Connection::open_in_memory().unwrap();
    db::init_db(&db).unwrap();
    let old = db::create_note(
        &db,
        &CreateNoteInput {
            title: Some(NAME.into()),
            body: Some(BODY.into()),
            tag_ids: Some(vec![tag(&db)]),
            ..Default::default()
        },
    )
    .unwrap();
    let names = db
        .prepare("SELECT name FROM sqlite_schema WHERE type='trigger'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(names.len(), 15);
    for name in &names {
        assert!(name.starts_with("note_owner_watch_"));
        db.execute_batch(&format!("DROP TRIGGER {name}")).unwrap();
    }
    db.execute_batch("DROP TABLE note_owner_copies").unwrap();
    for _ in 0..2 {
        db::init_db(&db).unwrap();
        let count: i64 = db
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='trigger'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 15);
        assert_eq!(
            json!(db::get_note(&db, &old.id).unwrap().unwrap()),
            json!(old)
        );
        assert_eq!(
            db.query_row("SELECT count(*) FROM note_owner_copies", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[tokio::test]
async fn r616_one_owner_creation_and_exact_archive_leave_other_notes_and_editor_restore_intact() {
    let mut f = setup();
    let before = json!(f.item(&f.original));
    let first = f.review();
    assert_eq!(first["kind"], "create");
    assert_eq!(first["body"], BODY);
    assert_eq!(first["tag"], TAG);
    assert!(first["noteId"].is_null());
    assert_eq!(f.count(), 1);
    let created = f.call(apply(&first)).unwrap();
    assert_eq!(created["status"], "created");
    assert_eq!(created["review"], first["review"]);
    assert_eq!(created["operationId"], created["createdBy"]);
    assert_eq!(created["localOnly"], true);
    assert_eq!(created["deleted"], false);
    assert_eq!(created["contentsOverwritten"], false);
    assert!(f.call(apply(&first)).is_err());
    let note = f.item(id(&created));
    assert_eq!(note.title, NAME);
    assert_eq!(note.body, BODY);
    assert_eq!(note.tags.len(), 1);
    assert_eq!(note.tags[0].name, TAG);
    assert!(note.steps.is_empty() && note.source_uri.is_none() && note.archived_at.is_none());
    assert_eq!(f.first(&created)["state"], "created");
    assert_eq!(f.count(), 2);
    assert!(f.call(draft(NAME)).is_err());
    f.restart();
    let undo = f.archive(&created);
    assert_eq!(undo["title"], NAME);
    assert_eq!(undo["body"], BODY);
    assert_eq!(undo["noteId"], created["noteId"]);
    assert_eq!(undo["originalAtMs"], created["authorizedAtMs"]);
    let archived = f.call(apply(&undo)).unwrap();
    assert_eq!(archived["status"], "archived");
    assert_eq!(archived["createdBy"], created["operationId"]);
    assert_ne!(archived["operationId"], created["operationId"]);
    assert!(f.item(&note.id).archived_at.is_some());
    assert_eq!(f.item(&note.id).body, BODY);
    assert!(f.call(apply(&undo)).is_err());
    f.restart();
    assert_eq!(f.first(&created)["state"], "archived");
    assert_eq!(f.first(&archived)["state"], "archived");
    assert!(f.call(check(&created)).is_err());
    assert!(f.call(check(&archived)).is_err());
    db::archive_note(&f.editor, &note.id, false).unwrap();
    assert!(f.item(&note.id).archived_at.is_none());
    assert!(f.call(check(&created)).is_err());
    assert_eq!(f.count(), 2);
    assert_eq!(json!(f.item(&f.original)), before);
    let (records,audits):(String,String)=f.entry.store_guard().unwrap().conn.query_row(
        "SELECT (SELECT group_concat(value_json) FROM settings WHERE key GLOB 'notes.owner.v1.*'),
         (SELECT group_concat(result) FROM audit_log WHERE actor='desktop:main'
          AND decision='authorized' AND policy='notes.owner.write.v1')",
        [],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert!(records.contains(created["operationId"].as_str().unwrap()));
    for kind in ["create", "archive"] {
        assert!(audits.contains(kind))
    }
    for raw in [
        records,
        audits,
        f.history().to_string(),
        created.to_string(),
        archived.to_string(),
    ] {
        for secret in [
            NAME,
            TAG,
            "Draft for review",
            "Second line",
            "Another draft",
            f.dir.to_str().unwrap(),
        ] {
            if secret == TAG && (raw == created.to_string() || raw == archived.to_string()) {
                continue;
            }
            assert!(!raw.contains(secret), "{secret}");
        }
        if raw != created.to_string() && raw != archived.to_string() {
            assert!(!raw.contains(&note.id))
        }
        if raw != created.to_string() {
            assert!(!raw.contains(first["review"].as_str().unwrap()));
        }
    }
}

#[tokio::test]
async fn r616_drafts_exclude_nonpublic_text_history_collisions_unknown_tags_and_hidden_fields() {
    let f = setup();
    for (name, text) in [
        ("", BODY),
        ("  Atlas", BODY),
        ("existing", BODY),
        (NAME, ""),
        (NAME, " \n "),
        (NAME, "https://example.org"),
        ("unsafe\ntext", BODY),
        (NAME, "<h1>text</h1>"),
        ("Token", "password=unsafe-draft"),
        (NAME, "a\u{202e}b"),
        (NAME, "[text](url)"),
        ("First", "contact@example.org"),
        (NAME, "line\r\nnext"),
    ] {
        assert!(
            f.call(json!({"type":"draft","title":name,"body":text}))
                .is_err(),
            "{name}"
        );
    }
    assert!(f.call(draft(&"中".repeat(86))).is_err());
    assert!(
        f.call(json!({"type":"draft","title":NAME,"body":"a".repeat(16385)}))
            .is_err()
    );
    let history = Uuid::new_v4().to_string();
    assert!(f.call(json!({"type":"history","after":history})).is_err());
    f.editor
        .execute(
            "INSERT INTO note_tags VALUES(?1,'AGENT-PUBLIC',NULL,1,1)",
            [Uuid::new_v4().to_string()],
        )
        .unwrap();
    assert!(f.call(draft(NAME)).is_err());
    f.editor.execute("DELETE FROM note_tags", []).unwrap();
    assert!(f.call(draft(NAME)).is_err());
    assert_eq!(f.count(), 1);
    for key in [
        "taskId",
        "dispatchId",
        "account",
        "worker",
        "project",
        "command",
        "path",
    ] {
        let mut raw = json!({"generation":"g","subscriptionId":f.subscription,"owner":draft(NAME)});
        raw[key] = json!("other");
        assert!(serde_json::from_value::<Request>(raw).is_err());
    }
    for key in [
        "noteId",
        "tagId",
        "source",
        "sql",
        "scope",
        "archived",
        "newTitle",
        "overwrite",
        "operationId",
    ] {
        let mut owner = draft(NAME);
        owner[key] = json!("other");
        assert!(serde_json::from_value::<Command>(owner).is_err());
    }
    assert!(
        serde_json::from_value::<crate::orchestration::worker_sessions::Request>(
            json!({"generation":"g","subscriptionId":f.subscription,"owner":draft(NAME)})
        )
        .is_err()
    );
}

#[tokio::test]
async fn r616_live_main_subscription_epoch_freeze_and_restart_isolate_drafts_and_undo() {
    let mut f = setup();
    assert!(capture(&f.entry, "viewer").is_err());
    let other = f.entry.subscribe("detached-notes").unwrap();
    assert!(!other.capabilities.iter().any(|c| c == "notes.ownerWrite"));
    let mut wrong = f.request(draft(NAME));
    wrong.subscription_id = other.subscription_id;
    assert!(wrong.apply(&f.entry, 1, &f.editor, || true).is_err());
    let mut stale = f.request(draft(NAME));
    stale.generation = "earlier".into();
    assert!(stale.apply(&f.entry, 1, &f.editor, || true).is_err());
    let pending = f.review();
    let old = f.entry.vault_epoch();
    f.entry.on_vault_locked(now_ms()).unwrap();
    assert!(capture(&f.entry, "main").is_err());
    assert!(
        f.entry
            .worker_sessions
            .note_owner
            .pending
            .lock()
            .unwrap()
            .is_none()
    );
    f.entry.on_vault_unlocked();
    assert!(
        f.request(apply(&pending))
            .apply(&f.entry, old, &f.editor, || true)
            .is_err()
    );
    assert!(f.call(apply(&pending)).is_err());
    let outdated = f.review();
    assert!(f.entry.unsubscribe_window(&f.subscription, "main"));
    assert!(f.call(apply(&outdated)).is_err());
    f.subscription = f.entry.subscribe("main").unwrap().subscription_id;
    assert!(f.call(apply(&outdated)).is_err());
    let later = f.review();
    f.restart();
    assert!(f.call(apply(&later)).is_err());
    assert_eq!(f.count(), 1);
    let created = f.create();
    let undo = f.archive(&created);
    f.restart();
    assert!(f.call(apply(&undo)).is_err());
    let undo = f.archive(&created);
    f.entry.shutdown();
    assert!(f.call(apply(&undo)).is_err());
    assert!(f.item(id(&created)).archived_at.is_none());
}

#[tokio::test]
async fn r616_confirmation_is_exclusive_to_one_explicit_approval_and_original_target() {
    let f = setup();
    let first = f.review();
    let second = f.call(draft("Second draft")).unwrap();
    assert!(f.call(apply(&first)).is_err());
    let cancel = json!({"type":"dismiss","review":second["review"]});
    assert_eq!(f.call(cancel.clone()).unwrap()["status"], "dismissed");
    assert!(f.call(cancel).is_err());
    assert!(f.call(apply(&second)).is_err());
    for key in ["acknowledgePublic", "confirmed", "operationId", "createdBy"] {
        let preview = f.review();
        let mut confirm = apply(&preview);
        confirm[key] = match key {
            "operationId" | "createdBy" => json!(Uuid::new_v4().to_string()),
            _ => json!(false),
        };
        assert!(f.call(confirm).is_err());
        assert!(f.call(apply(&preview)).is_err());
    }
    let expired = f.review();
    f.entry
        .worker_sessions
        .note_owner
        .pending
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .until = Instant::now();
    assert!(f.call(apply(&expired)).is_err());
    let old = f.review();
    assert!(f.history()["items"].as_array().unwrap().is_empty());
    assert!(f.call(apply(&old)).is_err());
    assert_eq!(f.count(), 1);
}

#[path = "edge_tests.rs"]
mod edges;
#[path = "hosted.rs"]
mod hosted;

#[path = "version_tests.rs"]
mod version_tests;
