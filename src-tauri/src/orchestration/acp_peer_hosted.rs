//! Hosted Linux evidence only. The program and HOME are disposable. Do not
//! import credentials or allow the worker access to the host network.
use super::*;
use crate::orchestration::{linux_sandbox, model_gateway::fingerprint};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};
use tokio::process::Command;

const SAMPLE: &str = r#"#!/usr/bin/python3
import os, sys
assert sys.argv[1:]==["--acp","--model","fixture"]
assert os.environ["HOME"]=="/home/worker"
assert [line.split(":")[0].strip() for line in open("/proc/net/dev").readlines()[2:]]==["lo"]
assert "TAOMNI_ORCH_ACP_V2_PIN" not in os.environ
print("verified-worker")
"#;

async fn run(mount: Mount<'_>, args: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(linux_sandbox::BWRAP);
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args(linux_sandbox::base_args())
        .args([
            "--dir",
            "/home/worker",
            "--setenv",
            "HOME",
            "/home/worker",
            "--chdir",
            "/home/worker",
        ]);
    mount.attach(&mut cmd).unwrap();
    tokio::time::timeout(
        Duration::from_secs(10),
        cmd.args(args).kill_on_drop(true).output(),
    )
    .await
    .unwrap()
    .unwrap()
}

#[tokio::test]
#[ignore = "Requires isolated hosted Linux, matching CLI and unprivileged user namespaces"]
async fn orchestration_native_pinned_worker_verifies_actual_acp_mount() {
    let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let program = temp.path().canonicalize().unwrap().join("peer");
    fs::write(&program, SAMPLE).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let pin = Pin {
        active_resume: None,
        resident_resume: None,
        background_resume: None,
        background_history_resume: None,
        background_tree_resume: None,
        background_tree_history_resume: None,
        isolation: None,
        name: "fixture".into(),
        version: "2".into(),
        worker_sha256: fingerprint(&program).unwrap(),
        cli_sha256: fingerprint(&cli).unwrap(),
    };
    let mount = || Mount::capture(pin.clone(), &program, &cli, &|| true).unwrap();
    let args = ["--acp", "--model", "fixture"];
    let outside = tokio::time::timeout(
        Duration::from_secs(5),
        Command::new(&cli)
            .env_clear()
            .args(["--taomni-verified-worker-v1", "acp-v2", &pin.worker_sha256])
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(outside.status.code(), Some(5));
    let result = run(mount(), &args).await;
    assert!(result.status.success());
    assert_eq!(result.stdout, b"verified-worker\n");
    let bad_args = run(mount(), &["--acp", "--config", "fixture"]).await;
    assert_eq!(bad_args.status.code(), Some(5));
    assert!(bad_args.stdout.is_empty());
    let prepared = mount();
    fs::write(&program, format!("{SAMPLE}\n# another build\n")).unwrap();
    // Deny before namespace spawn; the old host path no longer names the
    // image, and a fresh capture cannot pass the original digest either.
    let mut command = Command::new(linux_sandbox::BWRAP);
    assert!(prepared.attach(&mut command).is_err());
    assert!(Mount::capture(pin, &program, &cli, &|| true).is_err());
}
