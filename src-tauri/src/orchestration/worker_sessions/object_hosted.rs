//! Hosted disposable loopback TLS service only. The account policy is
//! restricted to a single synthetic MinIO object by storage-session.py.
use super::*;

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only with the matching TLS MinIO container"]
async fn orchestration_native_storage_object_size_verification_and_denial() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let targets = catalog::for_endpoint(STORAGE).unwrap();
    let [target] = targets.as_slice() else {
        panic!("one object required")
    };
    assert_eq!(target.host, "127.0.0.1");
    assert!(target.port > 1024);
    assert_eq!(target.environment, "test");
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_OBJECT_SECRET").unwrap());
    assert_eq!(secret.len(), 64);
    let mode = std::env::var("TAOMNI_QA_OBJECT_MODE").unwrap();
    let f = Fixture::setup(serde_json::to_value(target).unwrap(), &secret);
    let call = |command| execute_storage(f.owner.clone(), "main", f.request(command));
    let approved =
        call(json!({"type":"review","targetRef":target.digest(),"route":{"mode":"direct"}}))
            .await
            .unwrap();
    redacted(&approved);
    assert!(!approved.to_string().contains(secret.as_str()));
    assert!(!approved.to_string().contains(&target.principal));
    let decision = json!({"type":"start","review":approved["review"],"confirmed":true});
    let started = call(decision.clone()).await.unwrap();
    let id = started["operationId"].as_str().unwrap();
    assert!(call(decision).await.is_err());
    let expected = match mode.as_str() {
        "size" | "match" | "mismatch" => "ready",
        "forbidden" => "permissions",
        "cancel" => {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let response = call(json!({"type":"cancel","operationId":id}))
                .await
                .unwrap();
            assert_eq!(response["status"], "cancelling");
            "unconfirmed"
        }
        _ => panic!("invalid fixture type"),
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let reply = call(json!({"type":"history"})).await.unwrap();
            let item = &reply["items"][0];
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
        if mode == "size" {
            assert_eq!(
                response,
                json!({"operationId":id,"action":OBJECT_SIZE,"bytes":4})
            );
        } else {
            assert_eq!(
                response,
                json!({"operationId":id,"action":OBJECT_VERIFY,"matches":mode=="match"})
            );
        }
        assert!(!response.to_string().contains(secret.as_str()));
        assert!(!response.to_string().contains("reports"));
    }
    assert!(!f.invoke(read).ok);
}
