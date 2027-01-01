//! Exercise store, ownership, receipt and worker boundaries without network I/O.
use super::*;

fn row() -> Value {
    let mut entry = ssh::tests::entry(false);
    entry["ssh"]
        .as_object_mut()
        .unwrap()
        .remove("expectedRevision");
    entry["ssh"]["expectedTree"] = json!("d".repeat(64));
    entry
}

fn setup() -> Fixture {
    let target = row();
    ssh::CATALOG.set(Some(json!([target]).to_string()));
    Fixture::setup(target, "synthetic-db-value")
}

fn pick(f: &Fixture) -> Value {
    let subscriber = f.owner.subscribe("main").unwrap().subscription_id;
    let targets = f.remote_request(json!({"type":"list"})).unwrap();
    let target = &targets["targets"][0];
    let result = f
        .remote_request(json!({"type":"review","targetRef":target["targetRef"],
        "route":{"mode":"direct"},"treeOwner":subscriber}))
        .unwrap();
    assert_eq!(result["treeOwner"], subscriber);
    assert_eq!(&result["target"], target);
    assert_eq!(result["hostChanged"], false);
    redacted(&result);
    result
}

fn approval(view: &Value) -> Value {
    let target = &view["target"];
    let pin = &target["ssh"];
    json!({"confirmed":true,"treeOwner":view["treeOwner"],"targetRef":target["targetRef"],
        "root":pin["root"],"hostKeySha256":pin["hostKeySha256"],"expectedTree":pin["expectedTree"]})
}

fn operation(f: &Fixture) -> Arc<Operation> {
    let view = pick(f);
    let review = f.remote_cached(view["review"].as_str().unwrap());
    let ack = serde_json::from_value(approval(&view)).unwrap();
    let digest = ssh::tree::confirm(&f.owner, &review, Some(&ack)).unwrap();
    assert_eq!(digest.as_deref(), view["target"]["targetRef"].as_str());
    assert!(ssh::tree::confirm(&f.owner, &review, Some(&ack)).is_err());
    let op = Operation::new(review).unwrap();
    op.start(&f.owner).unwrap();
    op
}

fn claim(op: &Operation) -> Value {
    json!({"action":SSH_TREE,"operationId":op.id})
}

