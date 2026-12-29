use super::*;

fn command(f: &Fixture, cmd: Value) -> Result<Value> {
    f.request(cmd)
        .apply_for(&f.owner, f.owner.vault_epoch(), WEB)
}

fn request() -> Value {
    json!({"type":"openDocument","pageId":"rust-slices","route":{"mode":"direct"}})
}

fn approved(f: &Fixture) -> Arc<Operation> {
    let view = command(f, request()).unwrap();
    assert_eq!(view["target"]["action"], SNAPSHOT);
    assert_eq!(view["target"]["page"]["id"], "rust-slices");
    assert_eq!(view["route"]["mode"], "direct");
    let token = view["review"].as_str().unwrap();
    let review = f
        .owner
        .worker_sessions
        .take_for(f.dispatch(), &f.task, token, f.owner.vault_epoch(), WEB)
        .unwrap();
    let op = Operation::new(review).unwrap();
    op.start(&f.owner).unwrap();
    op
}

#[tokio::test]
async fn r376_public_document_review_rejects_another_actor_route_missing_consent_and_replay() {
    let _paired = chat::tests::Pairing::isolated();
    assert!(single_plan("Codex", &[SNAPSHOT.into(), CHAT.into()]).is_err());
    let notes = Fixture::with_plan(entry(), "placeholder", Some(NOTE_READ));
    assert!(command(&notes, request()).is_err());
    let f = Fixture::with_plan(entry(), "placeholder", Some(SNAPSHOT));
    assert!(
        execute_web(f.owner.clone(), "detached", f.request(request()))
            .await
            .is_err()
    );
    assert!(f.command(request()).is_err());
    let list = command(&f, json!({"type":"list"})).unwrap();
    assert_eq!(list["route"]["mode"], "settings");
    assert_eq!(list["pages"].as_array().unwrap().len(), 3);
    let mut bad = request();
    bad["route"] = json!({"mode":"custom","url":"http://user:secret@invalid.example/"});
    assert!(command(&f, bad).is_err());
    for key in ["url", "dataDir", "selector", "cookie", "script", "redirect"] {
        let mut bad = request();
        bad[key] = json!("other");
        assert!(
            serde_json::from_value::<Request>(
                json!({"generation":"g","taskId":f.task,"command":bad})
            )
            .is_err()
        );
    }
    let token = command(&f, request()).unwrap()["review"].clone();
    for more in [false, true] {
        let start = json!({"type":"start","review":token,"confirmed":true,"acknowledgePublicDocument":more});
        assert!(command(&f, start).is_err());
    }
    assert!(
        command(&f, json!({"type":"history"})).unwrap()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        command(&f, json!({"type":"list"})).unwrap()["route"]["mode"],
        "settings"
    );
}

