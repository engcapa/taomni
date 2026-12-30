//! The hosted disposable OpenSSH fixture alone may run these checks.
//! Neither secret material nor the reviewed body is written to markers.
use super::*;
use crate::orchestration::{cli_test::invoke_cli, listener::Listener};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

const BODY: &str = "Bulletin for QA <b>read only</b>\n公开说明一\n";

async fn after_review() {
    let gate = PathBuf::from(std::env::var_os("TAOMNI_QA_TEXT_GATE").unwrap());
    assert_eq!(gate, gate.canonicalize().unwrap());
    assert_eq!(
        gate.parent().unwrap(),
        std::env::temp_dir().canonicalize().unwrap()
    );
    assert!(
        gate.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("taomni-qa-text-")
    );
    let metadata = fs::symlink_metadata(&gate).unwrap();
    assert!(metadata.is_dir());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o700);
    let ack = gate.join("continue");
    assert!(!ack.exists());
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(gate.join("reviewed"))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        while !ack.is_file() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
}

fn no_output(raw: &str, secret: &str) {
    for hidden in [
        "公开说明",
        "Bulletin for QA",
        "release_reader",
        "127.0.0.1",
        "public.txt",
        "hostKeySha256",
        "fileSha256",
        "untrustedPublicText",
        secret,
    ] {
        assert!(!raw.contains(hidden));
    }
}

