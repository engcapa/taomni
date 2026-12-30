#![cfg(windows)]
//! Real CLI invocations in separate processes. All equal-sized source
//! primaries are private. Keep the original records out of those calls'
//! profile and supply only the exact independent values.
#[path = "common/journal_case.rs"]
mod fixture;
#[path = "common/pending_three.rs"]
mod pending_three;
use fixture::*;
use pending_three::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

const PREVIEW: &str = "--staged-tail";
const APPLY: &str = "--protect-staged-tail";

fn start(profile: &Path, step: usize) -> ([String; 3], PathBuf) {
    let (prepared, raw, saved) = establish(profile);
    let (id, proof, handoff) = prepared.finish_direct(profile, &raw).unwrap();
    assert_eq!(id, ID);
    let commit = hex::encode(Sha256::digest(&raw));
    let stage = hex::encode(proof);
    let backup = profile.join("backups");
    let record = |kind: &str| backup.join(format!("agent-{kind}-{ID}.sha256"));
    for (kind, value) in [("commit", &commit), ("stage", &stage)] {
        write_private_atomic(&record(kind), format!("{value}\n").as_bytes(), false).unwrap();
    }
    fs::remove_file(profile.join(INTENT)).unwrap();
    let mut tail = None;
    let result = handoff.unwrap().finish_cleanup(|observed, n, digest| {
        assert_eq!(observed, ID);
        if n == step {
            tail = Some(hex::encode(digest));
            return Err(std::io::Error::other("hosted interruption"));
        }
        assert!(n < step);
        Ok(())
    });
    assert!(result.is_err());
    // Remove the two copies in this disposable profile only. Offline
    // authorization must require the owner's independent inputs.
    for kind in ["commit", "stage"] {
        fs::remove_file(record(kind)).unwrap();
    }
    ([commit, stage, tail.unwrap()], saved)
}

fn invoke_tail(
    root: &Path,
    role: &str,
    records: &[String; 3],
    cleared: &str,
    choice: Option<(&str, &str)>,
    status: i32,
) -> Value {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cli.args([
        "orchestration",
        "profile-privacy",
        if choice.is_some() { APPLY } else { PREVIEW },
        role,
        ID,
        "--staged-files",
        "3",
        "--cleared",
        cleared,
    ]);
    if let Some((n, _)) = choice {
        cli.args([
            "--bytes",
            "12",
            "--numbered-files",
            n,
            "--previous-files",
            "0",
            FLAGS[0],
            FLAGS[1],
        ]);
    }
    cli.args([
        "--commit-sha256",
        &records[0],
        "--stage-sha256",
        &records[1],
        "--tail-sha256",
        &records[2],
        "--verified-independent-record",
        "--profile-dir",
    ])
    .arg(root);
    if let Some((_, token)) = choice {
        cli.args(["--confirm-review", token]);
    }
    let out = cli.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(status));
    assert!(out.stderr.is_empty());
    let response: Value = serde_json::from_slice(&out.stdout).unwrap();
    let text = response.to_string();
    assert_eq!(response["ok"], status == 0);
    for hidden in [
        "taomni-ordinal-",
        EPOCH,
        "S-1-",
        "backups",
        INTENT,
        JOURNAL,
        "vault.db",
        "payload/",
        "original bytes",
        "staged bytes",
        "generation",
        "writer.lock",
        &records[0],
        &records[1],
        &records[2],
    ] {
        assert!(!text.contains(hidden));
    }
    if status != 0 {
        for hidden in [DB, SESSIONS, NOTES, ID] {
            assert!(!text.contains(hidden));
        }
        assert!(response.get("current").is_none() && response.get("review").is_none());
        return response;
    }
    assert_eq!(response["scope"], "staged-tail");
    for enabled in [
        "committed",
        "intentAbsent",
        "commitMatched",
        "stageMatched",
        "tailMatched",
        "activeMatched",
        "originalsMatched",
        "independentRecordAttested",
    ] {
        assert_eq!(response[enabled], true);
    }
    for disabled in [
        "stagingComplete",
        "restoreAuthorized",
        "filesMoved",
        "filesRemoved",
    ] {
        assert_eq!(response[disabled], false);
    }
    assert_eq!(response["applied"], choice.is_some());
    assert_eq!(response["readOnlyHistoryAttested"], choice.is_some());
    let row = &response["current"];
    assert_eq!(row["id"], ID);
    assert_eq!(row["name"], role);
    assert_eq!(row["bytes"], CONTENT.len());
    assert_eq!(row["stagedFiles"], 3);
    assert_eq!(row["numberedFiles"], 3);
    assert_eq!(row["previousFiles"], 0);
    let removed = cleared.parse::<usize>().unwrap();
    assert_eq!(row["cleared"], removed);
    assert_eq!(row["remainingFiles"], 3 - removed);
    assert_eq!(
        row["removedPrimaries"],
        serde_json::json!(&[NOTES, SESSIONS][..removed])
    );
    response
}

