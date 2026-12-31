//! A versioned disposable MinIO object with a dedicated version-only
//! reader. The runner owns all setup and verifies the object after each case.
use super::*;

#[tokio::test(flavor = "current_thread")]
#[ignore = "Isolated hosted Linux loopback TLS MinIO with a single version grant"]
async fn orchestration_native_storage_versioned_public_paths_are_atomic_and_single_use() {
    use std::env;
    assert!(env::var("GITHUB_ACTIONS").as_deref() == Ok("true"));
    assert!(env::var("RUNNER_OS").as_deref() == Ok("Linux"));
    assert!(env::var("TAOMNI_QA_OBJECT_PATHS").as_deref() == Ok("versioned-loopback"));
    let targets = catalog::for_endpoint(STORAGE).unwrap();
    let [t] = targets.as_slice() else {
        panic!("one isolated object required")
    };
    assert_eq!(t.host, "127.0.0.1");
    assert!(t.port > 1024);
    assert_eq!(t.scope(), Scope::ObjectPaths);
    let mut expected = row("minio");
    let actual = serde_json::to_value(t).unwrap();
    expected["port"] = actual["port"].clone();
    expected["host"] = json!("127.0.0.1");
    expected["principal"] = actual["principal"].clone();
    expected["serverMajor"] = json!(0);
    for key in ["verify", "rootSha256"] {
        expected["object"][key] = actual["object"][key].clone();
    }
    for key in ["versionId", "etag"] {
        expected["object"]["paths"][key] = actual["object"]["paths"][key].clone();
    }
    assert!(actual == expected);
    let mode = env::var("TAOMNI_QA_OBJECT_MODE").unwrap();
    let expect = match mode.as_str() {
        "historical" | "after" => "ready",
        "forbidden_version" => "permissions",
        "mismatch" | "wrong_tag" | "duplicates" | "array" | "extra" | "incomplete" => "failed",
        _ => panic!("unrecognized object path scenario"),
    };
    let secret = zeroize::Zeroizing::new(env::var("TAOMNI_QA_OBJECT_SECRET").unwrap());
    assert_eq!(secret.len(), 64);
    let f = Fixture::setup(actual, &secret);
    let call = |command| execute_storage(f.owner.clone(), "main", f.request(command));
    let main = f.owner.subscribe("main").unwrap();
    let listing = call(json!({"type":"list"})).await.unwrap();
    redacted(&listing);
    let request = json!({"type":"review","targetRef":t.digest(),"pathsOwner":main.subscription_id,"route":{"mode":"direct"}});
    let picked = call(request).await.unwrap();
    assert_eq!(picked["pathsOwner"], main.subscription_id);
    redacted(&picked);
    let decision = json!({"type":"start","confirmed":true,"review":picked["review"],"acknowledgePaths":consent(&picked)});
    let opening = call(decision.clone()).await.unwrap();
    let id = opening["operationId"].as_str().unwrap();
    assert!(opening["pathsTarget"] == t.digest());
    assert!(call(decision).await.is_err());
    tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            let h = call(json!({"type":"history"})).await.unwrap();
            redacted(&h);
            let record = &h["items"][0];
            assert_eq!(record["operationId"], id);
            if record["state"] == expect {
                break;
            }
            assert!(
                record["state"] == "reading",
                "unexpected verification state"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    let claim = json!({"action":OBJECT_PATHS,"operationId":id});
    assert!(
        !f.invoke(json!({"action":OBJECT_FIELDS,"operationId":id}))
            .ok
    );
    if expect == "ready" {
        let result = f.invoke(claim.clone()).result.unwrap();
        assert!(
            result
                == json!({"operationId":id,"action":OBJECT_PATHS,"fields":[
           {"name":"count","value":42},{"name":"ready","value":true}]})
        );
    }
    assert!(!f.invoke(claim).ok);
    let h = call(json!({"type":"history"})).await.unwrap();
    let state = if expect == "ready" {
        "consumed"
    } else {
        expect
    };
    assert_eq!(h["items"][0]["state"], state);
    for private in [
        "approved/",
        "release",
        "status",
        "metrics",
        "segments",
        "units",
        "versionId",
        "etag",
        "count",
    ] {
        assert!(!h["items"].to_string().contains(private));
    }
}