#[tokio::test]
async fn r376_report_is_bound_to_its_token_and_worker_and_does_not_replay_or_copy_html() {
    let _paired = chat::tests::Pairing::isolated();
    let f = Fixture::with_plan(entry(), "placeholder", Some(SNAPSHOT));
    let op = approved(&f);
    assert!(op.publish(web::tests::projection("different")).is_err());
    op.publish(web::tests::projection(&op.approval.token))
        .unwrap();
    assert_eq!(
        command(&f, json!({"type":"list"})).unwrap()["route"]["mode"],
        "direct"
    );
    assert!(!f.invoke(json!({"action":CHAT,"operationId":op.id})).ok);
    assert!(
        !f.invoke(json!({"action":SNAPSHOT,"operationId":op.id,"pageId":"rust-slices"}))
            .ok
    );
    let query = json!({"action":SNAPSHOT,"operationId":op.id});
    let result = f.invoke(query.clone()).result.unwrap();
    assert_eq!(result["headings"][1]["text"], "Sample public heading");
    assert_eq!(result["pageId"], "rust-slices");
    assert!(!f.invoke(query).ok);
    let history = command(&f, json!({"type":"history"})).unwrap();
    assert_eq!(history["items"][0]["state"], "consumed");
    assert!(!history.to_string().contains("heading"));
    let path = f.temp.path().join("document-review.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&path)
        .unwrap();
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM settings WHERE key='worker.browser.route.v1'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    let bytes = std::fs::read(path).unwrap();
    for marker in ["Sample public heading", "ch04-03-slices.html"] {
        assert!(!bytes.windows(marker.len()).any(|w| w == marker.as_bytes()));
    }
}

#[tokio::test]
async fn r376_extra_or_missing_host_replacement_revocation_and_backup_stop_delivery() {
    let _paired = chat::tests::Pairing::isolated();
    for outcome in ["extra", "missing", "vault", "recover", "cancel"] {
        let f = Fixture::with_plan(entry(), "placeholder", Some(SNAPSHOT));
        let op = approved(&f);
        op.publish(web::tests::projection(&op.approval.token))
            .unwrap();
        match outcome {
            "extra" | "missing" => {
                let mut targets = vec!["local:workspace", "browser:sandbox"];
                if outcome == "extra" {
                    targets.extend([WEB_HOST, "browser:host:other.invalid"]);
                }
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE grants SET destinations_json=?1 WHERE dispatch_id=?2",
                        params![json!(targets).to_string(), f.dispatch()],
                    )
                    .unwrap();
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            "recover" => {
                let s = f.owner.store_guard().unwrap();
                recover(&s.conn, now_ms()).unwrap();
                assert_eq!(
                    s.conn
                        .query_row(
                            "SELECT result FROM audit_log WHERE operation_id=?1",
                            [&op.id],
                            |r| r.get::<_, String>(0)
                        )
                        .unwrap(),
                    "revoked"
                );
            }
            _ => {
                command(&f, json!({"type":"cancel","operationId":op.id})).unwrap();
            }
        }
        assert!(
            !f.invoke(json!({"action":SNAPSHOT,"operationId":op.id})).ok,
            "{outcome}"
        );
        op.finish("revoked");
    }
}

#[tokio::test]
#[ignore = "Requires the staged Linux CLI, private tmpfs and a working sandbox on the QA runner"]
async fn native_agent_public_document_reads_an_isolated_outline_without_a_network() {
    let _paired = chat::tests::Pairing::staged();
    let f = Fixture::with_plan(entry(), "placeholder", Some(SNAPSHOT));
    let op = approved(&f);
    let reply = web::tests::offline(op.approval.clone()).await;
    op.publish(reply).unwrap();
    let claim = json!({"action":SNAPSHOT,"operationId":op.id});
    let body = f.invoke(claim.clone()).result.unwrap();
    assert_eq!(body["headings"][1]["text"], "Approved heading");
    assert_eq!(body["headings"].as_array().unwrap().len(), 2);
    assert!(!body.to_string().contains("unselected.invalid"));
    assert!(!f.invoke(claim).ok);
}

#[tokio::test]
#[ignore = "Requires explicit public documentation egress and the staged, same-source Linux companion"]
async fn native_agent_public_document_reaches_only_the_reviewed_edition() {
    assert_eq!(std::env::var("TAOMNI_QA_PUBLIC_DOCS").as_deref(), Ok("1"));
    let _paired = chat::tests::Pairing::staged();
    let f = Fixture::with_plan(entry(), "placeholder", Some(SNAPSHOT));
    let first = command(&f, request()).unwrap();
    let reply=command(&f,json!({"type":"start","review":first["review"],"confirmed":true,"acknowledgePublicDocument":true})).unwrap();
    let op = &reply["operationId"];
    tokio::time::timeout(Duration::from_secs(70), async {
        loop {
            let status = command(&f, json!({"type":"history"})).unwrap();
            let state = &status["items"][0]["state"];
            if state == "ready" {
                break;
            }
            assert_eq!(state, "reading");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    let body = f
        .invoke(json!({"action":SNAPSHOT,"operationId":op}))
        .result
        .unwrap();
    assert_eq!(body["headings"][0]["text"], "The Slice Type");
    assert_eq!(body["url"], first["target"]["page"]["url"]);
    assert!(body["bytes"].as_u64().unwrap() > 500);
}

#[path = "web_link_flows.rs"]
mod link_flows;
