use super::*;
use crate::orchestration::domain_download::{Download, Monitor, Step, transfer};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, sync::atomic::AtomicBool};

#[path = "hosted.rs"]
mod hosted;

fn request(action: Value) -> Request {
    serde_json::from_value(json!({"generation":"g","action":action})).unwrap()
}

fn first() -> &'static Model {
    &catalog::models().unwrap()[0]
}

fn ask_remove() -> Request {
    request(json!({"type":"prepare","modelId":first().id,"operation":"remove"}))
}

fn decide(review: &Value, confirmed: bool) -> Request {
    request(
        json!({"type":"decide","modelId":review["model"]["id"],"operation":review["operation"],
        "reviewId":review["reviewId"],"confirmed":confirmed}),
    )
}

fn profile(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    tmp.path().canonicalize().unwrap().join("profile")
}

fn fixture() -> (tempfile::TempDir, Arc<Owner>, Folder) {
    let tmp = tempfile::tempdir().unwrap();
    // Use the production directory constructor. The outer scratch directory
    // may allow group writes under an inherited developer or runner umask.
    crate::orchestration::store::snapshot::Directory::create(&profile(&tmp)).unwrap();
    let owner = Arc::new(Owner::open_persistent(&profile(&tmp), "g").unwrap());
    let folder = Folder::open(&profile(&tmp), true).unwrap().unwrap();
    (tmp, owner, folder)
}

fn write(path: &std::path::Path, data: &[u8]) {
    let mut open = fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    open.open(path).unwrap().write_all(data).unwrap();
}

#[test]
fn r356_models_pin_the_complete_release_and_never_accept_an_input_locator() {
    let rows = catalog::models().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter().map(|m| m.bytes).collect::<Vec<_>>(),
        [639446688, 1834426016, 2497280256]
    );
    assert!(
        rows.iter()
            .all(|m| m.url().starts_with("https://huggingface.co/Qwen/") && m.valid())
    );
    assert!(catalog::find("llm_qwen3_0_6b_q4_k_m").is_err());
    for (field, value) in [
        ("sha256", "0".repeat(64)),
        ("revision", "main".into()),
        ("filename", "../data.gguf".into()),
        ("filename", "sidecar.exe".into()),
        ("repo", "untrusted/Qwen".into()),
    ] {
        let mut model = json!(first());
        model[field] = json!(value);
        assert!(!serde_json::from_value::<Model>(model).unwrap().valid());
    }
    for (field, value) in [
        ("url", "https://user.invalid"),
        ("sha256", "ab"),
        ("path", "profile"),
        ("owner", "main"),
    ] {
        let mut action = json!({"type":"prepare","modelId":first().id,"operation":"download","route":{"mode":"settings"}});
        action[field] = json!(value);
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"g","action":action})).is_err()
        );
    }
}

#[test]
fn r356_only_https_artifact_redirects_preserve_the_source_boundary() {
    for url in [
        "https://us.aws.cdn.hf.co/xet-bridge-us/pin?token=private",
        "https://cas-bridge.xethub.hf.co/xet-bridge-us/pin",
    ] {
        assert!(catalog::redirect(&reqwest::Url::parse(url).unwrap()));
    }
    for url in [
        "http://us.aws.cdn.hf.co/xet-bridge-us/pin",
        "https://us.aws.cdn.hf.co.untrusted.invalid/xet-bridge-us/pin",
        "https://us.aws.cdn.hf.co:8443/xet-bridge-us/pin",
        "https://us.aws.cdn.hf.co/not-an-artifact",
        "https://user@us.aws.cdn.hf.co/xet-bridge-us/1",
        "https://127.0.0.1/xet-bridge-us/pin",
        "https://us.aws.cdn.hf.co/xet-bridge-us/pin#fragment",
    ] {
        assert!(!catalog::redirect(&reqwest::Url::parse(url).unwrap()));
    }
}

#[tokio::test]
async fn r356_private_reviews_bind_the_writer_generation_vault_and_original_operation() {
    let (tmp, owner, folder) = fixture();
    let observer = Arc::new(Owner::open_read_only(&profile(&tmp), "g").unwrap());
    let status = || request(json!({"type":"list"}));
    assert!(execute(observer, "main", status()).await.is_err());
    assert!(execute(owner.clone(), "detached", status()).await.is_err());
    let foreign = Request {
        generation: "foreign".into(),
        action: Action::List {},
    };
    assert!(execute(owner.clone(), "main", foreign).await.is_err());
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let path = folder.path(first(), false);
    write(&path, b"prefix");
    let review = execute(owner.clone(), "main", ask_remove()).await.unwrap();
    assert_eq!(review["storage"], "partial");
    let mut bad = decide(&review, true);
    let Action::Decide { operation, .. } = &mut bad.action else {
        unreachable!()
    };
    *operation = Operation::Download;
    assert!(handle(&owner, epoch, bad).is_err());
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(execute(owner.clone(), "main", status()).await.is_err());
    owner.on_vault_unlocked();
    assert!(handle(&owner, epoch, status()).is_err());
    assert!(
        execute(owner.clone(), "main", decide(&review, true))
            .await
            .is_err()
    );
    assert_eq!(fs::read(path).unwrap(), b"prefix");
}