#[test]
#[ignore = "Isolated Windows NTFS only with actual separate CLI processes, role-specific consent and ACL readback"]
fn windows_cli_pending_tail_binds_the_selected_file_and_completed_prefix_without_moving_other_objects()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for (role, cleared) in [(SESSIONS, "1"), (DB, "1"), (DB, "2")] {
        let profile = Disposable(
            std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())),
        );
        let root = &profile.0;
        create_sqlite_directory(root).unwrap();
        let (original, saved) = start(root, cleared.parse().unwrap());
        let pending = root.join(STAGED);
        let target = pending.join(role);
        let rolling = root.join("backups/pre_restore_safety_copy");
        let mut protected = vec![
            pending.join(DB),
            saved.join("0"),
            saved.join("4"),
            saved.join("8"),
            root.join(DB),
            root.join(SESSIONS),
            root.join(NOTES),
            root.join(JOURNAL),
            root.join(".profile-state.json"),
            rolling.join(DB),
            rolling.join(SESSIONS),
            rolling.join(NOTES),
        ];
        if cleared == "1" {
            protected.push(pending.join(SESSIONS));
        }
        let bytes = || {
            protected
                .iter()
                .map(|path| fs::read(path).unwrap())
                .collect::<Vec<_>>()
        };
        let before = bytes();
        let preview = invoke_tail(root, role, &original, cleared, None, 0);
        assert_eq!(preview["current"]["change"], false);
        assert!(preview["current"].get("review").is_none());
        assert!(!pending.join(NOTES).exists());
        assert_eq!(pending.join(SESSIONS).exists(), cleared == "1");
        share(&target, "*S-1-1-0:R");
        invoke(root, None, &[], None, 3);
        scoped(
            root,
            ("--agent-staged-remainder", ""),
            None,
            &[
                "--commit-sha256",
                &original[0],
                "--stage-sha256",
                &original[1],
                "--verified-independent-record",
            ],
            None,
            3,
        );
        let check = invoke_tail(root, role, &original, cleared, None, 0);
        assert_eq!(check["current"]["change"], true);
        let token = check["current"]["review"].as_str().unwrap();
        assert_eq!(token.len(), 64);
        invoke_tail(root, NOTES, &original, cleared, None, 2);
        invoke_tail(root, "taomni.db-shm", &original, cleared, None, 2);
        invoke_tail(
            root,
            DB,
            &original,
            if cleared == "1" { "2" } else { "1" },
            None,
            3,
        );
        let mut swapped = original.clone();
        swapped.swap(1, 2);
        invoke_tail(root, role, &swapped, cleared, None, 3);
        invoke_tail(root, role, &original, cleared, Some(("4", token)), 4);
        invoke_tail(root, role, &original, cleared, Some(("3", &original[1])), 2);
        if cleared == "1" {
            let other = if role == DB { SESSIONS } else { DB };
            invoke_tail(root, other, &original, cleared, Some(("3", token)), 3);
        }
        assert!(read_private(&target, 64).is_err());
        assert_eq!(bytes(), before);
        share(&target, "*S-1-5-32-545:R");
        invoke_tail(root, role, &original, cleared, Some(("3", token)), 4);
        let again = invoke_tail(root, role, &original, cleared, None, 0);
        let fresh = again["current"]["review"].as_str().unwrap();
        assert_ne!(fresh, token);
        let result = invoke_tail(root, role, &original, cleared, Some(("3", fresh)), 0);
        assert_eq!(result["current"]["change"], false);
        assert!(result["current"].get("review").is_none());
        assert_eq!(read_private(&target, 64).unwrap(), CONTENT);
        invoke_tail(root, role, &original, cleared, Some(("3", fresh)), 4);
        assert_eq!(bytes(), before);
        assert!(!pending.join(NOTES).exists() && !root.join(INTENT).exists());
        assert_eq!(pending.join(SESSIONS).exists(), cleared == "1");
    }
}
