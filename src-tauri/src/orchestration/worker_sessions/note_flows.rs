use super::*;
use crate::notes::db::{self, CreateNoteInput, TagInput};

fn add(conn: &Connection, name: &str, text: &str, tags: &[&str]) -> String {
    let values = tags
        .iter()
        .map(|name| TagInput {
            id: None,
            name: (*name).into(),
            color: None,
        })
        .collect::<Vec<_>>();
    let ids = db::upsert_tags(conn, &values)
        .unwrap()
        .into_iter()
        .map(|tag| tag.id)
        .collect();
    db::create_note(
        conn,
        &CreateNoteInput {
            title: Some(name.into()),
            body: Some(text.into()),
            tag_ids: Some(ids),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

const PUBLIC: &[&str] = &["agent-public"];
const TITLE: &str = "Atlas 周报";
const BODY: &str = "Public draft\nSecond line";

fn setup(scope: &str) -> (Fixture, Connection) {
    let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(scope));
    let notes = Connection::open(f.temp.path().join("notes.db")).unwrap();
    db::init_db(&notes).unwrap();
    add(&notes, TITLE, BODY, PUBLIC);
    add(&notes, "Atlas private", "untagged", &[]);
    add(
        &notes,
        "Atlas mixed",
        "other label",
        &["agent-public", "private"],
    );
    let linked = add(&notes, "Atlas linked", "source", PUBLIC);
    notes
        .execute(
            "UPDATE notes SET source_session_id='private-session' WHERE id=?1",
            [linked],
        )
        .unwrap();
    let retired = add(&notes, "Atlas old", "was public", PUBLIC);
    notes
        .execute("UPDATE notes SET archived_at=99 WHERE id=?1", [retired])
        .unwrap();
    (f, notes)
}

impl Fixture {
    fn note_command(&self, cmd: Value) -> Result<Value> {
        self.request(cmd)
            .apply_for(&self.owner, self.owner.vault_epoch(), NOTES)
    }

    fn select_note(&self, query: &str) -> Result<Value> {
        self.note_command(json!({"type":"selectNotes","query":query}))
    }

    fn approve_note(&self, review: &Value) -> Result<Value> {
        self.note_command(json!({"type":"start","review":review["review"],"confirmed":true,"acknowledgePublicNotes":true}))
    }

    fn note_history(&self) -> Value {
        self.note_command(json!({"type":"history"})).unwrap()["items"].clone()
    }

    fn note_operation(&self) -> Arc<Operation> {
        let review = self.select_note(TITLE).unwrap();
        let ticket = self
            .owner
            .worker_sessions
            .take_for(
                self.dispatch(),
                &self.task,
                review["review"].as_str().unwrap(),
                self.owner.vault_epoch(),
                NOTES,
            )
            .unwrap();
        let op = Operation::new(ticket).unwrap();
        op.start(&self.owner).unwrap();
        op
    }
}

#[tokio::test]
async fn r254_public_notes_only_deliver_the_reviewed_projection_once_on_the_exact_lease() {
    for action in [NOTE_SEARCH, NOTE_READ] {
        let (f, conn) = setup(action);
        let more = add(&conn, "Atlas B", "another public text", PUBLIC);
        let q = if action == NOTE_SEARCH {
            "Atlas"
        } else {
            TITLE
        };
        let review = f.select_note(q).unwrap();
        let expected = if action == NOTE_SEARCH {
            json!({"action":action,"titles":["Atlas B",TITLE]})
        } else {
            json!({"action":action,"title":TITLE,"body":BODY})
        };
        assert_eq!(review["target"], expected);
        assert!(!review.to_string().contains(&more));
        let started = f.approve_note(&review).unwrap();
        assert!(f.approve_note(&review).is_err());
        let id = &started["operationId"];
        let status = json!({"action":"session.get","operationId":id});
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let item = f.invoke(status.clone()).result.unwrap();
                assert!(!item.to_string().contains("Atlas"));
                if item["state"] == "ready" {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        for request in [
            json!({"action":if action==NOTE_READ{NOTE_SEARCH}else{NOTE_READ},"operationId":id}),
            json!({"action":action,"operationId":id,"query":"other"}),
            json!({"action":action,"operationId":id,"id":more}),
            json!({"action":OBJECT_LIST,"operationId":id}),
        ] {
            assert!(!f.invoke(request).ok);
        }
        let query = json!({"action":action,"operationId":id});
        let mut body = f.invoke(query.clone()).result.unwrap();
        assert_eq!(body["operationId"], *id);
        body.as_object_mut().unwrap().remove("operationId");
        assert_eq!(body, expected);
        assert!(!f.invoke(query).ok);
        let history = f.note_history();
        assert_eq!(history[0]["state"], "consumed");
        assert!(f.history().as_array().unwrap().is_empty());
        assert!(!history.to_string().contains("Atlas"));
        let copy = f.temp.path().join("audit.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&copy)
            .unwrap();
        let bytes = std::fs::read(copy).unwrap();
        for text in [TITLE, BODY, &more, "Atlas private", "private-session"] {
            assert!(!bytes.windows(text.len()).any(|w| w == text.as_bytes()));
        }
    }
}

#[tokio::test]
async fn r254_unlabelled_linked_unsafe_duplicate_or_excess_notes_never_reach_a_review() {
    let (f, conn) = setup(NOTE_SEARCH);
    for query in [
        "Atlas old",
        "Atlas linked",
        "Atlas private",
        "Atlas mixed",
        "%",
        "_",
        " Atlas",
        "",
        "API_KEY=xyz",
    ] {
        assert!(f.select_note(query).is_err(), "{query}");
    }
    for (n, text) in [
        "api_key=whatever",
        "https://host.example/",
        "<b>hidden</b>",
        "a\u{202e}b",
        &"x".repeat(16 * 1024 + 1),
    ]
    .into_iter()
    .enumerate()
    {
        let title = format!("Unsafe {n}");
        add(&conn, &title, text, PUBLIC);
        assert!(f.select_note(&title).is_err());
    }
    for n in 0..9 {
        add(&conn, &format!("Batch {n}"), BODY, PUBLIC);
    }
    assert!(f.select_note("Batch").is_err());
    assert_eq!(
        f.select_note(TITLE).unwrap()["target"]["titles"],
        json!([TITLE])
    );
    add(&conn, TITLE, "second", PUBLIC);
    assert!(f.select_note(TITLE).is_err());
    let (f, conn) = setup(NOTE_READ);
    assert!(f.select_note("Atlas").is_err());
    add(&conn, TITLE, "second", PUBLIC);
    assert!(f.select_note(TITLE).is_err());
    assert_eq!(f.note_history(), json!([]));
}

#[tokio::test]
async fn r254_notes_mutation_even_if_reverted_revokes_preview_ready_result_and_live_grant() {
    let (f, conn) = setup(NOTE_READ);
    let change = || {
        conn.execute(
            "UPDATE notes SET body='brief change' WHERE title=?1",
            [TITLE],
        )
        .unwrap();
        conn.execute(
            "UPDATE notes SET body=?1 WHERE title=?2",
            params![BODY, TITLE],
        )
        .unwrap();
    };
    let reviewed = f.select_note(TITLE).unwrap();
    change();
    assert!(f.approve_note(&reviewed).is_err());
    let op = f.note_operation();
    assert!(op.publish(Projection::Notes([1; 32])).is_err());
    assert!(op.publish(Projection::Flag(true)).is_err());
    let output = engine::read(op.approval.clone(), op.stop.clone())
        .await
        .unwrap();
    op.publish(output).unwrap();
    change();
    assert!(!f.invoke(json!({"action":NOTE_READ,"operationId":op.id})).ok);
    op.finish("revoked");
    let op = f.note_operation();
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
            params![now_ms(), f.dispatch()],
        )
        .unwrap();
    assert!(matches!(
        engine::read(op.approval.clone(), op.stop.clone()).await,
        Err(Failure::Revoked)
    ));
    op.finish("revoked");
    assert_eq!(f.note_history()[0]["state"], "revoked");
}

#[tokio::test]
async fn r254_notes_require_the_main_writer_separate_consent_and_immediate_cancel_and_vault_revocation()
 {
    let (f, _conn) = setup(NOTE_READ);
    let query = json!({"type":"selectNotes","query":TITLE});
    assert!(
        execute_notes(f.owner.clone(), "detached", f.request(query.clone()))
            .await
            .is_err()
    );
    for endpoint in [STORAGE, REMOTE, COMMAND, workspace::COMMAND] {
        assert!(
            f.request(query.clone())
                .apply_for(&f.owner, f.owner.vault_epoch(), endpoint)
                .is_err()
        );
    }
    assert!(f.note_command(json!({"type":"list"})).is_err());
    assert!(
        serde_json::from_value::<Request>(json!({
            "taskId":f.task,"dispatchId":f.dispatch(),"generation":"g",
            "command":{"type":"selectNotes","query":TITLE,"path":"/other"}
        }))
        .is_err()
    );
    let review = execute_notes(f.owner.clone(), "main", f.request(query))
        .await
        .unwrap();
    assert!(
        f.note_command(json!({"type":"start","review":review["review"],"confirmed":true}))
            .is_err()
    );
    assert!(f.approve_note(&review).is_err());
    let fresh = f.select_note(TITLE).unwrap();
    f.note_command(json!({"type":"dismiss","review":fresh["review"]}))
        .unwrap();
    assert!(f.approve_note(&fresh).is_err());
    let op = f.note_operation();
    f.note_command(json!({"type":"cancel","operationId":op.id}))
        .unwrap();
    assert!(matches!(
        engine::read(op.approval.clone(), op.stop.clone()).await,
        Err(Failure::Cancelled)
    ));
    op.finish("cancelled");
    let op = f.note_operation();
    let output = engine::read(op.approval.clone(), op.stop.clone())
        .await
        .unwrap();
    op.publish(output).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(op.stop.is_cancelled());
    assert!(!f.invoke(json!({"action":NOTE_READ,"operationId":op.id})).ok);
    assert!(f.select_note(TITLE).is_err());
}

#[tokio::test]
async fn r254_note_replacement_linked_databases_and_untrusted_sidecars_close_the_source() {
    let (f, db) = setup(NOTE_READ);
    let path = f.temp.path().join("notes.db");
    let copy = f.temp.path().join("other.db");
    use std::os::unix::fs::PermissionsExt;
    let mode = |bits| std::fs::Permissions::from_mode(bits);
    std::fs::set_permissions(f.temp.path(), mode(0o770)).unwrap();
    assert!(f.select_note(TITLE).is_err());
    std::fs::set_permissions(f.temp.path(), mode(0o700)).unwrap();
    std::fs::set_permissions(&path, mode(0o660)).unwrap();
    assert!(f.select_note(TITLE).is_err());
    std::fs::set_permissions(&path, mode(0o600)).unwrap();
    let pending = f.select_note(TITLE).unwrap();
    drop(db);
    std::fs::copy(&path, &copy).unwrap();
    std::fs::rename(&copy, &path).unwrap();
    assert!(f.approve_note(&pending).is_err());
    std::fs::hard_link(&path, &copy).unwrap();
    assert!(f.select_note(TITLE).is_err());
    std::fs::remove_file(&copy).unwrap();
    assert!(f.select_note(TITLE).is_ok());
    let journal = path.with_file_name("notes.db-journal");
    std::os::unix::fs::symlink(&path, &journal).unwrap();
    assert!(f.select_note(TITLE).is_err());
    std::fs::remove_file(journal).unwrap();
    std::fs::rename(&path, &copy).unwrap();
    std::os::unix::fs::symlink(&copy, &path).unwrap();
    assert!(f.select_note(TITLE).is_err());
}

#[tokio::test]
#[ignore = "Hosted Linux disposable profile, paired CLI and real local socket"]
async fn orchestration_native_notes_isolated_cli_and_content_revocation() {
    use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    for (scope, cmd) in [(NOTE_SEARCH, "notes-search"), (NOTE_READ, "notes-read")] {
        let (f, db) = setup(scope);
        let socket = Listener::start(&f.owner).unwrap();
        let run_cli =
            |args: &[&str]| invoke_cli(&cli, Some(f.temp.path()), args, Some(&f.lease.token));
        for change in [false, true] {
            let call = |command| execute_notes(f.owner.clone(), "main", f.request(command));
            let reviewed = call(json!({"type":"selectNotes","query":TITLE}))
                .await
                .unwrap();
            let receipt = call(
                json!({"type":"start","confirmed":true,"acknowledgePublicNotes":true,
                "review":reviewed["review"]}),
            )
            .await
            .unwrap();
            let id = receipt["operationId"].as_str().unwrap();
            tokio::time::timeout(Duration::from_secs(8), async {
                loop {
                    let record = call(json!({"type":"history"})).await.unwrap();
                    assert_eq!(record["items"][0]["operationId"], id);
                    if record["items"][0]["state"] == "ready" {
                        break;
                    }
                    assert_eq!(record["items"][0]["state"], "reading");
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
            })
            .await
            .unwrap();
            let (status, list, _) = run_cli(&["session-list"]);
            assert_eq!(status, 0);
            assert_eq!(list["result"]["items"][0]["operationId"], id);
            assert!(!list.to_string().contains(TITLE));
            let args = [cmd, "--operation-id", id];
            if change {
                db.execute("UPDATE notes SET body='edited' WHERE title=?1", [TITLE])
                    .unwrap();
            }
            let (status, reply, errors) = run_cli(&args);
            assert!(!errors.contains(TITLE) && !errors.contains("Public draft"));
            if change {
                assert_ne!(status, 0);
                assert!(!reply.to_string().contains(TITLE));
                assert!(!reply.to_string().contains("edited"));
            } else {
                let mut result = reviewed["target"].clone();
                result["operationId"] = json!(id);
                assert_eq!(status, 0);
                assert_eq!(reply["result"], result);
                assert_eq!(f.note_history()[0]["state"], "consumed");
            }
            let (status, replay, _) = run_cli(&args);
            assert_ne!(status, 0);
            assert!(!replay.to_string().contains(TITLE));
        }
        socket.stop();
        assert!(!f.temp.path().join("orchestration.discovery.json").exists());
    }
}
