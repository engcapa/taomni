#![cfg(windows)]
//! Each review and approval is a new hosted Windows process against a
//! private synthetic profile. Keep the original committed cases intact.
#[path = "common/journal_case.rs"]
mod fixture;
use fixture::*;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};
use taomni_profile_locks::windows_private_files::{
    create_sqlite_directory, read_private, write_private_atomic,
};

fn pending(
    root: &Path,
    selection: Option<(&str, &str)>,
    flags: &[&str],
    token: Option<&str>,
    status: i32,
) -> Value {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_taomni-cli"));
    cmd.args(["orchestration", "profile-privacy"]);
    if let Some((id, ordinal)) = selection {
        cmd.args(["--agent-uncommitted-member", id, "--ordinal", ordinal]);
    } else {
        cmd.arg("--agent-uncommitted-members");
    }
    cmd.args(flags).arg("--profile-dir").arg(root);
    if let Some(token) = token {
        cmd.args(["--confirm-review", token]);
    }
    let out = cmd.arg("--json").stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(status));
    assert!(out.stderr.is_empty());
    let response: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(response["ok"], status == 0);
    for sensitive in [
        EPOCH,
        "generation",
        "S-1-",
        "taomni.db",
        "notes.db",
        "vault.db",
        JOURNAL,
        INTENT,
        "saved_sha256",
        "original bytes",
        "staged bytes",
        "writer.lock",
        "backups",
        "taomni-ordinal-",
    ] {
        assert!(!response.to_string().contains(sensitive));
    }
    if status == 0 {
        assert_eq!(response["committed"], false);
        assert_eq!(response["restoreAuthorized"], false);
        assert_eq!(response["activeMatchesSaved"], true);
        assert_eq!(response["current"]["id"], ID);
    } else {
        assert!(response.get("current").is_none() && response.get("review").is_none());
    }
    response
}

#[test]
#[ignore = "Hosted Windows NTFS, real CLI and separate original user processes only"]
fn windows_cli_uncommitted_member_rechecks_current_contents_before_each_independent_decision() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let temp =
        Disposable(std::env::temp_dir().join(format!("taomni-ordinal-{}", uuid::Uuid::new_v4())));
    let root = &temp.0;
    create_sqlite_directory(root).unwrap();
    let saved = prepare(root);
    let preview = |code| pending(root, None, &[], None, code);
    preview(3);
    let committed = invoke(root, None, &[], None, 0);
    let stale = committed["current"]["members"][0]["review"]
        .as_str()
        .unwrap();
    let control = root.join(JOURNAL);
    let mut journal: Value = serde_json::from_slice(&fs::read(&control).unwrap()).unwrap();
    journal["committed"] = json!(false);
    write_private_atomic(&control, journal.to_string().as_bytes(), true).unwrap();
    preview(3);
    let primary = root.join(DB);
    let wal = root.join("orchestration.db-wal");
    write_private_atomic(&primary, b"original bytes", true).unwrap();
    preview(3);
    write_private_atomic(&wal, b"original bytes", false).unwrap();
    invoke(root, None, &[], None, 3);
    let markers = [
        control,
        root.join(INTENT),
        root.join(".profile-state.json"),
        primary.clone(),
        wal.clone(),
        saved.join("0"),
        saved.join("3"),
    ];
    let snapshot = || markers.each_ref().map(|p| fs::read(p).unwrap());
    let original = snapshot();
    let current = preview(0);
    let view = &current["current"];
    assert_eq!(current["scope"], "agent-uncommitted-members");
    assert_eq!(current["applied"], false);
    assert_eq!(view["matchedFiles"], 2);
    assert_eq!(view["absentSlots"], 2);
    assert_eq!(view["families"], 1);
    assert_eq!(view["guardedFiles"], 0);
    assert_eq!(view["remainingChanges"], 2);
    let token = view["members"][0]["review"].as_str().unwrap();
    let flags = [
        "--matched-files",
        "2",
        "--absent-slots",
        "2",
        FLAGS[0],
        "--verified-current-set",
        FLAGS[1],
    ];
    let first = Some((ID, "0"));
    let second = Some((ID, "3"));
    let apply = |target, options: &[&str], review: &str, status| {
        pending(root, target, options, Some(review), status)
    };
    apply(first, &flags[..6], token, 2);
    apply(first, &FLAGS, token, 2);
    let mut wrong = flags;
    wrong[1] = "1";
    wrong[3] = "3";
    apply(first, &wrong, token, 4);
    apply(first, &flags, stale, 4);
    apply(second, &flags, token, 4);
    let held = fs::File::open(&wal).unwrap();
    apply(first, &flags, token, 3);
    drop(held);
    write_private_atomic(&primary, b"modified bytes", true).unwrap();
    assert_eq!(
        preview(3)["error"]["code"],
        "AGENT_UNCOMMITTED_UNSAFE_OR_BUSY"
    );
    write_private_atomic(&primary, b"original bytes", true).unwrap();
    assert_eq!(
        apply(first, &flags, token, 4)["error"]["code"],
        "PROFILE_REVIEW_CHANGED"
    );
    let before = preview(0);
    let a = before["current"]["members"][0]["review"].as_str().unwrap();
    let b = before["current"]["members"][1]["review"].as_str().unwrap();
    assert_ne!(a, b);
    let receipt = apply(first, &flags, a, 0);
    assert_eq!(receipt["scope"], "agent-uncommitted-member");
    assert_eq!(receipt["ordinal"], 0);
    for field in [
        "verifiedOriginalJournal",
        "verifiedCurrentSet",
        "verifiedReadOnlyHistory",
        "applied",
    ] {
        assert_eq!(receipt[field], true);
    }
    for field in [
        "activeChanged",
        "journalChanged",
        "rotationChanged",
        "restoreAuthorized",
    ] {
        assert_eq!(receipt[field], false);
    }
    assert_eq!(receipt["current"]["remainingChanges"], 1);
    assert!(receipt["current"]["members"][1]["review"].is_null());
    assert_eq!(
        read_private(&saved.join("0"), 64).unwrap().as_slice(),
        b"original bytes"
    );
    assert!(read_private(&saved.join("3"), 64).is_err());
    assert_eq!(snapshot(), original);
    apply(first, &flags, a, 4);
    apply(second, &flags, b, 4);
    let fresh = preview(0);
    let next = fresh["current"]["members"][1]["review"].as_str().unwrap();
    assert_eq!(
        apply(second, &flags, next, 0)["current"]["remainingChanges"],
        0
    );
    assert_eq!(preview(0)["current"]["remainingChanges"], 0);
    assert_eq!(snapshot(), original);
    assert!(!saved.join("previous-agent").exists());
}
