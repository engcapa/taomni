//! Hosted only. A disposable, pinned OpenSSH account has no shell and
//! may reach only the matching isolated public readiness fixture.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

fn request(action: Value) -> Value {
    json!({"type":"tunnel","action":action})
}

async fn wait(f: &Fixture, id: &str, want: &str) {
    tokio::time::timeout(Duration::from_secs(42), async {
        loop {
            let history = execute_remote(
                f.owner.clone(),
                "main",
                f.request(json!({"type":"history"})),
            )
            .await
            .unwrap();
            redacted(&history);
            let item = &history["items"][0];
            assert_eq!(item["operationId"], id);
            assert_eq!(item["dispatchId"], f.dispatch());
            let recorded: String = f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT action FROM worker_session_receipts WHERE operation_id=?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(recorded, TUNNEL_HEALTH);
            if item["state"] == want {
                break;
            }
            assert!(
                matches!(item["state"].as_str(), Some("reading" | "cancelling")),
                "{item:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
}

fn deliver(f: &Fixture, id: &str, ready: bool, secret: &str) {
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    let sock = Listener::start(&f.owner).unwrap();
    let run = |args: &[&str]| invoke_cli(&binary, Some(f.temp.path()), args, Some(&f.lease.token));
    let args = ["tunnel-health", "--operation-id", id];
    let (status, list, errors) = run(&["session-list"]);
    assert_eq!(status, 0);
    assert_eq!(list["result"]["items"][0]["operationId"], id);
    let (status, value, error) = run(&args);
    assert_eq!(status, 0);
    redacted(&value);
    assert_eq!(
        value["result"],
        json!({"operationId":id,"action":TUNNEL_HEALTH,"ready":ready})
    );
    let (status, replay, err) = run(&args);
    assert_ne!(status, 0);
    let raw = format!("{value}{errors}{error}{err}{list}{replay}");
    for phrase in [
        secret,
        "taomni_preview",
        "hostKeySha256",
        "\"port\":",
        ":48117",
        "\"targetRef\":",
        "\"bindAddr\":",
        "127.0.0.1",
        "/ready",
        "Content-Type",
    ] {
        assert!(!raw.contains(phrase));
    }
    sock.stop();
    assert!(!f.temp.path().join("orchestration.discovery.json").exists());
}

async fn received() {
    let gate = PathBuf::from(std::env::var_os("TAOMNI_QA_READY_GATE").unwrap());
    assert_eq!(gate, gate.canonicalize().unwrap());
    assert_eq!(
        gate.parent().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    assert!(
        gate.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("taomni-qa-ready-")
    );
    let meta = fs::symlink_metadata(&gate).unwrap();
    assert!(meta.is_dir());
    assert_eq!(meta.permissions().mode() & 0o777, 0o700);
    tokio::time::timeout(Duration::from_secs(16), async {
        while !gate.join("received").is_file() {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Requires isolated hosted Linux, disposable OpenSSH, the paired CLI and no user data"]
async fn orchestration_native_tunnel_releases_one_public_readiness_value() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let mode = std::env::var("TAOMNI_QA_HEALTH_MODE").unwrap();
    let targets = catalog::for_endpoint(REMOTE).unwrap();
    let [target] = targets.as_slice() else {
        panic!("one readiness fixture required")
    };
    assert_eq!(target.scope(), Scope::TunnelHealth);
    assert_eq!(target.host, "127.0.0.1");
    assert!(target.port > 1024);
    assert_eq!(target.environment, "test");
    assert_eq!(target.principal, "taomni_preview");
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_SSH_PASSWORD").unwrap());
    assert_eq!(secret.len(), 64);
    let f = Fixture::setup(serde_json::to_value(target).unwrap(), &secret);
    let subscriber = f.owner.subscribe("main").unwrap().subscription_id;
    let call = |cmd| execute_remote(f.owner.clone(), "main", f.request(request(cmd)));
    let review = json!({"type":"tunnel.review","subscriber":subscriber,
        "targetRef":target.digest(),"route":{"mode":"direct"}});
    assert!(
        execute_remote(
            f.owner.clone(),
            "detached",
            f.request(request(review.clone()))
        )
        .await
        .is_err()
    );
    let view = call(review).await.unwrap();
    assert_eq!(view["target"], target.preview());
    assert_eq!(view["hostChanged"], false);
    let start = json!({"type":"tunnel.start","subscriber":subscriber,"service":view["target"]["ssh"]["health"],
        "review":view["review"],"hostChanged":false,"confirmed":true,"bindAddr":"127.0.0.1","targetRef":target.digest()});
    let opened = call(start.clone()).await.unwrap();
    assert_eq!(opened["status"], "started");
    assert!(call(start).await.is_err());
    let id = opened["operationId"].as_str().unwrap();
    let result = json!({"action":TUNNEL_HEALTH,"operationId":id});
    assert!(!f.invoke(result.clone()).ok);
    if mode == "host" {
        wait(&f, id, "permissions").await;
        assert!(!f.invoke(result).ok);
        return;
    }
    let list = json!({"type":"tunnel.list","subscriber":subscriber});
    let port = tokio::time::timeout(Duration::from_secs(18), async {
        loop {
            let view = call(list.clone()).await.unwrap();
            let active = &view["items"][0];
            assert_eq!(active["operationId"], id);
            assert_eq!(active["bindAddr"], "127.0.0.1");
            if active["state"] == "listening" {
                break u16::try_from(active["port"].as_u64().unwrap()).unwrap();
            }
            assert_eq!(active["state"], "starting");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert_ne!(port, 0);
    let stop = json!({"type":"tunnel.stop","subscriber":subscriber,"operationId":id});
    if !matches!(mode.as_str(), "stop" | "expire") {
        let read =
            json!({"type":"tunnel.read","subscriber":subscriber,"operationId":id,"port":port});
        assert_eq!(call(read.clone()).await.unwrap()["status"], "requested");
        assert!(call(read).await.is_err());
    }
    let expected = match mode.as_str() {
        "ready" | "waiting" => "ready",
        "redirect" | "surplus" => "unconfirmed",
        "expire" => "expired",
        "stop" | "slow" => {
            if mode == "slow" {
                received().await;
            }
            assert_eq!(call(stop).await.unwrap()["status"], "cancelling");
            if mode == "slow" {
                "unconfirmed"
            } else {
                "cancelled"
            }
        }
        _ => panic!("unexpected mode"),
    };
    wait(&f, id, expected).await;
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err()
    );
    if expected == "ready" {
        deliver(&f, id, mode == "ready", &secret);
        wait(&f, id, "consumed").await;
    }
    assert!(!f.invoke(result).ok);
}
