use super::*;

fn chat_request(f: &Fixture, cmd: Value) -> Result<Value> {
    f.request(cmd)
        .apply_for(&f.owner, f.owner.vault_epoch(), LOCAL_CHAT)
}

fn operation(f: &Fixture) -> Arc<Operation> {
    let vault = f.owner.vault_epoch();
    let access = Access::load(
        &f.owner,
        &f.owner.store_guard().unwrap(),
        &f.task,
        f.dispatch(),
        vault,
    )
    .unwrap();
    assert_eq!(access.scope, Scope::Chat);
    let resource = Resource::Chat(Box::new(chat::tests::input(&f.owner)));
    let review = Arc::new(Review {
        gate: Mutex::new(()),
        owner: Arc::downgrade(&f.owner),
        access,
        resource,
        token: Uuid::new_v4().to_string(),
        expires: now_ms() + 60_000,
    });
    review.check().unwrap();
    f.owner
        .worker_sessions
        .retain_review(review.clone())
        .unwrap();
    assert!(
        f.owner
            .worker_sessions
            .take_for(f.dispatch(), &f.task, &review.token, vault, NOTES)
            .is_err()
    );
    let approved = f
        .owner
        .worker_sessions
        .take_for(f.dispatch(), &f.task, &review.token, vault, LOCAL_CHAT)
        .unwrap();
    let op = Operation::new(approved).unwrap();
    op.start(&f.owner).unwrap();
    op
}

#[test]
fn r366_local_answer_is_released_only_to_the_bound_worker_once_without_storing_text() {
    let _paired = chat::tests::Pairing::isolated();
    let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(CHAT));
    let op = operation(&f);
    assert!(op.publish(chat::tests::result("different")).is_err());
    op.publish(chat::tests::result(&op.approval.token)).unwrap();
    let current = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(current["state"], "ready");
    assert!(!current.to_string().contains("Synthetic"));
    for extra in [
        json!({"action":CHAT,"operationId":op.id,"prompt":"different"}),
        json!({"action":CHAT,"operationId":Uuid::new_v4().to_string()}),
        json!({"action":NOTE_READ,"operationId":op.id}),
    ] {
        assert!(!f.invoke(extra).ok);
    }
    let claim = json!({"action":CHAT,"operationId":op.id});
    let reply = f.invoke(claim.clone()).result.unwrap();
    assert_eq!(reply["text"], "Synthetic response");
    assert_eq!(reply["inputTokens"], 24);
    assert!(!f.invoke(claim).ok);
    let history = chat_request(&f, json!({"type":"history"})).unwrap();
    assert_eq!(history["items"][0]["state"], "consumed");
    assert!(!history.to_string().contains("Synthetic"));
    assert!(f.history().as_array().unwrap().is_empty());
    let dest = f.temp.path().join("audit.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&dest)
        .unwrap();
    let bytes = std::fs::read(dest).unwrap();
    for raw in ["Synthetic public question", "Synthetic response"] {
        assert!(!bytes.windows(raw.len()).any(|w| w == raw.as_bytes()));
    }
}

