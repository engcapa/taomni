//! Hosted Linux only. The helper provisions and verifies a disposable TLS
//! Redis, the account passed to this test cannot seed or change the fixture.
use super::super::redis_score_flows::{decision, selected};
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};

async fn launch(f: &Fixture) -> (String, String) {
    let call = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = call(json!({"type":"list"})).await.unwrap();
    let target = &list["targets"][0];
    let owner = f.owner.subscribe("main").unwrap().subscription_id;
    let preview=call(json!({"type":"review","route":{"mode":"direct"},"targetRef":target["targetRef"],"scoreOwner":owner})).await.unwrap();
    redacted(&preview);
    assert_eq!(&preview["target"], target);
    assert_eq!(preview["scoreOwner"], owner);
    assert!(preview.get("setOwner").is_none());
    let start = json!({"type":"start","review":preview["review"],"confirmed":true,"acknowledgePublicScores":decision(&preview)});
    let receipt = call(start.clone()).await.unwrap();
    assert_eq!(receipt["publicScoresTarget"], target["targetRef"]);
    assert!(receipt.get("publicSetTarget").is_none());
    assert!(call(start).await.is_err());
    (receipt["operationId"].as_str().unwrap().to_owned(), owner)
}

fn configured(case: &str) -> Value {
    let targets = catalog::configured().unwrap();
    assert_eq!(targets.len(), 1);
    let actual = serde_json::to_value(&targets[0]).unwrap();
    let mut expected = selected();
    let port = std::env::var("TAOMNI_QA_REDIS_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    expected["port"] = json!(port);
    match case {
        "denied" => expected["redis"]["keys"] = json!(["public_scores:other"]),
        "broader_acl" => expected["principal"] = json!("broad_score_reader"),
        "sibling_acl" => expected["principal"] = json!("sibling_score_reader"),
        "one" => expected["redis"]["publicScores"]["members"]
            .as_array_mut()
            .unwrap()
            .truncate(1),
        "eight" => expected["redis"]["publicScores"]["members"]
            .as_array_mut()
            .unwrap()
            .extend([
                json!({"name":"seat","alias":"oak"}),
                json!({"name":"desk","alias":"birch"}),
                json!({"name":"chair","alias":"ash"}),
                json!({"name":"board","alias":"maple"}),
                json!({"name":"shelf","alias":"pine"}),
            ]),
        _ => {}
    }
    for key in ["runId", "rootSha256", "serverVersion"] {
        expected["redis"][key] = actual["redis"][key].clone();
    }
    assert_eq!(actual, expected);
    expected
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux, dedicated loopback Redis 7 TLS accounts, matching broker and companion CLI only"]
async fn orchestration_native_redis_scores_one_exact_read_and_one_original_alias_claim() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let case = std::env::var("TAOMNI_QA_SCORE_CASE").unwrap();
    let outcome = match case.as_str() {
        "one" | "valid" | "eight" => "ready",
        "denied" | "broader_acl" | "sibling_acl" => "permissions",
        "missing" | "partial" | "wrong_type" | "fractional" | "overflow" | "underflow" => "failed",
        _ => panic!("unknown isolated scenario"),
    };
    let row = configured(&case);
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_REDIS_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    let f = Fixture::setup(row.clone(), &password);
    let (id, _) = launch(&f).await;
    wait(&f, &id, outcome).await;
    let check = |text: &str| {
        for name in [
            "linux_fast",
            "mac_stable",
            "win_preview",
            "public_scores:",
            "score_reader",
            "publicScoresTarget",
            "not_selected",
            password.as_str(),
        ] {
            assert!(!text.contains(name));
        }
    };
    check(&f.history().to_string());
    if outcome != "ready" {
        assert!(
            !f.invoke(json!({"action":REDIS_PUBLIC_SCORES,"operationId":id}))
                .ok
        );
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
    let (status, body, errors) = run("session-get", &id);
    assert_eq!(status, 0);
    assert_eq!(body["result"]["state"], "ready");
    assert_eq!(body["result"]["action"], REDIS_PUBLIC_SCORES);
    assert!(body["result"].get("scores").is_none());
    check(&body.to_string());
    check(&errors);
    for old in [
        "redis-set-members",
        "redis-hash-flags",
        "redis-counters",
        "redis-flag",
        "redis-list-keys",
    ] {
        assert_ne!(run(old, &id).0, 0);
    }
    let (status, body, errors) = run("redis-public-scores", &id);
    assert_eq!(status, 0);
    redacted(&body);
    check(&body.to_string());
    check(&errors);
    let scores = row["redis"]["publicScores"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .zip([i32::MIN, 0, i32::MAX, -1, 2, -3, 4, 5])
        .map(|(member, score)| json!({"alias":member["alias"],"score":score}))
        .collect::<Vec<_>>();
    assert_eq!(
        body["result"],
        json!({"action":REDIS_PUBLIC_SCORES,"operationId":id,"scores":scores})
    );
    assert_ne!(run("redis-public-scores", &id).0, 0);
    wait(&f, &id, "consumed").await;
    let (other, owner) = launch(&f).await;
    wait(&f, &other, "ready").await;
    match case.as_str() {
        "one" => assert_eq!(
            f.command(json!({"type":"cancel","operationId":other}))
                .unwrap()["status"],
            "revoked"
        ),
        "valid" => {
            let replacement = f.owner.subscribe("main").unwrap();
            assert_ne!(replacement.subscription_id, owner);
            assert!(f.owner.unsubscribe_window(&owner, "main"));
        }
        _ => {
            f.owner.on_vault_locked(now_ms()).unwrap();
        }
    }
    assert_ne!(run("redis-public-scores", &other).0, 0);
    listener.stop();
}
