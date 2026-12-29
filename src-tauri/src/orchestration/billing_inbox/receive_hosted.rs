use super::*;
use crate::orchestration::{service::OrchestrationClient, store::snapshot::Directory};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn cross_channels(c: &Case) {
    let dir = c.owner.data_dir().unwrap().join("billing-inbox");
    crate::orchestration::store::snapshot::Directory::create(&dir).unwrap();
    let path = dir.join(format!(
        "claude-code-{}-0000000000000001.jsonl",
        c.src["accountAlias"].as_str().unwrap()
    ));
    #[cfg(unix)]
    crate::orchestration::provider_private::write_private_file(&path, c.page().as_bytes()).unwrap();
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::write_private_atomic(
        &path,
        c.page().as_bytes(),
        false,
    )
    .unwrap();
    let view = c.step("review").unwrap();
    let file = |op: &str| {
        let mut action =
            json!({"type":op,"sourceRef":c.src["sourceRef"],"after":c.src["headSha256"]});
        if op == "apply" {
            action["review"] = view["review"].clone();
            action["confirmed"] = json!(true);
        }
        request(
            &c.owner,
            json!({"type":"inbox","generation":"generation-a","action":action}),
        )
    };
    assert!(file("apply").is_err());
    let other = file("review").unwrap();
    assert!(c.apply(&other, true).is_err());
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
}

fn deliver(c: &Case, frame: &Value, expected: i32) -> Value {
    let cli = std::env::var_os("TAOMNI_QA_CLI").expect("matching CLI");
    let proof = frame["handshake"]["leaseToken"].as_str().unwrap();
    let page = frame["statementDelivery"]["page"].as_str().unwrap();
    let mut process = Command::new(cli)
        .args(["orchestration", "billing-deliver", "--profile-dir"])
        .arg(c.owner.data_dir().unwrap())
        .args(["--delivery-stdin", "--json"])
        .env_remove("TAOMNI_PROFILE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    write!(process.stdin.take().unwrap(), "{proof}\n{page}").unwrap();
    let out = process.wait_with_output().unwrap();
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1);
    for hidden in [
        proof,
        "signatureHex",
        "generation-a",
        "verified-a",
        "receipt-b",
        c.id.as_str(),
        c.lease["challenge"].as_str().unwrap(),
    ] {
        assert!(!stdout.contains(hidden));
    }
    assert_eq!(out.status.code(), Some(expected));
    serde_json::from_str(&stdout).unwrap()
}

#[test]
#[ignore = "Hosted QA only, requires a matching CLI and the platform private listener"]
fn native_agent_signed_delivery_cli_rejects_replay_and_confirms_only_in_the_main_window() {
    let (mut c, client, root) = setup(false);
    let original = snapshot(&c.owner);
    let frame = c.frame();
    let received = json!({"ok":true,"status":"received","applied":false});
    assert_eq!(deliver(&c, &frame, 0), received);
    assert_eq!(deliver(&c, &frame, 3)["ok"], false);
    assert_eq!(snapshot(&c.owner), original);
    assert!(!root.join("billing-inbox").exists());
    cross_channels(&c);
    c.lease = c.call(json!({"type":"open","confirmed":true})).unwrap();
    assert_eq!(deliver(&c, &frame, 3)["ok"], false);
    assert_eq!(deliver(&c, &c.frame(), 0), received);
    c.owner.on_vault_locked(now_ms()).unwrap();
    c.owner.on_vault_unlocked();
    assert!(c.step("status").is_err());
    c.lease = c.call(json!({"type":"open","confirmed":true})).unwrap();
    assert_eq!(deliver(&c, &c.frame(), 0), received);
    let view = c.step("review").unwrap();
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
    assert_eq!(c.apply(&view, true).unwrap()["status"], "applied");
    assert_eq!(snapshot(&c.owner)["status"]["settledNano"], "70");
    client.stop_listener();
    drop(client);
    drop(c.owner);
    let owner = OrchestrationService::open_persistent(&root, "generation-a").unwrap();
    let list = request(
        &owner,
        json!({"type":"inbox","generation":"generation-a","action":{"type":"sources"}}),
    )
    .unwrap();
    assert_eq!(list["items"][0], view["next"]);
}

fn setup(automatic: bool) -> (Case, OrchestrationClient, std::path::PathBuf) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("profile");
    Directory::create(&root).unwrap();
    let f = Fixture::new();
    if automatic {
        super::pickup::allow_pickup();
    }
    let owner = Arc::new(OrchestrationService::open_persistent(&root, "generation-a").unwrap());
    let id = owner
        .with_store(|s| {
            let (id, epoch) = seed_session(s, &f, true, "session", true);
            s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
                .unwrap();
            Ok(id)
        })
        .unwrap();
    owner
        .billing_receiver
        .1
        .set(trust::TEST_ISSUERS.with(|v| v.borrow().clone().unwrap()))
        .unwrap();
    let client = OrchestrationClient::new(owner.clone());
    assert!(client.start_listener().unwrap());
    (Case::open(dir, owner, f, id), client, root)
}

#[test]
#[ignore = "Hosted QA only, requires the private listener, matching CLI and Node"]
fn native_agent_signed_pickup_verifies_the_issuer_and_paired_local_relay() {
    let (mut c, client, root) = setup(true);
    c.step("stop").unwrap();
    c.lease = c
        .call(json!({"type":"openIssuer","confirmed":true,"allowPickup":true}))
        .unwrap();
    let mut process = Command::new("node")
        .arg(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/billing-issuer.mjs"),
        )
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(c.page().as_bytes())
        .unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, b"pickup-and-delivery-received\n");
    let status = c.step("status").unwrap();
    assert_eq!(status["status"], "received");
    assert_eq!(
        status["pickup"],
        json!({"status":"issued","pageSha256":digest(&c.page())})
    );
    let view = c.step("review").unwrap();
    assert_eq!(snapshot(&c.owner)["billing_turn_statements"], 0);
    assert_eq!(c.apply(&view, true).unwrap()["status"], "applied");
    assert_eq!(snapshot(&c.owner)["status"]["settledNano"], "70");
    client.stop_listener();
}
