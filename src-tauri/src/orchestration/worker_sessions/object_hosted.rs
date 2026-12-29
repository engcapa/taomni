//! Hosted disposable loopback TLS service only. The account policy is
//! restricted to one synthetic object and a separate list-only prefix.
use super::*;

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only with the matching TLS MinIO container"]
async fn orchestration_native_storage_object_size_verification_and_denial() {
    exercise(false).await;
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux with a disposable single-key MinIO account over TLS"]
async fn orchestration_native_ordered_json_fields_bind_the_verified_object_and_direct_claim() {
    exercise(true).await;
}

async fn exercise(fields: bool) {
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
    assert_eq!(mode.starts_with("fields"), fields);
    assert_eq!(target.scope() == Scope::ObjectFields, fields);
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
        "size" | "match" | "mismatch" | "list" | "list-limited" => "ready",
        "forbidden" | "list-forbidden" | "fields-denied" => "permissions",
        "fields" => "ready",
        "fields-changed" | "fields-missing" | "fields-duplicate" => "failed",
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
        if fields {
            assert_eq!(
                response,
                json!({"operationId":id,"action":OBJECT_FIELDS,
                "fields":[{"name":"available_units","value":-2407},{"name":"ready","value":true}]})
            );
        } else if mode == "size" {
            assert_eq!(
                response,
                json!({"operationId":id,"action":OBJECT_SIZE,"bytes":4})
            );
        } else if mode.starts_with("list") {
            let limited = mode == "list-limited";
            let count = if limited { 9 } else { 11 };
            let items = (0..count)
                .map(|n| json!({"name":format!("daily/report-{n:02}.txt"),"bytes":n+1}))
                .collect::<Vec<_>>();
            assert_eq!(
                response,
                json!({"operationId":id,"action":OBJECT_LIST,"items":items,"hasMore":limited,"pages":2})
            );
            let history = call(json!({"type":"history"})).await.unwrap();
            assert_eq!(history["items"][0]["state"], "consumed");
            assert!(!history.to_string().contains("daily/"));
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
    if fields {
        let history = call(json!({"type":"history"})).await.unwrap();
        let final_state = if expected == "ready" {
            "consumed"
        } else {
            expected
        };
        assert_eq!(history["items"][0]["state"], final_state);
        redacted(&history);
        for marker in [
            "approved/",
            "available_units",
            "unrelated",
            "not_disclosed",
            "-2407",
            "sha256",
        ] {
            assert!(!history.to_string().contains(marker));
        }
        assert!(
            !f.invoke(json!({"action":OBJECT_VERIFY,"operationId":id}))
                .ok
        );
    }
}
