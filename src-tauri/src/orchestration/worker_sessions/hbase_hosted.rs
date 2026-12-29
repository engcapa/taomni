//! The loopback HTTPS fixture exercises the installed transport, not
//! Kerberos, the region server or the HBase ACL implementation.
use super::*;

async fn wait_for(mut finished: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(8), async {
        while !finished() {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("HBase HTTPS transfer did not reach its expected state");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux disposable authority, TLS reader protocol and cancellation witness"]
async fn orchestration_native_hbase_https_checks_identity_framing_and_cancellation() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let requested = std::path::PathBuf::from(std::env::var_os("TAOMNI_QA_HBASE_READY").unwrap());
    assert!(requested.is_absolute() && !requested.exists());
    let token = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_HBASE_TOKEN").unwrap());
    assert_eq!(token.len(), 64);
    let catalog = catalog::configured().unwrap();
    assert_eq!(catalog.len(), 1);
    let target = &catalog[0];
    assert_eq!(target.host, "127.0.0.1");
    assert_eq!(target.scope(), Scope::HbaseFlag);
    assert!(target.port > 1024);
    assert!(target.hbase.as_ref().unwrap().root_sha256.is_some());
    let target = serde_json::to_value(target).unwrap();
    let f = Fixture::setup(target, &token);
    let take = |id: &str| json!({"action":HBASE_GET,"operationId":id});
    for expected in [
        "permissions",
        "failed",
        "failed",
        "failed",
        "failed",
        "failed",
    ] {
        let id = start(&f).await;
        wait(&f, &id, expected).await;
        assert!(!f.invoke(take(&id)).ok);
    }
    for value in [true, false] {
        let id = start(&f).await;
        wait(&f, &id, "ready").await;
        let result = f.invoke(take(&id)).result.unwrap();
        assert_eq!(
            result,
            json!({"operationId":id,"action":HBASE_GET,"value":value})
        );
        assert!(!f.invoke(take(&id)).ok);
        wait(&f, &id, "consumed").await;
    }
    let id = start(&f).await;
    wait_for(|| requested.is_file()).await;
    let cancel = execute(
        f.owner.clone(),
        "main",
        f.request(json!({"type":"cancel","operationId":id})),
    )
    .await
    .unwrap();
    assert_eq!(cancel["status"], "cancelling");
    wait_for(|| f.history()[0]["state"] == "unconfirmed").await;
    assert!(!f.invoke(take(&id)).ok);
    let locked = start(&f).await;
    wait(&f, &locked, "ready").await;
    let history = f.history().to_string();
    assert!(
        !history.contains(token.as_str())
            && !history.contains("rollout")
            && !history.contains("builds")
    );
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(!f.invoke(take(&locked)).ok);
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux loopback, valid CA and name but unexpected leaf identity"]
async fn orchestration_native_hbase_leaf_mismatch_exposes_no_http_request() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let catalog = catalog::configured().unwrap();
    assert_eq!(catalog.len(), 1);
    let target = &catalog[0];
    assert_eq!(target.host, "127.0.0.1");
    assert_eq!(target.scope(), Scope::HbaseFlag);
    assert!(target.port > 1024);
    let f = Fixture::setup(serde_json::to_value(target).unwrap(), &"q".repeat(64));
    let id = start(&f).await;
    wait(&f, &id, "permissions").await;
    assert!(!f.invoke(json!({"action":HBASE_GET,"operationId":id})).ok);
}
