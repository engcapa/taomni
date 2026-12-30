#![cfg(windows)]
//! Hosted process-level checks. The three primaries deliberately have
//! identical staged bytes, length and counts. Role is still mandatory.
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
use taomni_profile_locks::windows_private_files::{create_sqlite_directory, read_private};
const PREVIEW: &str = "--companion-staged-remainder";
const APPLY: &str = "--companion-protect-staged-remainder";
fn stage(root: &Path) -> (String, String, PathBuf) {
    let (prepared, raw, saved) = establish(root);
    let (id, proof) = prepared.finish(root, &raw).unwrap();
    assert_eq!(id, ID);
    let commit = hex::encode(Sha256::digest(&raw));
    let package = hex::encode(proof);
    fs::remove_file(root.join(INTENT)).unwrap();
    (commit, package, saved)
}

fn command(
    root: &Path,
    name: &str,
    pair: (&str, &str),
    approval: Option<(&str, &str)>,
    status: i32,
) -> Value {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cli.args(["orchestration", "profile-privacy"]);
    if let Some((id, _)) = approval {
        cli.args([
            APPLY,
            name,
            id,
            "--bytes",
            "12",
            "--staged-files",
            "3",
            "--numbered-files",
            "3",
            "--previous-files",
            "0",
            FLAGS[0],
            FLAGS[1],
        ]);
    } else {
        cli.args([PREVIEW, name]);
    }
    cli.args([
        "--commit-sha256",
        pair.0,
        "--stage-sha256",
        pair.1,
        "--verified-independent-record",
        "--profile-dir",
    ])
    .arg(root);
    if let Some((_, token)) = approval {
        cli.args(["--confirm-review", token]);
    }
    let out = cli.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(status));
    assert!(out.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["ok"], status == 0);
    for hidden in [
        DB,
        EPOCH,
        "S-1-",
        "taomni-ordinal-",
        "vault.db",
        "backups",
        JOURNAL,
        INTENT,
        "staged bytes",
        "original bytes",
        "saved_sha256",
        pair.0,
        pair.1,
    ] {
        assert!(!reply.to_string().contains(hidden));
    }
    if status == 0 {
        assert_eq!(reply["scope"], "companion-staged-remainder");
        assert_eq!(reply["current"]["id"], ID);
        assert_eq!(reply["current"]["name"], name);
        assert_eq!(reply["current"]["bytes"], CONTENT.len() as u64);
        assert_eq!(reply["current"]["stagedFiles"], 3);
        assert_eq!(reply["current"]["numberedFiles"], 3);
        assert_eq!(reply["current"]["previousFiles"], 0);
        assert!(
            !reply
                .to_string()
                .contains(if name == NOTES { SESSIONS } else { NOTES })
        );
        for key in [
            "committed",
            "intentAbsent",
            "stagingComplete",
            "commitMatched",
            "stageMatched",
            "activeMatched",
            "originalsMatched",
            "independentRecordAttested",
        ] {
            assert_eq!(reply[key], true);
        }
        assert_eq!(reply["restoreAuthorized"], false);
        assert_eq!(reply["filesMoved"], false);
        assert_eq!(reply["applied"], approval.is_some());
        assert_eq!(reply["readOnlyHistoryAttested"], approval.is_some());
    } else {
        assert!(reply.get("current").is_none());
        assert!(reply.get("review").is_none());
        for private in [SESSIONS, NOTES, ID] {
            assert!(!reply.to_string().contains(private));
        }
    }
    reply
}

#[test]
#[ignore = "Hosted Windows NTFS only with matching offline CLI and independently retained original records"]
fn windows_cli_pending_companions_never_accept_the_other_database_or_an_agent_decision() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let profile =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &profile.0;
    create_sqlite_directory(root).unwrap();
    let (commit, stage, saved) = stage(root);
    let pair = (commit.as_str(), stage.as_str());
    let rolling = root.join("backups/pre_restore_safety_copy");
    let pending = root.join(STAGED);
    let files = [
        pending.join(DB),
        pending.join(SESSIONS),
        pending.join(NOTES),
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
    let bytes = || files.each_ref().map(|p| fs::read(p).unwrap());
    let original = bytes();
    let mut previous = None::<String>;
    for (name, other) in [(SESSIONS, NOTES), (NOTES, SESSIONS)] {
        let before = command(root, name, pair, None, 0);
        assert_eq!(before["current"]["change"], false);
        assert!(before["current"].get("review").is_none());
        let target = pending.join(name);
        share(&target, "*S-1-1-0:R");
        invoke(root, None, &[], None, 3);
        scoped(
            root,
            ("--agent-staged-remainder", ""),
            None,
            &[
                "--commit-sha256",
                &commit,
                "--stage-sha256",
                &stage,
                "--verified-independent-record",
            ],
            None,
            3,
        );
        command(root, DB, pair, None, 2);
        command(root, "notes.db-wal", pair, None, 2);
        command(root, name, (&stage, &commit), None, 3);
        command(root, name, (&stage, &stage), None, 2);
        command(root, other, pair, None, 3);
        let result = command(root, name, pair, None, 0);
        assert_eq!(result["current"]["change"], true);
        let token = result["current"]["review"].as_str().unwrap();
        assert_eq!(token.len(), 64);
        assert!(read_private(&target, 64).is_err());
        if let Some(another) = previous.as_deref() {
            assert_ne!(another, token);
            command(root, name, pair, Some((ID, another)), 4);
        }
        command(root, other, pair, Some((ID, token)), 3);
        command(root, name, pair, Some((EPOCH, token)), 4);
        command(root, name, pair, Some((ID, &commit)), 2);
        assert_eq!(bytes(), original);
        let reply = command(root, name, pair, Some((ID, token)), 0);
        assert_eq!(reply["current"]["change"], false);
        assert!(reply["current"].get("review").is_none());
        assert_eq!(read_private(&target, 64).unwrap(), CONTENT);
        assert_eq!(bytes(), original);
        assert!(!root.join(INTENT).exists());
        command(root, name, pair, Some((ID, token)), 4);
        let again = command(root, name, pair, None, 0);
        assert_eq!(again["current"], reply["current"]);
        previous = Some(token.to_string());
    }
}
