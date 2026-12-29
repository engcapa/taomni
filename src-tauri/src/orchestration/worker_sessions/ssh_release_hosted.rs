//! Hosted Linux only. A new isolated OpenSSH instance serves one published
//! file. Exercise the real main-window request and the original lease.
use super::*;

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux OpenSSH public release fixture on loopback"]
async fn orchestration_native_sftp_public_release_uses_one_verified_snapshot() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let targets = catalog::for_endpoint(REMOTE).unwrap();
    let [target] = targets.as_slice() else {
        panic!("one release required")
    };
    assert_eq!(target.scope(), Scope::SftpRelease);
    assert_eq!(target.host, "127.0.0.1");
    assert!(target.port > 1024);
    assert_eq!(target.environment, "test");
    assert_eq!(target.principal, "release_reader");
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_SSH_PASSWORD").unwrap());
    assert_eq!(secret.len(), 64);
    let mode = std::env::var("TAOMNI_QA_PUBLIC_MODE").unwrap();
    let f = Fixture::setup(serde_json::to_value(target).unwrap(), &secret);
    let call = |cmd| execute_remote(f.owner.clone(), "main", f.request(cmd));
    let review = json!({"type":"review","targetRef":target.digest(),"route":{"mode":"direct"}});
    assert!(
        execute_remote(f.owner.clone(), "detached", f.request(review.clone()))
            .await
            .is_err()
    );
    let preview = call(review.clone()).await.unwrap();
    redacted(&preview);
    assert_eq!(preview["target"], target.preview());
    assert_eq!(preview["hostChanged"], false);
    let unapproved = json!({"type":"start","confirmed":true,"review":preview["review"]});
    assert!(call(unapproved).await.is_err());
    assert_eq!(
        call(json!({"type":"history"})).await.unwrap()["items"],
        json!([])
    );
    let approval = call(review).await.unwrap();
    let command = json!({"type":"start","confirmed":true,"review":approval["review"],
        "acknowledgePublicRelease":{"confirmed":true,"targetRef":target.digest()}});
    let started = call(command.clone()).await.unwrap();
    assert_eq!(started["publicReleaseTarget"], target.digest());
    assert_eq!(started["review"], approval["review"]);
    let id = started["operationId"].as_str().unwrap();
    assert!(call(command).await.is_err());
    let cancel = json!({"type":"cancel","operationId":id});
    let expected = match mode.as_str() {
        "match" | "withdraw" => "ready",
        "different" | "extra" | "size" => "failed",
        "modified" => "revoked",
        "host" | "file-mode" | "root-mode" | "link" => "permissions",
        "interrupt" => {
            tokio::time::sleep(Duration::from_millis(350)).await;
            let reply = call(cancel.clone()).await.unwrap();
            assert_eq!(reply["status"], "cancelling");
            "unconfirmed"
        }
        _ => panic!("invalid hosted scenario"),
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let history = call(json!({"type":"history"})).await.unwrap();
            redacted(&history);
            let item = &history["items"][0];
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
    let request = json!({"action":SFTP_RELEASE,"operationId":id});
    assert!(!f.invoke(json!({"action":SFTP_VERIFY,"operationId":id})).ok);
    let final_state = match mode.as_str() {
        "match" => {
            let reply = f.invoke(request.clone()).result.unwrap();
            redacted(&reply);
            assert_eq!(
                reply,
                json!({"action":SFTP_RELEASE,"operationId":id,
                "version":"2.14.7","channel":"stable","status":"ready"})
            );
            "consumed"
        }
        "withdraw" => {
            assert_eq!(call(cancel).await.unwrap()["status"], "revoked");
            "revoked"
        }
        _ => expected,
    };
    assert!(!f.invoke(request).ok);
    let history = call(json!({"type":"history"})).await.unwrap();
    redacted(&history);
    assert_eq!(history["items"][0]["state"], final_state);
    for raw in [
        secret.as_str(),
        "2.14.7",
        "release.txt",
        "release_reader",
        "127.0.0.1",
        "publicRelease",
        "hostKeySha256",
    ] {
        assert!(!history.to_string().contains(raw));
    }
}
