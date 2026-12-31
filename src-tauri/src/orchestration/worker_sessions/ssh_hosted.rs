//! Hosted disposable OpenSSH server only. The Python runner supplies an
//! isolated SSH account, a chrooted SFTP account and disposable host keys.
use super::*;

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux OpenSSH on loopback, provisioned in a disposable container"]
async fn orchestration_native_independent_ssh_revision_and_sftp_file() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let targets = catalog::for_endpoint(REMOTE).unwrap();
    let [target] = targets.as_slice() else {
        panic!("one target required")
    };
    assert_eq!(target.host, "127.0.0.1");
    assert!(target.port > 1024);
    assert_eq!(target.environment, "test");
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_SSH_PASSWORD").unwrap());
    assert_eq!(secret.len(), 64);
    let f = Fixture::setup(serde_json::to_value(target).unwrap(), &secret);
    let mode = std::env::var("TAOMNI_QA_SSH_MODE").unwrap();
    let call = |command| execute_remote(f.owner.clone(), "main", f.request(command));
    let tree = target.scope() == Scope::SshTree;
    let mut pick = json!({"type":"review","targetRef":target.digest(),"route":{"mode":"direct"}});
    if tree {
        pick["treeOwner"] = json!(f.owner.subscribe("main").unwrap().subscription_id);
    }
    let approved = call(pick.clone()).await.unwrap();
    redacted(&approved);
    assert_eq!(approved["hostChanged"], false);
    let mut decision = json!({"type":"start","review":approved["review"],"confirmed":true});
    if tree {
        assert_eq!(approved["treeOwner"], pick["treeOwner"]);
        let pin = target.ssh.as_ref().unwrap();
        decision["acknowledgeTree"] = json!({"confirmed":true,"targetRef":target.digest(),
            "treeOwner":pick["treeOwner"],"expectedTree":pin.expected_tree,"root":pin.root,
            "hostKeySha256":pin.host_key_sha256});
    }
    let started = call(decision.clone()).await.unwrap();
    if tree {
        assert_eq!(started["treeTarget"], target.digest());
    }
    let id = started["operationId"].as_str().unwrap();
    assert!(call(decision).await.is_err());
    let expected = match mode.as_str() {
        "match" | "different" => "ready",
        "replaced" => "permissions",
        "cancel" => {
            tokio::time::sleep(Duration::from_millis(350)).await;
            let response = call(json!({"type":"cancel","operationId":id}))
                .await
                .unwrap();
            assert_eq!(response["status"], "cancelling");
            "unconfirmed"
        }
        "link" => "permissions",
        _ => panic!("unexpected mode"),
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let response = call(json!({"type":"history"})).await.unwrap();
            let item = &response["items"][0];
            assert_eq!(item["operationId"], id);
            if item["state"] == expected {
                break;
            }
            assert!(
                item["state"] == "reading" || item["state"] == "cancelling",
                "{item:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let action = target.scope().action();
    let read = json!({"action":action,"operationId":id});
    if expected == "ready" {
        let response = f.invoke(read.clone()).result.unwrap();
        assert_eq!(
            response[if tree { "treeMatches" } else { "matches" }],
            mode == "match"
        );
        assert_eq!(
            response.as_object().unwrap().len(),
            if action == SFTP_VERIFY { 3 } else { 4 }
        );
        assert_eq!(response["action"], action);
        if tree || action == REVISION {
            assert_eq!(response["exitCode"], 0);
        }
        assert!(!response.to_string().contains(secret.as_str()));
        assert!(!response.to_string().contains("release.bin"));
        assert!(!response.to_string().contains("127.0.0.1"));
    }
    assert!(!f.invoke(read).ok);
    if mode == "replaced" {
        let next = call(pick).await.unwrap();
        assert_eq!(next["hostChanged"], true);
        assert!(
            call(json!({"type":"start","review":next["review"],"confirmed":true}))
                .await
                .is_err()
        );
    }
}