#[test]
fn r366_stop_or_vault_change_rejects_late_generation_and_prevents_a_second_delivery() {
    let _paired = chat::tests::Pairing::isolated();
    for lock in [false, true] {
        let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(CHAT));
        let op = operation(&f);
        if lock {
            f.owner.on_vault_locked(now_ms()).unwrap();
            f.owner.on_vault_unlocked();
        } else {
            assert!(chat_request(&f, json!({"type":"cancel","operationId":"other"})).is_err());
            let stopped = chat_request(&f, json!({"type":"cancel","operationId":op.id})).unwrap();
            assert_eq!(stopped["status"], "cancelling");
        }
        assert!(op.stop.is_cancelled());
        assert!(op.publish(chat::tests::result(&op.approval.token)).is_err());
        assert!(!f.invoke(json!({"action":CHAT,"operationId":op.id})).ok);
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r366_owner_review_does_not_expand_a_notes_grant_or_approve_an_unavailable_model() {
    let _paired = chat::tests::Pairing::isolated();
    assert!(single_plan("Codex", &[CHAT.into(), NOTE_READ.into()]).is_err());
    assert!(single_plan("Taomni Built-in", &[CHAT.into()]).is_err());
    let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(NOTE_READ));
    let ask = json!({"type":"askPublic","modelId":"qwen3-0-6b-q8-0","prompt":"Public question"});
    assert!(chat_request(&f, ask.clone()).is_err());
    assert!(
        execute_chat(f.owner.clone(), "detached", f.request(ask.clone()))
            .await
            .is_err()
    );
    let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(CHAT));
    assert_eq!(
        chat_request(&f, json!({"type":"list"})).unwrap()["models"],
        json!([])
    );
    assert!(chat_request(&f, ask.clone()).is_err());
    assert!(f.command(ask.clone()).is_err());
    let mut forged = ask;
    forged["path"] = json!("a.gguf");
    assert!(
        serde_json::from_value::<Request>(json!({"generation":"g","taskId":"t","command":forged}))
            .is_err()
    );
    assert!(
        chat_request(&f, json!({"type":"history"})).unwrap()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

// Provision a fresh, already verified model on an isolated runner. The
// runner must check the source digest before handing off this local path.
#[tokio::test]
#[ignore = "requires a preprovisioned Qwen image, a matching CLI and native bwrap"]
async fn native_agent_local_qwen_chat_uses_one_offline_approved_answer() {
    let _paired = chat::tests::Pairing::staged();
    let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(CHAT));
    let source = std::env::var_os("TAOMNI_QA_QWEN_MODEL").expect("isolated fixture required");
    let digest = "9465e63a22add5354d9bb4b99e90117043c7124007664907259bd16d043bb031";
    let root = f.temp.path().join("agent-models");
    crate::orchestration::provider_private::ensure_private_directory(&root).unwrap();
    let path = root.join(format!("{digest}.gguf"));
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        let bytes = std::io::copy(&mut std::fs::File::open(source).unwrap(), &mut file).unwrap();
        assert_eq!(bytes, 639446688);
        file.sync_all().unwrap();
    }
    let ask = || {
        chat_request(
            &f,
            json!({"type":"askPublic","modelId":"qwen3-0-6b-q8-0",
        "prompt":"Reply with one word. What color is a clear daytime sky?"}),
        )
        .unwrap()
    };
    let first = ask();
    assert!(
        chat_request(
            &f,
            json!({"type":"start","review":first["review"],"confirmed":true})
        )
        .is_err()
    );
    let next = ask();
    let started = chat_request(
        &f,
        json!({"type":"start","review":next["review"],"confirmed":true,
        "acknowledgePublicChat":true}),
    )
    .unwrap();
    let op = &started["operationId"];
    tokio::time::timeout(Duration::from_secs(80), async {
        loop {
            let view = f
                .invoke(json!({"action":"session.get","operationId":op}))
                .result
                .unwrap();
            if view["state"] == "ready" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
    .await
    .unwrap();
    let request = json!({"action":CHAT,"operationId":op});
    let result = f.invoke(request.clone()).result.unwrap();
    assert_eq!(result["modelId"], "qwen3-0-6b-q8-0");
    assert!(
        result["text"]
            .as_str()
            .is_some_and(|s| s.to_ascii_lowercase().contains("blue"))
    );
    assert!(
        result["outputTokens"]
            .as_u64()
            .is_some_and(|n| (1..=128).contains(&n))
    );
    assert!(!f.invoke(request).ok);
    assert_eq!(
        chat_request(&f, json!({"type":"history"})).unwrap()["items"][0]["state"],
        "consumed"
    );
}

#[test]
fn r366_restart_and_backup_match_the_audit_to_the_interrupted_or_withdrawn_answer() {
    let _paired = chat::tests::Pairing::isolated();
    for ready in [false, true] {
        let f = Fixture::with_plan(entry(), "synthetic-db-value", Some(CHAT));
        let op = operation(&f);
        if ready {
            op.publish(chat::tests::result(&op.approval.token)).unwrap();
        }
        let path = f.temp.path().join("offline-backup.db");
        let expected = if ready { "revoked" } else { "interrupted" };
        {
            let store = f.owner.store_guard().unwrap();
            store.backup_to_path(&path).unwrap();
            let backup = Connection::open(&path).unwrap();
            recover(&store.conn, now_ms()).unwrap();
            for conn in [&backup, &store.conn] {
                let (state,audit):(String,String)=conn.query_row(
                    "SELECT r.state,a.result FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
                     WHERE r.operation_id=?1 AND a.policy='worker.local.chat.v1'",
                    [&op.id],|r| Ok((r.get(0)?,r.get(1)?))).unwrap();
                assert_eq!(state, expected);
                assert_eq!(audit, expected);
            }
        }
        assert!(!f.invoke(json!({"action":CHAT,"operationId":op.id})).ok);
        op.finish("revoked");
    }
}
