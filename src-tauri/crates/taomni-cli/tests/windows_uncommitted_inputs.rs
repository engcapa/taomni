#![cfg(windows)]
//! A real CLI, NTFS and a disposable owner. Only the hosted Windows
//! restore job may invoke this test.
#[path = "common/first_inputs.rs"]
mod first;
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

fn expose(path: &Path) {
    let tool = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    assert!(
        Command::new(tool)
            .arg(path)
            .args(["/grant:r", "*S-1-1-0:R"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

fn call(root: &Path, args: &[&str], token: Option<&str>, expected: i32) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    child
        .args(["orchestration", "profile-privacy"])
        .args(args)
        .arg("--profile-dir")
        .arg(root);
    if let Some(review) = token {
        child.args(["--confirm-review", review]);
    }
    let out = child.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(expected));
    assert!(out.stderr.is_empty());
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], expected == 0);
    for private in [
        EPOCH,
        "S-1-",
        "taomni-inputs-",
        "taomni.db",
        "vault.db",
        "notes.db",
        "backups",
        JOURNAL,
        INTENT,
        "generation",
        "writer.lock",
        "original bytes",
        "staged bytes",
        "saved_sha256",
    ] {
        assert!(!value.to_string().contains(private));
    }
    if expected != 0 {
        assert!(value.get("current").is_none());
        assert!(!value.to_string().contains(r#""review":"#));
    } else {
        assert_eq!(value["committed"], false);
        assert_eq!(value["current"]["id"], ID);
        for flag in [
            "restoreAuthorized",
            "filesMoved",
            "filesRemoved",
            "journalChanged",
            "numberedChanged",
        ] {
            assert_eq!(value[flag], false);
        }
    }
    value
}

#[test]
#[ignore = "Hosted disposable Windows NTFS only"]
fn windows_cli_uncommitted_input_requires_the_matching_role_and_never_reuses_a_stale_snapshot() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-inputs-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let old = invoke(root, None, &[], None, 0);
    let unrelated = old["current"]["members"][0]["review"].as_str().unwrap();
    let staged = &root.join(".pending_restore/databases").join(DB);
    let active = &root.join(DB);
    let wal = &root.join("orchestration.db-wal");
    let rolling = &root.join("backups/pre_restore_safety_copy").join(DB);
    write_private_atomic(rolling, b"prior", false).unwrap();
    write_private_atomic(active, b"staged bytes", true).unwrap();
    write_private_atomic(wal, b"original bytes", false).unwrap();
    let mut journal: Value =
        serde_json::from_slice(&fs::read(root.join(JOURNAL)).unwrap()).unwrap();
    journal["committed"] = json!(false);
    journal["agent_copies"]["previous"][0] = json!(hex::encode(Sha256::digest(b"prior")));
    write_private_atomic(&root.join(JOURNAL), journal.to_string().as_bytes(), true).unwrap();
    for path in [active, wal, staged, rolling] {
        expose(path);
    }
    let retain = || {
        [
            root.join(JOURNAL),
            root.join(INTENT),
            active.to_path_buf(),
            wal.to_path_buf(),
            staged.to_path_buf(),
            rolling.to_path_buf(),
            saved.join("0"),
            saved.join("3"),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let untouched = retain();
    let preview = |phase, status| {
        call(
            root,
            &["--agent-uncommitted-inputs", "--input-state", phase],
            None,
            status,
        )
    };
    let protect = |source, name, bytes, token: &str, status| {
        call(
            root,
            &[
                "--agent-protect-uncommitted-input",
                "--input-state",
                "replacing",
                ID,
                "--active-agent-files",
                "2",
                "--staged-files",
                "1",
                "--rolling-files",
                "1",
                "--numbered-files",
                "2",
                "--replaced-primaries",
                "1",
                "--removed-sidecars",
                "0",
                "--verified-original-intent",
                "--source",
                source,
                "--agent-file",
                name,
                "--bytes",
                bytes,
                "--verified-uncommitted-inputs",
                "--verified-all-members",
                FLAGS[0],
                FLAGS[1],
            ],
            Some(token),
            status,
        )
    };
    let old_route = |code| {
        call(
            root,
            &["--agent-original-copies", "--original-state", "replacing"],
            None,
            code,
        )
    };
    preview("committed", 2);
    preview("unchanged", 3);
    old_route(3);
    let first = preview("replacing", 0);
    assert_eq!(first["scope"], "uncommitted-input");
    assert_eq!(first["applied"], false);
    assert_eq!(first["current"]["remainingInputChanges"], 3);
    assert_eq!(first["current"]["remainingChanges"], 2);
    assert_eq!(first["current"]["replacedPrimaries"], 1);
    assert_eq!(first["current"]["removedSidecars"], 0);
    assert_eq!(first["current"]["members"][0]["review"], Value::Null);
    let entries = &first["current"]["inputs"];
    let active_proof = entries[0]["review"].as_str().unwrap();
    let stage_proof = entries[2]["review"].as_str().unwrap();
    assert_ne!(active_proof, stage_proof);
    protect("active", DB, "12", stage_proof, 4);
    protect("staged", DB, "12", unrelated, 4);
    protect("staged", "orchestration.db-wal", "14", stage_proof, 2);
    let first_step = protect("staged", DB, "12", stage_proof, 0);
    assert_eq!(first_step["applied"], true);
    assert_eq!(first_step["current"]["remainingInputChanges"], 2);
    assert_eq!(first_step["current"]["inputs"][0]["readShared"], true);
    assert_eq!(first_step["current"]["inputs"][2]["readShared"], false);
    assert!(
        first_step["current"]["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["review"].is_null())
    );
    assert_eq!(read_private(staged, 64).unwrap(), b"staged bytes");
    protect("active", DB, "12", active_proof, 4);
    protect("staged", DB, "12", stage_proof, 3);
    old_route(3);
    for (i, name, len) in [(0, DB, "12"), (1, "orchestration.db-wal", "14")] {
        let view = preview("replacing", 0);
        let proof = view["current"]["inputs"][i]["review"].as_str().unwrap();
        let result = protect("active", name, len, proof, 0);
        assert_eq!(result["current"]["inputs"][i]["readShared"], false);
        assert_eq!(result["current"]["remainingChanges"], 2);
        assert_eq!(result["current"]["rolling"][0]["readShared"], true);
        assert_eq!(result["contentsChanged"], false);
        assert_eq!(retain(), untouched);
    }
    let done = preview("replacing", 0);
    assert_eq!(done["current"]["remainingInputChanges"], 0);
    assert_eq!(old_route(0)["current"]["remainingCopyChanges"], 1);
    assert_eq!(retain(), untouched);
    assert!(!saved.join("previous-agent").exists());
}