#[tokio::test]
async fn r1543_tree_rejects_other_grants_subscribers_and_changed_selections() {
    let f = setup();
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["sshTree"], true);
    assert_ne!(main.settings["sshRevision"], true);
    let other = f.owner.subscribe("other").unwrap();
    assert_ne!(other.settings["sshTree"], true);
    assert!(f.remote_review().is_err());
    assert!(f.command(json!({"type":"list"})).is_err());
    let target = f.remote_request(json!({"type":"list"})).unwrap()["targets"][0].clone();
    assert_eq!(target["ssh"]["expectedTree"], "d".repeat(64));
    assert!(target["ssh"].get("expectedRevision").is_none());
    for (field, subscriber) in [
        ("treeOwner", &other.subscription_id),
        ("pathsOwner", &main.subscription_id),
    ] {
        let mut wrong =
            json!({"type":"review","targetRef":target["targetRef"],"route":{"mode":"direct"}});
        wrong[field] = json!(subscriber);
        assert!(f.remote_request(wrong).is_err());
    }
    for (field, bad) in [
        ("confirmed", json!(false)),
        ("treeOwner", json!(main.subscription_id)),
        ("targetRef", json!("a".repeat(64))),
        ("expectedTree", json!("a".repeat(64))),
        ("root", json!("/srv/taomni/other")),
        ("hostKeySha256", json!("other")),
    ] {
        let view = pick(&f);
        let mut ack = approval(&view);
        ack[field] = bad;
        let command =
            json!({"type":"start","review":view["review"],"confirmed":true,"acknowledgeTree":ack});
        assert!(f.remote_request(command).is_err(), "{field}");
    }
    let view = pick(&f);
    assert!(
        f.remote_request(json!({"type":"start","confirmed":true,"review":view["review"]}))
            .is_err()
    );
    for invalid in [
        Value::Null,
        json!({"command":"status"}),
        json!({"treeOwner":"x"}),
    ] {
        let cmd = json!({"type":"start","confirmed":true,"review":view["review"],"acknowledgeTree":invalid});
        assert!(
            serde_json::from_value::<Request>(
                json!({"generation":"g","taskId":f.task,"command":cmd})
            )
            .is_err()
        );
    }
    assert!(
        f.remote_request(json!({"type":"history"})).unwrap()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn r1544_tree_worker_receives_one_boolean_only_for_the_original_operation() {
    for same in [true, false] {
        let f = setup();
        let op = operation(&f);
        let comparison = ssh::comparison::projection(&op.approval, Scope::SshTree, same).unwrap();
        assert!(
            op.publish(op.sample_comparison(Scope::SshRevision, true))
                .is_err()
        );
        assert!(
            op.publish(op.sample_comparison(Scope::SftpVerify, true))
                .is_err()
        );
        for bad in op.altered_comparisons() {
            assert!(op.publish(bad).is_err());
            assert!(op.data.lock().unwrap().is_none());
        }
        op.publish(comparison).unwrap();
        for bad in op.altered_comparisons() {
            let original = op.data.lock().unwrap().replace(bad).unwrap();
            assert!(!f.invoke(claim(&op)).ok);
            assert!(op.data.lock().unwrap().replace(original).is_some());
            op.ensure_current().unwrap();
        }
        let status = f
            .invoke(json!({"action":"session.get","operationId":op.id}))
            .result
            .unwrap();
        assert_eq!(status["action"], SSH_TREE);
        assert_eq!(status["state"], "ready");
        for wrong in [
            json!({"action":REVISION,"operationId":op.id}),
            json!({"action":SFTP_VERIFY,"operationId":op.id}),
            json!({"action":SSH_TREE,"operationId":op.id,"expectedTree":"d".repeat(64)}),
            json!({"action":SSH_TREE,"operationId":op.id,"root":"/srv/taomni/example"}),
        ] {
            assert!(!f.invoke(wrong).ok);
        }
        let value = f.invoke(claim(&op)).result.unwrap();
        redacted(&value);
        assert_eq!(
            value,
            json!({"operationId":op.id,"action":SSH_TREE,"treeMatches":same,"exitCode":0})
        );
        assert!(!f.invoke(claim(&op)).ok);
        assert_eq!(
            f.remote_request(json!({"type":"history"})).unwrap()["items"][0]["state"],
            "consumed"
        );
        assert_eq!(f.history(), json!([]));
    }
}

#[tokio::test]
async fn r1545_tree_rechecks_owner_vault_and_both_durable_receipts() {
    for reason in [
        "owner",
        "owner_ready",
        "vault",
        "changed",
        "receipt",
        "audit",
        "cancel",
    ] {
        let f = setup();
        let op = operation(&f);
        let result = ssh::comparison::projection(&op.approval, Scope::SshTree, true).unwrap();
        if reason != "owner" {
            op.publish(result).unwrap();
        }
        match reason {
            "owner" | "owner_ready" => {
                let remote = op.approval.remote().unwrap();
                let subscriber = remote.selection_grant.as_ref().unwrap().subscriber();
                let replacement = f.owner.subscribe("main").unwrap();
                assert_ne!(subscriber, replacement.subscription_id);
                op.ensure_current().unwrap();
                assert!(f.owner.unsubscribe_window(subscriber, "main"));
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "changed" => {
                let mut target = row();
                target["ssh"]["expectedTree"] = json!("e".repeat(64));
                ssh::CATALOG.set(Some(json!([target]).to_string()));
            }
            "receipt" => f.damage_ready_target(&op),
            "audit" => {
                f.owner.store_guard().unwrap().conn.execute(
                    "UPDATE audit_log SET policy='worker.session.ssh.revision.v1' WHERE operation_id=?1",[&op.id]).unwrap();
            }
            "cancel" => {
                assert_eq!(
                    f.remote_request(json!({"type":"cancel","operationId":op.id}))
                        .unwrap()["status"],
                    "revoked"
                );
            }
            _ => unreachable!(),
        }
        assert!(op.ensure_current().is_err(), "{reason}");
        assert!(
            ssh::comparison::projection(&op.approval, Scope::SshTree, true).is_err(),
            "{reason}"
        );
        assert!(!f.invoke(claim(&op)).ok, "{reason}");
    }
}

#[tokio::test]
async fn r2068_subtree_approval_and_one_time_worker_claim_cannot_be_reused_for_the_root() {
    for same in [true, false] {
        let mut target = row();
        target["ssh"]["treeDirectory"] = json!("docs/guide");
        ssh::CATALOG.set(Some(json!([target]).to_string()));
        let f = Fixture::setup(target, "synthetic-db-value");
        let view = pick(&f);
        let review = f.remote_cached(view["review"].as_str().unwrap());
        assert_eq!(view["target"]["ssh"]["treeDirectory"], "docs/guide");
        let mut input = approval(&view);
        let root = serde_json::from_value(input.clone()).unwrap();
        assert!(ssh::tree::confirm(&f.owner, &review, Some(&root)).is_err());
        input["treeDirectory"] = Value::Null;
        assert!(serde_json::from_value::<ssh::tree::Consent>(input.clone()).is_err());
        input["treeDirectory"] = json!("docs/other");
        let other = serde_json::from_value(input.clone()).unwrap();
        assert!(ssh::tree::confirm(&f.owner, &review, Some(&other)).is_err());
        input["treeDirectory"] = json!("docs/guide");
        let ack = serde_json::from_value(input).unwrap();
        ssh::tree::confirm(&f.owner, &review, Some(&ack)).unwrap();
        let op = Operation::new(review).unwrap();
        op.start(&f.owner).unwrap();
        let comparison = ssh::comparison::projection(&op.approval, Scope::SshTree, same).unwrap();
        op.publish(comparison).unwrap();
        let status = f
            .invoke(json!({"action":"session.get","operationId":op.id}))
            .result
            .unwrap();
        assert_eq!(status["view"], "gitSubtree");
        assert!(!status.to_string().contains("docs/guide"));
        assert!(!f.invoke(claim(&op)).ok);
        let request = json!({"action":SSH_TREE,"operationId":op.id,"view":"gitSubtree"});
        let mut extra = request.clone();
        extra["treeDirectory"] = json!("docs/guide");
        assert!(!f.invoke(extra).ok);
        let result = f.invoke(request.clone()).result.unwrap();
        assert_eq!(
            result,
            json!({"operationId":op.id,"action":SSH_TREE,"view":"gitSubtree",
            "subtreeMatches":same,"exitCode":0})
        );
        assert!(!f.invoke(request).ok);
    }
    let f = setup();
    let op = operation(&f);
    op.publish(ssh::comparison::projection(&op.approval, Scope::SshTree, true).unwrap())
        .unwrap();
    assert!(
        !f.invoke(json!({"operationId":op.id,"action":SSH_TREE,"view":"gitSubtree"}))
            .ok
    );
    assert_eq!(f.invoke(claim(&op)).result.unwrap()["treeMatches"], true);
}