#[tokio::test]
async fn r356_removal_is_single_use_and_refuses_a_replaced_file_or_expired_consent() {
    let (_tmp, owner, folder) = fixture();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let path = folder.path(first(), true);
    write(&path, b"old");
    let row = &list(&owner, &State::default()).unwrap()["items"][0];
    assert_eq!(row["phase"], "unverified");
    let review = || handle(&owner, epoch, ask_remove()).unwrap();
    let prior = review();
    fs::rename(&path, path.with_extension("old")).unwrap();
    write(&path, b"new");
    assert!(handle(&owner, epoch, decide(&prior, true)).is_err());
    let expired = review();
    owner
        .model_artifacts
        .0
        .lock()
        .unwrap()
        .pending
        .as_mut()
        .unwrap()
        .until = 0;
    assert!(handle(&owner, epoch, decide(&expired, true)).is_err());
    let cancel = review();
    handle(&owner, epoch, decide(&cancel, false)).unwrap();
    assert!(handle(&owner, epoch, decide(&cancel, true)).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"new");
    let yes = review();
    let response = handle(&owner, epoch, decide(&yes, true)).unwrap();
    assert_eq!(response["items"][0]["phase"], "missing");
    assert!(!path.exists());
    assert!(handle(&owner, epoch, decide(&yes, true)).is_err());
    assert_eq!(fs::read(path.with_extension("old")).unwrap(), b"old");
}

#[test]
fn r356_restart_restores_partial_size_and_only_the_download_route() {
    let (tmp, owner, folder) = fixture();
    write(&folder.path(first(), false), b"prefix");
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    assert_eq!(
        list(&owner, &State::default()).unwrap()["route"]["mode"],
        "settings"
    );
    let route = Choice::Custom {
        url: "http://127.0.0.1:8888".into(),
    };
    save(&owner, epoch, &route).unwrap();
    assert!(
        save(
            &owner,
            epoch,
            &Choice::Custom {
                url: "http://user:pass@localhost".into()
            }
        )
        .is_err()
    );
    let backup = profile(&tmp).join("snapshot/models.db");
    owner
        .store_guard()
        .unwrap()
        .backup_to_path(&backup)
        .unwrap();
    let scrubbed = rusqlite::Connection::open(&backup).unwrap();
    let routes: i64 = scrubbed
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key='model.download.route.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(routes, 0);
    drop(owner);
    let next = Arc::new(Owner::open_persistent(&profile(&tmp), "g").unwrap());
    let status = handle(&next, next.vault_epoch(), request(json!({"type":"list"}))).unwrap();
    assert_eq!(status["route"], json!(route));
    assert_eq!(status["items"][0]["phase"], "paused");
    assert_eq!(status["items"][0]["receivedBytes"], 6);
    assert!(status["items"][0]["jobId"].is_null());
    let count:i64=next.store_guard().unwrap().conn.query_row(
        "SELECT COUNT(*) FROM settings WHERE key IN ('model.route.v1','usage_pricing_route','worker.storage.route.v1')",[],|r|r.get(0)).unwrap();
    assert_eq!(count, 0);
}

#[test]
fn r356_active_job_rejects_duplicate_review_wrong_stop_and_work_after_lock() {
    let (_tmp, owner, folder) = fixture();
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let job = Job::new("job".into(), 3, false);
    owner
        .model_artifacts
        .0
        .lock()
        .unwrap()
        .jobs
        .insert(&first().id, job.clone());
    let work = Work {
        owner: owner.clone(),
        epoch,
        folder,
        job: job.clone(),
        model: first(),
        stamp: None,
        route: None,
    };
    work.progress(Step::Downloading, 99, true);
    let stop = |id: &str| request(json!({"type":"cancel","jobId":id,"modelId":first().id}));
    let status =
        || handle(&owner, epoch, request(json!({"type":"list"}))).unwrap()["items"][0].clone();
    assert_eq!(status()["phase"], "downloading");
    assert_eq!(status()["receivedBytes"], 99);
    assert_eq!(status()["restarted"], true);
    assert!(handle(&owner, epoch, ask_remove()).is_err());
    assert!(handle(&owner, epoch, stop("other")).is_err());
    assert_eq!(status()["phase"], "downloading");
    handle(&owner, epoch, stop("job")).unwrap();
    work.progress(Step::Verifying, 200, true);
    assert_eq!(status()["phase"], "stopping");
    assert!(work.before_io().is_err());
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(job.running());
    owner.on_vault_unlocked();
    assert!(work.before_io().is_err());
}

#[test]
fn r356_partial_and_final_conflict_never_authorizes_an_implicit_cleanup() {
    let (_tmp, _owner, folder) = fixture();
    let final_path = folder.path(first(), true);
    let partial = folder.path(first(), false);
    write(&partial, b"partial");
    let stamp = folder.inspect(first()).unwrap().unwrap();
    write(&final_path, b"final");
    assert!(folder.inspect(first()).is_err());
    assert!(folder.remove(first(), &stamp).is_err());
    assert_eq!(fs::read(partial).unwrap(), b"partial");
    assert_eq!(fs::read(final_path).unwrap(), b"final");
}

#[tokio::test]
async fn r356_verified_complete_partial_publishes_offline_and_size_pin_is_mandatory() {
    let (_tmp, _owner, folder) = fixture();
    let dest = folder.path(first(), true);
    let part = folder.path(first(), false);
    write(&part, b"abcdef");
    let digest = hex::encode(Sha256::digest(b"abcdef"));
    let spec = |bytes| Download {
        url: "https://unused.invalid/data",
        dest_path: &dest,
        partial_path: &part,
        expected_sha256: &digest,
        expected_bytes: Some(bytes),
    };
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let cancel = AtomicBool::new(false);
    assert_eq!(
        transfer(spec(5), &client, &cancel, &())
            .await
            .unwrap_err()
            .message_key,
        "orch.error.invalidContentRange"
    );
    assert!(!dest.exists());
    let receipt = transfer(spec(6), &client, &cancel, &()).await.unwrap();
    assert_eq!(receipt.resumed_from_bytes, 6);
    assert!(!receipt.restarted_from_zero);
    assert!(!receipt.direct_fallback_used);
    assert_eq!(fs::read(&dest).unwrap(), b"abcdef");
    assert!(!part.exists());
}
