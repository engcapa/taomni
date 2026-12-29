use super::*;

fn request() -> Value {
    json!({"type":"followDocument","fromPageId":"rust-borrowing","pageId":"rust-slices","route":{"mode":"direct"}})
}

fn approved(f: &Fixture) -> Arc<Operation> {
    let view = command(f, request()).unwrap();
    assert_eq!(view["target"]["action"], FOLLOW);
    assert_eq!(view["target"]["page"]["id"], "rust-slices");
    assert_eq!(view["target"]["link"]["page"]["id"], "rust-borrowing");
    assert_eq!(view["target"]["link"]["relation"], "next");
    let review = f
        .owner
        .worker_sessions
        .take_for(
            f.dispatch(),
            &f.task,
            view["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
            WEB,
        )
        .unwrap();
    let op = Operation::new(review).unwrap();
    op.start(&f.owner).unwrap();
    op
}

#[tokio::test]
async fn r386_only_a_link_plan_can_approve_one_adjacent_pair_and_not_a_single_document() {
    let _paired = chat::tests::Pairing::isolated();
    assert!(single_plan("Codex", &[SNAPSHOT.into(), FOLLOW.into()]).is_err());
    let one = Fixture::with_plan(entry(), "placeholder", Some(SNAPSHOT));
    assert!(command(&one, request()).is_err());
    let f = Fixture::with_plan(entry(), "placeholder", Some(FOLLOW));
    assert!(command(&f, super::request()).is_err());
    let mut skipped = request();
    skipped["fromPageId"] = json!("rust-ownership");
    assert!(command(&f, skipped).is_err());
    let review = command(&f, request()).unwrap();
    let single = json!({"type":"start","review":review["review"],"confirmed":true,"acknowledgePublicDocument":true});
    assert!(command(&f, single).is_err());
    let history = command(&f, json!({"type":"history"})).unwrap();
    assert_eq!(history["items"], json!([]));
    let mut back = request();
    back["pageId"] = json!("rust-ownership");
    assert_eq!(
        command(&f, back).unwrap()["target"]["link"]["relation"],
        "prev"
    );
}

#[tokio::test]
async fn r386_missing_or_unrelated_link_can_neither_fetch_the_destination_nor_release_an_outline() {
    let _paired = chat::tests::Pairing::isolated();
    let f = Fixture::with_plan(entry(), "placeholder", Some(FOLLOW));
    let op = approved(&f);
    web::tests::verify_next(&op.approval);
    assert!(
        op.publish(web::tests::projection(&op.approval.token))
            .is_err()
    );
    assert!(op.publish(web::tests::link_projection("foreign")).is_err());
    op.publish(web::tests::link_projection(&op.approval.token))
        .unwrap();
    assert!(!f.invoke(json!({"action":SNAPSHOT,"operationId":op.id})).ok);
    let claim = json!({"action":FOLLOW,"operationId":op.id});
    let data = f.invoke(claim.clone()).result.unwrap();
    assert_eq!(data["source"]["pageId"], "rust-borrowing");
    assert_eq!(data["pageId"], "rust-slices");
    assert_eq!(data["source"]["relation"], "next");
    assert_ne!(data["source"]["sha256"], data["sha256"]);
    assert!(!f.invoke(claim).ok);
    let history = command(&f, json!({"type":"history"})).unwrap();
    assert_eq!(history["items"][0]["state"], "consumed");
    assert!(!history.to_string().contains("rust-borrowing"));
}

#[tokio::test]
async fn r386_cancel_lock_and_recovery_invalidate_the_same_two_page_decision() {
    let _paired = chat::tests::Pairing::isolated();
    for mode in ["cancel", "lock", "recover"] {
        let f = Fixture::with_plan(entry(), "placeholder", Some(FOLLOW));
        let op = approved(&f);
        match mode {
            "cancel" => {
                command(&f, json!({"type":"cancel","operationId":op.id})).unwrap();
            }
            "lock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            _ => {
                let s = f.owner.store_guard().unwrap();
                recover(&s.conn, now_ms()).unwrap();
                assert_eq!(s.conn.query_row("SELECT result FROM audit_log WHERE operation_id=?1 AND policy='worker.browser.link.v1'",
                    [&op.id],|r|r.get::<_,String>(0)).unwrap(),"interrupted");
            }
        }
        assert!(
            op.publish(web::tests::link_projection(&op.approval.token))
                .is_err()
        );
        assert!(!f.invoke(json!({"action":FOLLOW,"operationId":op.id})).ok);
        op.finish("revoked");
    }
}

#[tokio::test]
#[ignore = "Staged Linux reader and disposable sandbox required"]
async fn native_agent_document_link_needs_a_real_source_anchor_before_the_second_sandbox() {
    let _paired = chat::tests::Pairing::staged();
    let f = Fixture::with_plan(entry(), "placeholder", Some(FOLLOW));
    let op = approved(&f);
    let reply = web::tests::offline_link(op.approval.clone()).await;
    op.publish(reply).unwrap();
    let claim = json!({"action":FOLLOW,"operationId":op.id});
    let data = f.invoke(claim.clone()).result.unwrap();
    assert_eq!(data["source"]["pageId"], "rust-borrowing");
    assert_eq!(data["headings"][1]["text"], "Approved destination");
    assert!(!data.to_string().contains("Private source"));
    assert!(!f.invoke(claim).ok);
}

#[tokio::test]
#[ignore = "Staged Linux reader on an explicitly approved public egress runner"]
async fn native_agent_document_link_rechecks_two_known_chapters_before_disclosure() {
    assert_eq!(std::env::var("TAOMNI_QA_PUBLIC_DOCS").as_deref(), Ok("1"));
    let _paired = chat::tests::Pairing::staged();
    let f = Fixture::with_plan(entry(), "placeholder", Some(FOLLOW));
    let review = command(&f, request()).unwrap();
    let receipt=command(&f,json!({"type":"start","review":review["review"],"confirmed":true,"acknowledgePublicLink":true})).unwrap();
    tokio::time::timeout(Duration::from_secs(84), async {
        loop {
            let view = command(&f, json!({"type":"history"})).unwrap();
            if view["items"][0]["state"] == "ready" {
                break;
            }
            assert_eq!(view["items"][0]["state"], "reading");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    let body = f
        .invoke(json!({"action":FOLLOW,"operationId":receipt["operationId"]}))
        .result
        .unwrap();
    assert_eq!(body["headings"][0]["text"], "The Slice Type");
    assert_eq!(
        body["source"]["url"],
        review["target"]["link"]["page"]["url"]
    );
    assert_eq!(body["url"], review["target"]["page"]["url"]);
    assert_ne!(body["source"]["sha256"], body["sha256"]);
}
