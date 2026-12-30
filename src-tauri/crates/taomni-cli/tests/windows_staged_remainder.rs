#![cfg(windows)]
//! Separately launched preview and apply calls. Only synthetic NTFS
//! objects and an independent pair issued before removing the instruction.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, pending_agent_restore, read_private, write_private_atomic,
};

fn share(path: &Path, rule: &str) {
    let tool = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
    assert!(
        Command::new(tool)
            .arg(path)
            .args(["/grant:r", rule])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
#[ignore = "Hosted Windows NTFS only with real CLI processes and two trusted independent records"]
fn windows_cli_staged_remainder_requires_original_pair_and_only_changes_the_staged_agent_acl() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let intent = fs::read(root.join(INTENT)).unwrap();
    let journal = fs::read(root.join(JOURNAL)).unwrap();
    fs::remove_file(root.join(JOURNAL)).unwrap();
    let before = pending_agent_restore::prepare(root, &intent).unwrap();
    let rolling = root.join("backups/pre_restore_safety_copy");
    create_sqlite_directory(&saved.join("previous-agent")).unwrap();
    for (n, name) in [("0", DB), ("3", "orchestration.db-wal")] {
        let path = saved.join(n);
        let data = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        write_private_atomic(&path, &data, false).unwrap();
        write_private_atomic(&rolling.join(name), &data, false).unwrap();
    }
    write_private_atomic(&root.join(JOURNAL), &journal, false).unwrap();
    let (id, record) = before.finish(root, &journal).unwrap();
    assert_eq!(id, ID);
    let commit = hex::encode(Sha256::digest(&journal));
    let stage = hex::encode(record);
    let prefix = (
        "--agent-staged-remainder",
        "--agent-protect-staged-remainder",
    );
    let preview = |sha: &str, status| {
        scoped(
            root,
            prefix,
            None,
            &[
                "--commit-sha256",
                &commit,
                "--stage-sha256",
                sha,
                "--verified-independent-record",
            ],
            None,
            status,
        )
    };
    let apply = |id: &str, n: &str, token: &str, status| {
        scoped(
            root,
            (prefix.1, ""),
            None,
            &[
                id,
                "--bytes",
                n,
                "--staged-files",
                "1",
                "--numbered-files",
                "2",
                "--previous-files",
                "0",
                FLAGS[0],
                FLAGS[1],
                "--commit-sha256",
                &commit,
                "--stage-sha256",
                &stage,
                "--verified-independent-record",
            ],
            Some(token),
            status,
        )
    };
    preview(&stage, 3);
    fs::remove_file(root.join(INTENT)).unwrap();
    let private = preview(&stage, 0);
    assert_eq!(private["current"]["change"], false);
    assert!(private["current"].get("review").is_none());
    let target = root.join(".pending_restore/databases").join(DB);
    share(&target, "*S-1-1-0:R");
    let snapshot = || {
        [
            root.join(JOURNAL),
            root.join(DB),
            target.clone(),
            saved.join("0"),
            saved.join("3"),
            rolling.join(DB),
            rolling.join("orchestration.db-wal"),
            root.join(".profile-state.json"),
        ]
        .map(|p| fs::read(p).unwrap())
    };
    let original = snapshot();
    assert!(read_private(&target, 64).is_err());
    scoped(
        root,
        ("--agent-closed-members", ""),
        None,
        &["--commit-sha256", &commit, "--verified-independent-record"],
        None,
        3,
    );
    invoke(root, None, &[], None, 3);
    preview(&commit, 2);
    let bad = preview(&"b".repeat(64), 3);
    assert_eq!(
        bad["error"]["code"],
        "AGENT_STAGED_REMAINDER_UNSAFE_OR_BUSY"
    );
    let current = preview(&stage, 0);
    assert_eq!(current["scope"], "agent-staged-remainder");
    for field in [
        "committed",
        "intentAbsent",
        "stagingComplete",
        "commitMatched",
        "stageMatched",
        "activeMatched",
        "originalsMatched",
        "independentRecordAttested",
    ] {
        assert_eq!(current[field], true);
    }
    for field in ["filesMoved", "applied", "readOnlyHistoryAttested"] {
        assert_eq!(current[field], false);
    }
    for private in [&commit, &stage] {
        assert!(!current.to_string().contains(private.as_str()));
    }
    let row = &current["current"];
    assert_eq!(row["name"], DB);
    assert_eq!(row["change"], true);
    assert_eq!(row["stagedFiles"], 1);
    assert_eq!(row["numberedFiles"], 2);
    assert_eq!(row["previousFiles"], 0);
    let bytes = fs::metadata(&target).unwrap().len().to_string();
    assert_eq!(row["bytes"].to_string(), bytes);
    let token = row["review"].as_str().unwrap();
    assert_eq!(token.len(), 64);
    apply(ID, &bytes, &commit, 2);
    apply(ID, &bytes, &stage, 2);
    apply(EPOCH, &bytes, token, 4);
    apply(ID, "1", token, 4);
    apply(ID, &bytes, &"d".repeat(64), 4);
    assert_eq!(snapshot(), original);
    assert!(read_private(&target, 64).is_err());
    share(&target, "*S-1-5-32-545:R");
    apply(ID, &bytes, token, 4);
    let fresh = preview(&stage, 0);
    let latest = fresh["current"]["review"].as_str().unwrap();
    assert_ne!(token, latest);
    let after = apply(ID, &bytes, latest, 0);
    assert_eq!(after["applied"], true);
    assert_eq!(after["readOnlyHistoryAttested"], true);
    assert_eq!(after["current"]["change"], false);
    assert_eq!(after["filesMoved"], false);
    assert!(after["current"].get("review").is_none());
    assert!(!after.to_string().contains(latest));
    assert_eq!(read_private(&target, 64).unwrap(), b"staged bytes");
    assert_eq!(snapshot(), original);
    assert_eq!(preview(&stage, 0)["current"], private["current"]);
    apply(ID, &bytes, latest, 4);
    assert_eq!(fs::read(root.join(JOURNAL)).unwrap(), journal);
    assert!(!root.join(INTENT).exists());
    assert_eq!(snapshot(), original);
}
