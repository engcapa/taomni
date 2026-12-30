//! Hosted serial loopback-only Redis. A second account can mutate only
//! disposable data in the Python fixture. It is never passed to a Worker.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

async fn launch(f: &Fixture) -> String {
    let call = |command| execute(f.owner.clone(), "main", f.request(command));
    let list = call(json!({"type":"list"})).await.unwrap();
    let target = &list["targets"][0];
    let reference = &target["targetRef"];
    let subscriber = f.owner.subscribe("main").unwrap().subscription_id;
    let ticket = call(json!({"type":"review","targetRef":reference,"hashOwner":subscriber,"route":{"mode":"direct"}}))
        .await
        .unwrap();
    assert_eq!(ticket["target"], *target);
    assert_eq!(ticket["hashOwner"], subscriber);
    redacted(&ticket);
    let begin = json!({"type":"start","review":ticket["review"],"confirmed":true,
        "acknowledgePublicHash":{"confirmed":true,"targetRef":reference,"hashOwner":subscriber,
            "key":target["redis"]["keys"][0],"fields":target["redis"]["publicHash"]["fields"]}});
    let result = call(begin.clone()).await.unwrap();
    assert_eq!(result["publicHashTarget"], *reference);
    assert!(call(begin).await.is_err());
    result["operationId"].as_str().unwrap().to_string()
}

fn notify_fixture() {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
    };
    let path = std::env::var_os("TAOMNI_QA_HASH_CHANGE").unwrap();
    let mut signal = UnixStream::connect(path).unwrap();
    signal
        .set_read_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    signal
        .set_write_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    signal.write_all(b"change").unwrap();
    let mut confirm = [0u8; 2];
    signal.read_exact(&mut confirm).unwrap();
    assert_eq!(&confirm, b"ok");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only with disposable Redis 7 TLS, exact credentials, independent writer and matching CLI"]
async fn orchestration_native_redis_hash_flags_bound_fields_and_watch_are_required_for_one_claim() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let case = std::env::var("TAOMNI_QA_HASH_CASE").unwrap();
    let outcome = match case.as_str() {
        "valid" => "ready",
        "denied" | "broader_acl" => "permissions",
        "missing" | "empty" | "oversized" | "trailing" | "untyped" | "wrong_type" | "changed" => {
            "failed"
        }
        _ => panic!("unexpected public hash fixture"),
    };
    let configured = catalog::configured().unwrap();
    assert_eq!(configured.len(), 1);
    let actual = serde_json::to_value(&configured[0]).unwrap();
    let mut target = super::super::redis_hash_flows::selected();
    let port = std::env::var("TAOMNI_QA_REDIS_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    target["port"] = json!(port);
    if case == "denied" {
        target["redis"]["keys"] = json!(["public_flags:other"]);
    }
    if case == "broader_acl" {
        target["principal"] = json!("broad_hash_reader");
    }
    for field in ["runId", "serverVersion", "rootSha256"] {
        target["redis"][field] = actual["redis"][field].clone();
    }
    assert_eq!(actual, target);
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_REDIS_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    let f = Fixture::setup(target, &password);
    if case == "changed" {
        // A dedicated test caller uses the exact production TLS exchange
        // and pauses only the pre-MULTI authority check for a real change.
        let op = f.operation();
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            redis::conflict(&op.approval, notify_fixture),
        )
        .await
        .unwrap();
        assert_eq!(result, Err(Failure::Failed));
        assert!(op.data.lock().unwrap().is_none());
        assert!(
            !f.invoke(json!({"action":REDIS_HASH_FLAGS,"operationId":op.id}))
                .ok
        );
        op.finish("failed");
        assert_eq!(f.history()[0]["state"], "failed");
        return;
    }
    let id = launch(&f).await;
    wait(&f, &id, outcome).await;
    let command = json!({"action":REDIS_HASH_FLAGS,"operationId":id});
    for forbidden in [
        "public_flags:",
        "preview",
        "new_cart",
        "hash_reader",
        password.as_str(),
    ] {
        assert!(!f.history().to_string().contains(forbidden));
    }
    if case != "valid" {
        assert!(!f.invoke(command).ok);
        assert_eq!(f.history()[0]["state"], outcome);
        return;
    }
    let listener = Listener::start(&f.owner).unwrap();
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    let run = |name: &str, id: &str| {
        invoke_cli(
            &cli,
            Some(f.temp.path()),
            &[name, "--operation-id", id],
            Some(&f.lease.token),
        )
    };
    let (status, body, _) = run("session-get", &id);
    assert_eq!(status, 0);
    assert_eq!(body["result"]["action"], REDIS_HASH_FLAGS);
    assert_eq!(body["result"]["state"], "ready");
    assert!(body["result"].get("key").is_none());
    for previous in ["redis-flag", "redis-counters", "redis-list-keys"] {
        assert_ne!(run(previous, &id).0, 0);
    }
    let (status, body, errors) = run("redis-hash-flags", &id);
    assert_eq!(status, 0);
    assert_eq!(
        body["result"],
        json!({"action":REDIS_HASH_FLAGS,"operationId":id,"key":"public_flags:checkout",
        "flags":[{"field":"preview","value":true},{"field":"new_cart","value":false}]})
    );
    redacted(&body);
    for forbidden in ["not_reviewed", "hash_reader", password.as_str()] {
        assert!(!body.to_string().contains(forbidden) && !errors.contains(forbidden));
    }
    assert_ne!(run("redis-hash-flags", &id).0, 0);
    wait(&f, &id, "consumed").await;
    let again = launch(&f).await;
    wait(&f, &again, "ready").await;
    assert_eq!(
        f.command(json!({"type":"cancel","operationId":again}))
            .unwrap()["status"],
        "revoked"
    );
    assert_ne!(run("redis-hash-flags", &again).0, 0);
    listener.stop();
}