async fn wait_for(f: &Fixture, id: &str, state: &str, secret: &str) {
    tokio::time::timeout(Duration::from_secs(22), async {
        loop {
            let history = execute_remote(
                f.owner.clone(),
                "main",
                f.request(json!({"type":"history"})),
            )
            .await
            .unwrap();
            redacted(&history);
            no_output(&history.to_string(), secret);
            let item = &history["items"][0];
            assert_eq!(item["operationId"], id);
            if item["state"] == state {
                break;
            }
            assert!(
                matches!(
                    item["state"].as_str(),
                    Some("reading" | "checkingText" | "cancelling")
                ),
                "{item:?}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
}

fn pair_and_read(f: &Fixture, id: &str, hash: &Value, secret: &str) {
    let binary = std::env::var_os("TAOMNI_QA_CLI").unwrap();
    let socket = Listener::start(&f.owner).unwrap();
    let run = |args: &[&str]| invoke_cli(&binary, Some(f.temp.path()), args, Some(&f.lease.token));
    let (status, list, err) = run(&["session-list"]);
    assert_eq!(status, 0);
    assert_eq!(list["result"]["items"][0]["operationId"], id);
    no_output(&list.to_string(), secret);
    no_output(&err, secret);
    let args = ["sftp-read-text", "--operation-id", id];
    let (status, delivery, err) = run(&args);
    no_output(&err, secret);
    assert_eq!(status, 0);
    redacted(&delivery);
    assert_eq!(
        delivery["result"],
        json!({"action":SFTP_TEXT,"operationId":id,"bytes":BODY.len(),
        "sha256":hash,"untrustedPublicText":BODY})
    );
    let (status, replay, err) = run(&args);
    assert_ne!(status, 0);
    no_output(&replay.to_string(), secret);
    no_output(&err, secret);
    socket.stop();
    assert!(!f.temp.path().join("orchestration.discovery.json").exists());
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux only with isolated OpenSSH, the matching CLI and no user data"]
async fn orchestration_native_sftp_public_text_requires_two_reads_and_owner_consent() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let targets = catalog::for_endpoint(REMOTE).unwrap();
    let [target] = targets.as_slice() else {
        panic!("one text target required")
    };
    assert_eq!(target.scope(), Scope::SftpPublicText);
    assert_eq!(target.host, "127.0.0.1");
    assert!(target.port > 1024);
    assert_eq!(target.environment, "test");
    assert_eq!(target.principal, "release_reader");
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_SSH_PASSWORD").unwrap());
    assert_eq!(secret.len(), 64);
    let mode = std::env::var("TAOMNI_QA_TEXT_MODE").unwrap();
    let f = Fixture::setup(serde_json::to_value(target).unwrap(), &secret);
    let call = |cmd| execute_remote(f.owner.clone(), "main", f.request(cmd));
    let denied = |cmd| execute_remote(f.owner.clone(), "detached", f.request(cmd));
    let review = json!({"type":"review","targetRef":target.digest(),"route":{"mode":"direct"}});
    assert!(denied(review.clone()).await.is_err());
    let first = call(review.clone()).await.unwrap();
    redacted(&first);
    assert_eq!(first["target"], target.preview());
    assert_eq!(first["hostChanged"], false);
    assert!(
        call(json!({"type":"start","confirmed":true,"review":first["review"]}))
            .await
            .is_err()
    );
    assert_eq!(
        call(json!({"type":"history"})).await.unwrap()["items"],
        json!([])
    );
    let ticket = call(review).await.unwrap();
    let command = json!({"type":"start","confirmed":true,"review":ticket["review"],
        "acknowledgePublicText":{"confirmed":true,"targetRef":target.digest()}});
    let started = call(command.clone()).await.unwrap();
    assert_eq!(started["publicTextTarget"], target.digest());
    assert_eq!(started["review"], ticket["review"]);
    let id = started["operationId"].as_str().unwrap();
    assert!(call(command).await.is_err());
    let cancel = json!({"type":"cancel","operationId":id});
    let preview = json!({"type":"previewPublicText","operationId":id});
    let read = json!({"action":SFTP_TEXT,"operationId":id});
    let first_state = match mode.as_str() {
        "match" | "withdraw" | "withdraw-ready" | "change-second" | "permission-second"
        | "time-second" | "interrupt-second" => "awaitingText",
        "different" | "control" | "size" => "failed",
        "modified" => "revoked",
        "host" | "root-mode" | "file-mode" | "link" => "permissions",
        _ => panic!("invalid text scenario"),
    };
    wait_for(&f, id, first_state, &secret).await;
    assert!(!f.invoke(read.clone()).ok);
    assert!(denied(preview.clone()).await.is_err());
    if first_state != "awaitingText" {
        assert!(call(preview).await.is_err());
        return;
    }
    let old = call(preview.clone()).await.unwrap();
    let view = call(preview.clone()).await.unwrap();
    redacted(&view);
    assert_eq!(view["text"], BODY);
    assert_eq!(view["bytes"], BODY.len());
    assert_eq!(view["target"], target.preview());
    assert_eq!(view["sha256"], view["target"]["ssh"]["fileSha256"]);
    assert_ne!(old["view"], view["view"]);
    let grant = |v: &Value| {
        json!({"type":"authorizePublicText","operationId":id,"consent":{
        "view":v["view"],"targetRef":target.digest(),"bytes":v["bytes"],"sha256":v["sha256"],
        "confirmed":true,"authorizeRecheck":true}})
    };
    assert!(call(grant(&old)).await.is_err());
    assert!(denied(grant(&view)).await.is_err());
    if mode.ends_with("-second") {
        after_review().await;
    }
    let final_state = if mode == "withdraw" {
        assert_eq!(call(cancel).await.unwrap()["status"], "revoked");
        assert!(call(grant(&view)).await.is_err());
        "revoked"
    } else {
        let receipt = call(grant(&view)).await.unwrap();
        assert_eq!(receipt["status"], "checkingText");
        assert_eq!(receipt["view"], view["view"]);
        no_output(&receipt.to_string(), &secret);
        assert!(call(grant(&view)).await.is_err());
        match mode.as_str() {
            "match" | "withdraw-ready" => {
                wait_for(&f, id, "ready", &secret).await;
                assert!(!f.invoke(json!({"action":SFTP_RELEASE,"operationId":id})).ok);
                if mode == "match" {
                    pair_and_read(&f, id, &view["sha256"], &secret);
                    "consumed"
                } else {
                    assert_eq!(call(cancel).await.unwrap()["status"], "revoked");
                    "revoked"
                }
            }
            "change-second" => "failed",
            "time-second" => "revoked",
            "permission-second" => "permissions",
            "interrupt-second" => {
                tokio::time::sleep(Duration::from_millis(600)).await;
                assert_eq!(call(cancel).await.unwrap()["status"], "cancelling");
                "unconfirmed"
            }
            _ => unreachable!(),
        }
    };
    wait_for(&f, id, final_state, &secret).await;
    assert!(call(preview).await.is_err());
    assert!(!f.invoke(read).ok);
}
