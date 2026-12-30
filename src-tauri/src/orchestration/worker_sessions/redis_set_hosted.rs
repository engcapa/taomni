//! Hosted-only TLS Redis and companion CLI. The separate setup account,
//! accessible only to the fixture, can alter a synthetic loopback key.
use super::super::redis_set_flows::{decision, selected};
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

async fn launch(f: &Fixture) -> String {
    let call = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = call(json!({"type":"list"})).await.unwrap();
    let target = &list["targets"][0];
    let owner = f.owner.subscribe("main").unwrap().subscription_id;
    let review = call(json!({
        "type":"review","route":{"mode":"direct"},"setOwner":owner,"targetRef":target["targetRef"]
    }))
    .await
    .unwrap();
    assert_eq!(review["target"], *target);
    assert_eq!(review["setOwner"], owner);
    assert!(review.get("hashOwner").is_none());
    redacted(&review);
    let begin = json!({"type":"start","review":review["review"],"confirmed":true,"acknowledgePublicSet":decision(&review)});
    let receipt = call(begin.clone()).await.unwrap();
    assert_eq!(receipt["publicSetTarget"], target["targetRef"]);
    assert!(receipt.get("publicHashTarget").is_none());
    assert!(call(begin).await.is_err());
    receipt["operationId"].as_str().unwrap().to_owned()
}

fn request_change() {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
    };
    let path = std::env::var_os("TAOMNI_QA_SET_CHANGE").unwrap();
    let mut signal = UnixStream::connect(path).unwrap();
    signal
        .set_read_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    signal
        .set_write_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    signal.write_all(b"change").unwrap();
    let mut ack = [0; 2];
    signal.read_exact(&mut ack).unwrap();
    assert_eq!(&ack, b"ok");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux with isolated Redis 7 TLS, fixture-owned WATCH races and a matching companion CLI"]
async fn orchestration_native_redis_set_members_requires_a_live_set_unchanged_watch_and_one_bound_cli_claim()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let case = std::env::var("TAOMNI_QA_SET_CASE").unwrap();
    let outcome = match case.as_str() {
        "valid" | "no_match" => "ready",
        "denied" | "broader_acl" | "sibling_acl" => "permissions",
        "missing" | "wrong_type" | "changed" | "aba" | "removed" => "failed",
        _ => panic!("unexpected public set fixture"),
    };
    let configured = catalog::configured().unwrap();
    assert_eq!(configured.len(), 1);
    let actual = serde_json::to_value(&configured[0]).unwrap();
    let mut expected = selected();
    let port = std::env::var("TAOMNI_QA_REDIS_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    expected["port"] = json!(port);
    match case.as_str() {
        "denied" => expected["redis"]["keys"] = json!(["public_set:other"]),
        "broader_acl" => expected["principal"] = json!("broad_set_reader"),
        "sibling_acl" => expected["principal"] = json!("sibling_set_reader"),
        _ => {}
    }
    for field in ["runId", "serverVersion", "rootSha256"] {
        expected["redis"][field] = actual["redis"][field].clone();
    }
    assert_eq!(actual, expected);
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_REDIS_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    let f = Fixture::setup(expected, &password);
    if matches!(case.as_str(), "changed" | "aba" | "removed") {
        let op = f.operation();
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            redis::set_conflict(&op.approval, request_change),
        )
        .await
        .unwrap();
        assert_eq!(result, Err(Failure::Failed));
        assert!(op.data.lock().unwrap().is_none());
        assert!(
            !f.invoke(json!({"action":REDIS_SET_MEMBERS,"operationId":op.id}))
                .ok
        );
        op.finish("failed");
        assert_eq!(f.history()[0]["state"], "failed");
        return;
    }
    let id = launch(&f).await;
    wait(&f, &id, outcome).await;
    let read = json!({"action":REDIS_SET_MEMBERS,"operationId":id});
    for forbidden in [
        "public_set:",
        "standard",
        "express",
        "pickup",
        "set_reader",
        "not_reviewed",
        password.as_str(),
    ] {
        assert!(!f.history().to_string().contains(forbidden));
    }
    if outcome != "ready" {
        assert!(!f.invoke(read).ok);
        assert_eq!(f.history()[0]["state"], outcome);
        return;
    }
    let listener = Listener::start(&f.owner).unwrap();
    let cli = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    let run = |cmd: &str, id: &str| {
        invoke_cli(
            &cli,
            Some(f.temp.path()),
            &[cmd, "--operation-id", id],
            Some(&f.lease.token),
        )
    };
    let (status, body, _) = run("session-get", &id);
    assert_eq!(status, 0);
    assert_eq!(body["result"]["state"], "ready");
    assert_eq!(body["result"]["action"], REDIS_SET_MEMBERS);
    assert!(body["result"].get("key").is_none());
    assert!(body["result"].get("members").is_none());
    for earlier in [
        "redis-flag",
        "redis-list-keys",
        "redis-counters",
        "redis-hash-flags",
    ] {
        assert_ne!(run(earlier, &id).0, 0);
    }
    let (status, body, errors) = run("redis-set-members", &id);
    assert_eq!(status, 0);
    let present = case == "valid";
    assert_eq!(
        body["result"],
        json!({"action":REDIS_SET_MEMBERS,"operationId":id,"key":"public_set:shipping",
        "members":[{"member":"standard","present":present},{"member":"express","present":false},{"member":"pickup","present":present}]})
    );
    redacted(&body);
    for forbidden in ["not_reviewed", "set_reader", password.as_str()] {
        assert!(!body.to_string().contains(forbidden) && !errors.contains(forbidden));
    }
    assert_ne!(run("redis-set-members", &id).0, 0);
    wait(&f, &id, "consumed").await;
    let another = launch(&f).await;
    wait(&f, &another, "ready").await;
    if present {
        assert_eq!(
            f.command(json!({"type":"cancel","operationId":another}))
                .unwrap()["status"],
            "revoked"
        );
    } else {
        f.owner.on_vault_locked(now_ms()).unwrap();
    }
    assert_ne!(run("redis-set-members", &another).0, 0);
    listener.stop();
}
