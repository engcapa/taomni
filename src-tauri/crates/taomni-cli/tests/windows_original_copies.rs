#![cfg(windows)]
//! Real CLI and DACL checks on a disposable Windows profile.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

#[test]
#[ignore = "Hosted Windows only. Preserve both read-shared ordinals during an original rolling review"]
fn windows_cli_original_backup_protection_requires_the_declared_phase_and_current_rolling_file() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-original-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let rolling = root.join("backups/pre_restore_safety_copy").join(DB);
    let preview = |state, code| {
        scoped(
            root,
            ("--agent-original-copies", ""),
            None,
            &["--original-state", state],
            None,
            code,
        )
    };
    let inspect = |code| preview("committed", code);
    inspect(3);
    let bytes = b"previous";
    write_private_atomic(&rolling, bytes, false).unwrap();
    inspect(3);
    let journal = root.join(JOURNAL);
    let mut record: Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    record["agent_copies"]["previous"][0] = json!(hex::encode(Sha256::digest(bytes)));
    write_private_atomic(&journal, record.to_string().as_bytes(), true).unwrap();
    let ordinal = invoke(root, None, &[], None, 0);
    let unrelated = ordinal["current"]["members"][0]["review"].as_str().unwrap();
    let tool = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    assert!(
        Command::new(&tool)
            .arg(&rolling)
            .args(["/grant:r", "*S-1-1-0:R"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let retain = || {
        [
            root.join(INTENT),
            root.join(JOURNAL),
            root.join(DB),
            saved.join("0"),
            saved.join("3"),
            root.join(".pending_restore/databases/orchestration.db"),
            rolling.clone(),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let original = retain();
    preview("unchanged", 3);
    preview("replacing", 3);
    invoke(root, None, &[], None, 3);
    let first = inspect(0);
    assert_eq!(first["scope"], "original-rolling-copy");
    assert_eq!(first["state"], "committed");
    assert_eq!(first["current"]["remainingChanges"], 2);
    assert_eq!(first["current"]["remainingCopyChanges"], 1);
    assert_eq!(first["current"]["numberedFiles"], 2);
    assert_eq!(first["current"]["rollingFiles"], 1);
    assert_eq!(first["current"]["emptyPreviousDirectory"], false);
    assert_eq!(
        first["current"]["members"][0].get("review"),
        Some(&Value::Null)
    );
    let proof = first["current"]["copies"][0]["review"].as_str().unwrap();
    let approve = |count, token, status| {
        scoped(
            root,
            ("--agent-protect-original-copy", ""),
            None,
            &[
                "--original-state",
                "committed",
                ID,
                "--rolling-files",
                "1",
                "--numbered-files",
                count,
                "--replaced-primaries",
                "0",
                "--removed-sidecars",
                "0",
                "--verified-original-intent",
                "--family",
                "rolling",
                "--agent-file",
                DB,
                "--bytes",
                "8",
                "--verified-unrotated-family",
                "--verified-all-members",
                "--verified-original-journal",
                "--verified-read-only-history",
            ],
            Some(token),
            status,
        )
    };
    approve("2", unrelated, 4);
    approve("1", proof, 4);
    create_sqlite_directory(&saved.join("previous-agent")).unwrap();
    approve("2", proof, 4);
    assert!(read_private(&rolling, 64).is_err());
    let fresh = inspect(0);
    assert_eq!(fresh["current"]["emptyPreviousDirectory"], true);
    let current = fresh["current"]["copies"][0]["review"].as_str().unwrap();
    assert_ne!(proof, current);
    let done = approve("2", current, 0);
    assert_eq!(done["applied"], true);
    assert_eq!(done["current"]["remainingCopyChanges"], 0);
    assert_eq!(done["current"]["remainingChanges"], 2);
    assert_eq!(done["current"]["copies"][0]["readShared"], false);
    assert!(done["current"]["copies"][0].get("review").is_none());
    for key in [
        "rotationChanged",
        "filesMoved",
        "numberedChanged",
        "journalChanged",
        "stagedChanged",
        "filesRemoved",
    ] {
        assert_eq!(done[key], false);
    }
    assert_eq!(read_private(&rolling, 64).unwrap(), bytes);
    assert!(read_private(&saved.join("0"), 64).is_err());
    assert!(read_private(&saved.join("3"), 64).is_err());
    approve("2", current, 4);
    assert_eq!(
        invoke(root, None, &[], None, 0)["current"]["remainingChanges"],
        2
    );
    assert_eq!(retain(), original);
}
